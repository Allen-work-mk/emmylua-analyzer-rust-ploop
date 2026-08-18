use emmylua_parser::{
    LuaAstNode, LuaAstToken, LuaCallExpr, LuaClosureExpr, LuaExpr, LuaFuncStat, LuaLiteralExpr,
    LuaLiteralToken, LuaStat, LuaSyntaxKind, LuaTableExpr, LuaVarExpr,
};
use flagset::FlagSet;
use rowan::TextRange;

use crate::{
    FileId, LuaDecl, LuaDeclExtra, LuaDeclId, LuaDeclTypeKind, LuaDocParamInfo, LuaMember,
    LuaMemberFeature, LuaMemberId, LuaMemberKey, LuaMemberOwner, LuaOperator,
    LuaOperatorMetaMethod, LuaSignatureId, LuaType, LuaTypeCache, LuaTypeDecl, LuaTypeDeclId,
    OperatorFunction, compilation::analyzer::common::bind_type, db_index::DbIndex,
};

pub(super) fn analyze_class_call(db: &mut DbIndex, file_id: FileId, call: LuaCallExpr) {
    let Some((name, name_range, _name_lit, body)) = match_class_def(&call) else {
        return;
    };

    let class_id = register_type_decl(db, file_id, &name, name_range);
    bind_class_global_name(db, file_id, &name, name_range, &class_id);
    add_call_ctor(db, file_id, &class_id, name_range);
    analyze_class_body(db, file_id, &class_id, body);
}

fn match_class_def(
    call: &LuaCallExpr,
) -> Option<(String, TextRange, LuaLiteralExpr, LuaClosureExpr)> {
    if let Some(LuaExpr::CallExpr(inner)) = call.get_prefix_expr() {
        if !prefix_is_name(&inner, "class") {
            return None;
        }
        let inner_args = collect_args(&inner);
        if inner_args.len() != 1 {
            return None;
        }
        let (name, range, lit) = string_literal(&inner_args[0])?;
        let outer_args = collect_args(call);
        if outer_args.len() != 1 {
            return None;
        }
        let LuaExpr::ClosureExpr(closure) = &outer_args[0] else {
            return None;
        };
        return Some((name, range, lit, closure.clone()));
    }

    if !prefix_is_name(call, "class") {
        return None;
    }
    let args = collect_args(call);
    let (name, range, lit) = exactly_one_string(&args)?;
    let closure = exactly_one_closure(&args)?;
    Some((name, range, lit, closure))
}

struct PropertyMatch {
    name: String,
    name_expr: LuaLiteralExpr,
    table: Option<LuaTableExpr>,
}

fn match_property(call: &LuaCallExpr) -> Option<PropertyMatch> {
    if let Some(LuaExpr::CallExpr(inner)) = call.get_prefix_expr() {
        if !prefix_is_name(&inner, "property") {
            return None;
        }
        let inner_args = collect_args(&inner);
        if inner_args.len() != 1 {
            return None;
        }
        let (name, _, lit) = string_literal(&inner_args[0])?;
        let outer_args = collect_args(call);
        let table = match outer_args.as_slice() {
            [LuaExpr::TableExpr(table)] => Some(table.clone()),
            [] => None,
            _ => optional_one_table(&outer_args),
        };
        return Some(PropertyMatch {
            name,
            name_expr: lit,
            table,
        });
    }

    if !prefix_is_name(call, "property") {
        return None;
    }
    let args = collect_args(call);
    let (name, _, lit) = exactly_one_string(&args)?;
    Some(PropertyMatch {
        name,
        name_expr: lit,
        table: optional_one_table(&args),
    })
}

fn prefix_is_name(call: &LuaCallExpr, expected: &str) -> bool {
    matches!(
        call.get_prefix_expr(),
        Some(LuaExpr::NameExpr(name)) if name.get_name_text().as_deref() == Some(expected)
    )
}

fn collect_args(call: &LuaCallExpr) -> Vec<LuaExpr> {
    call.get_args_list()
        .map(|list| list.get_args().collect())
        .unwrap_or_default()
}

fn string_literal(expr: &LuaExpr) -> Option<(String, TextRange, LuaLiteralExpr)> {
    let LuaExpr::LiteralExpr(lit) = expr else {
        return None;
    };
    let LuaLiteralToken::String(token) = lit.get_literal()? else {
        return None;
    };
    Some((token.get_value(), token.get_range(), lit.clone()))
}

fn exactly_one_string(args: &[LuaExpr]) -> Option<(String, TextRange, LuaLiteralExpr)> {
    let mut found = None;
    for arg in args {
        if let Some(string) = string_literal(arg) {
            if found.is_some() {
                return None;
            }
            found = Some(string);
        }
    }
    found
}

fn exactly_one_closure(args: &[LuaExpr]) -> Option<LuaClosureExpr> {
    let mut found = None;
    for arg in args {
        if let LuaExpr::ClosureExpr(closure) = arg {
            if found.is_some() {
                return None;
            }
            found = Some(closure.clone());
        }
    }
    found
}

fn optional_one_table(args: &[LuaExpr]) -> Option<LuaTableExpr> {
    let mut found = None;
    for arg in args {
        if let LuaExpr::TableExpr(table) = arg {
            if found.is_some() {
                return None;
            }
            found = Some(table.clone());
        }
    }
    found
}

fn register_type_decl(
    db: &mut DbIndex,
    file_id: FileId,
    name: &str,
    range: TextRange,
) -> LuaTypeDeclId {
    let id = LuaTypeDeclId::global(name);
    let simple_name = id.get_simple_name().to_string();
    db.get_type_index_mut().add_type_decl(
        file_id,
        LuaTypeDecl::new(
            file_id,
            range,
            simple_name,
            LuaDeclTypeKind::Class,
            FlagSet::default(),
            id.clone(),
        ),
    );
    id
}

fn bind_class_global_name(
    db: &mut DbIndex,
    file_id: FileId,
    name: &str,
    range: TextRange,
    class_id: &LuaTypeDeclId,
) {
    let decl_id = if let Some(existing) = db
        .get_global_index()
        .get_global_decl_ids(name)
        .and_then(|ids| ids.first().copied())
    {
        existing
    } else {
        let decl = LuaDecl::new(
            name,
            file_id,
            range,
            LuaDeclExtra::Global {
                kind: LuaSyntaxKind::LiteralExpr.into(),
            },
            None,
        );
        let decl_id = decl.get_id();
        if let Some(tree) = db.get_decl_index_mut().get_decl_tree_mut(&file_id) {
            tree.add_decl(decl);
        }
        db.get_global_index_mut().add_global_decl(name, decl_id);
        decl_id
    };

    bind_type(
        db,
        decl_id.into(),
        LuaTypeCache::DocType(LuaType::Def(class_id.clone())),
    );
}

fn add_call_ctor(db: &mut DbIndex, file_id: FileId, class_id: &LuaTypeDeclId, range: TextRange) {
    if db
        .get_operator_index()
        .get_operators(&class_id.clone().into(), LuaOperatorMetaMethod::Call)
        .is_some()
    {
        return;
    }

    let operator = LuaOperator::new(
        class_id.clone().into(),
        LuaOperatorMetaMethod::Call,
        file_id,
        range,
        OperatorFunction::Call {
            params: vec![],
            ret: LuaType::Ref(class_id.clone()),
        },
    );
    db.get_operator_index_mut().add_operator(operator);
}

fn analyze_class_body(
    db: &mut DbIndex,
    file_id: FileId,
    class_id: &LuaTypeDeclId,
    closure: LuaClosureExpr,
) {
    let Some(block) = closure.get_block() else {
        return;
    };
    for stat in block.get_stats() {
        match stat {
            LuaStat::CallExprStat(call_stat) => {
                if let Some(call) = call_stat.get_call_expr() {
                    analyze_property(db, file_id, class_id, call);
                }
            }
            LuaStat::FuncStat(func) => {
                analyze_method(db, file_id, class_id, func);
            }
            _ => {}
        }
    }
}

fn analyze_property(
    db: &mut DbIndex,
    file_id: FileId,
    class_id: &LuaTypeDeclId,
    call: LuaCallExpr,
) {
    let Some(property) = match_property(&call) else {
        return;
    };
    let ty = property
        .table
        .as_ref()
        .map(|table| property_type_from_table(db, file_id, table))
        .unwrap_or(LuaType::Any);
    add_class_member(
        db,
        file_id,
        class_id,
        property.name_expr.get_syntax_id(),
        LuaMemberKey::Name(property.name.into()),
        LuaMemberFeature::FileFieldDecl,
        ty,
    );
}

fn property_type_from_table(db: &DbIndex, file_id: FileId, table: &LuaTableExpr) -> LuaType {
    for field in table.get_fields() {
        let Some(key) = field.get_field_key() else {
            continue;
        };
        let Some(name_token) = key.get_name() else {
            continue;
        };
        if name_token.get_name_text() != "type" {
            continue;
        }
        if let Some(value) = field.get_value_expr() {
            return resolve_ploop_type(db, file_id, &value);
        }
    }
    LuaType::Any
}

fn resolve_ploop_type(db: &DbIndex, file_id: FileId, expr: &LuaExpr) -> LuaType {
    let name = match expr {
        LuaExpr::NameExpr(name) => name.get_name_text(),
        LuaExpr::IndexExpr(index) => index
            .get_name_token()
            .map(|token| token.get_name_text().to_string()),
        _ => None,
    };
    let Some(name) = name else {
        return LuaType::Any;
    };
    match name.as_str() {
        "String" => LuaType::String,
        "Number" => LuaType::Number,
        "Boolean" => LuaType::Boolean,
        _ => db
            .get_type_index()
            .find_type_decl(file_id, &name, None)
            .map(|decl| LuaType::Ref(decl.get_id().clone()))
            .unwrap_or(LuaType::Any),
    }
}

fn analyze_method(
    db: &mut DbIndex,
    file_id: FileId,
    class_id: &LuaTypeDeclId,
    func: LuaFuncStat,
) -> Option<()> {
    let LuaVarExpr::NameExpr(name_expr) = func.get_func_name()? else {
        return None;
    };
    let name = name_expr.get_name_text()?;
    let closure = func.get_closure()?;
    let signature_id = LuaSignatureId::from_closure(file_id, &closure);
    add_class_member(
        db,
        file_id,
        class_id,
        name_expr.get_syntax_id(),
        LuaMemberKey::Name(name.into()),
        LuaMemberFeature::FileMethodDecl,
        LuaType::Signature(signature_id),
    );
    bind_self_param(db, file_id, class_id, &closure, signature_id);
    Some(())
}

fn bind_self_param(
    db: &mut DbIndex,
    file_id: FileId,
    class_id: &LuaTypeDeclId,
    closure: &LuaClosureExpr,
    signature_id: LuaSignatureId,
) -> Option<()> {
    let first_param = closure.get_params_list()?.get_params().next()?;
    let param_name = first_param.get_name_token()?;
    if param_name.get_name_text() != "self" {
        return Some(());
    }

    let decl_id = LuaDeclId::new(file_id, first_param.get_position());
    bind_type(
        db,
        decl_id.into(),
        LuaTypeCache::DocType(LuaType::Ref(class_id.clone())),
    );

    if let Some(signature) = db.get_signature_index_mut().get_mut(&signature_id)
        && let Some(idx) = signature.find_param_idx("self")
    {
        signature.param_docs.insert(
            idx,
            LuaDocParamInfo {
                name: "self".to_string(),
                type_ref: LuaType::Ref(class_id.clone()),
                nullable: false,
                description: None,
                attributes: None,
            },
        );
    }

    Some(())
}

fn add_class_member(
    db: &mut DbIndex,
    file_id: FileId,
    class_id: &LuaTypeDeclId,
    syntax_id: emmylua_parser::LuaSyntaxId,
    key: LuaMemberKey,
    feature: LuaMemberFeature,
    ty: LuaType,
) {
    let member_id = LuaMemberId::new(syntax_id, file_id);
    let member = LuaMember::new(member_id, key.clone(), feature, None);
    db.get_member_index_mut()
        .add_member(LuaMemberOwner::Type(class_id.clone()), member);
    db.get_type_index_mut()
        .bind_type(member_id.into(), LuaTypeCache::DocType(ty));
    db.get_reference_index_mut()
        .add_index_reference(key, file_id, syntax_id);
}
