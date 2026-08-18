use emmylua_parser::{LuaAstNode, LuaExpr, LuaIndexExpr, LuaNameExpr};
use rowan::NodeOrToken;

use crate::{LuaMemberKey, LuaMemberOwner, LuaType, LuaTypeDeclId, VirtualWorkspace};

const PERSON_CLASS: &str = r#"
class "Person" (function(_ENV)
    property "Name" { type = String }
    function Greet(self)
        print(self.Name)
    end
end)
"#;

fn find_self_name_expr(ws: &VirtualWorkspace, file_id: crate::FileId) -> LuaNameExpr {
    let model = ws
        .analysis
        .compilation
        .get_semantic_model(file_id)
        .expect("semantic model");
    model
        .get_root()
        .descendants::<LuaNameExpr>()
        .find(|name| name.get_name_text().as_deref() == Some("self"))
        .expect("self name expr in method body")
}

fn find_self_name_index(ws: &VirtualWorkspace, file_id: crate::FileId) -> LuaIndexExpr {
    let model = ws
        .analysis
        .compilation
        .get_semantic_model(file_id)
        .expect("semantic model");
    model
        .get_root()
        .descendants::<LuaIndexExpr>()
        .find(|index| {
            let Some(LuaExpr::NameExpr(prefix)) = index.get_prefix_expr() else {
                return false;
            };
            prefix.get_name_text().as_deref() == Some("self")
        })
        .expect("self.Name index expr")
}

#[test]
fn test_ploop_registers_class() {
    let mut ws = VirtualWorkspace::new();
    let file_id = ws.def(PERSON_CLASS);
    let db = ws.analysis.compilation.get_db();
    let decl = db
        .get_type_index()
        .find_type_decl(file_id, "Person", None)
        .expect("Person class should exist");
    assert!(decl.is_class());
}

#[test]
fn test_ploop_class_name_is_def() {
    let mut ws = VirtualWorkspace::new();
    ws.def(PERSON_CLASS);
    let ty = ws.expr_ty("Person");
    match ty {
        LuaType::Def(id) => assert_eq!(id.get_name(), "Person"),
        other => panic!("expected Def(Person), got {other:?}"),
    }
}

#[test]
fn test_ploop_constructs_instance() {
    let mut ws = VirtualWorkspace::new();
    ws.def(PERSON_CLASS);
    let ty = ws.expr_ty("Person()");
    match ty {
        LuaType::Ref(id) => assert_eq!(id.get_name(), "Person"),
        other => panic!("expected Ref(Person), got {other:?}"),
    }
}

#[test]
fn test_ploop_property_type_on_self() {
    let mut ws = VirtualWorkspace::new();
    let file_id = ws.def(PERSON_CLASS);
    let index = find_self_name_index(&ws, file_id);
    let model = ws
        .analysis
        .compilation
        .get_semantic_model(file_id)
        .expect("semantic model");
    let info = model
        .get_semantic_info(NodeOrToken::Node(index.syntax().clone()))
        .expect("semantic info for self.Name");
    assert_eq!(info.typ, LuaType::String);
}

#[test]
fn test_ploop_self_is_class_ref() {
    let mut ws = VirtualWorkspace::new();
    let file_id = ws.def(PERSON_CLASS);
    let self_expr = find_self_name_expr(&ws, file_id);
    let model = ws
        .analysis
        .compilation
        .get_semantic_model(file_id)
        .expect("semantic model");
    let info = model
        .get_semantic_info(NodeOrToken::Node(self_expr.syntax().clone()))
        .expect("semantic info for self");
    match info.typ {
        LuaType::Ref(id) => assert_eq!(id.get_name(), "Person"),
        other => panic!("expected Ref(Person) for self, got {other:?}"),
    }
}

#[test]
fn test_ploop_members_include_name_and_greet() {
    let mut ws = VirtualWorkspace::new();
    ws.def(PERSON_CLASS);
    let db = ws.analysis.compilation.get_db();
    let owner = LuaMemberOwner::Type(LuaTypeDeclId::global("Person"));
    let members = db
        .get_member_index()
        .get_members(&owner)
        .expect("Person members");
    let keys: Vec<_> = members
        .iter()
        .filter_map(|member| match member.get_key() {
            LuaMemberKey::Name(name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert!(keys.contains(&"Name"), "members={keys:?}");
    assert!(keys.contains(&"Greet"), "members={keys:?}");
}

#[test]
fn test_ploop_ignores_unrelated_call() {
    let mut ws = VirtualWorkspace::new();
    let file_id = ws.def(
        r#"
        foo("Person", function(_ENV)
            property "Name" { type = String }
        end)
        "#,
    );
    let db = ws.analysis.compilation.get_db();
    assert!(
        db.get_type_index()
            .find_type_decl(file_id, "Person", None)
            .is_none(),
        "unrelated foo() call should not register Person"
    );
}

#[test]
fn test_ploop_nested_ploop_env() {
    let mut ws = VirtualWorkspace::new();
    let file_id = ws.def(
        r#"
        PLoop(function(_ENV)
            class "Person" (function(_ENV)
                property "Name" { type = String }
            end)
        end)
        "#,
    );
    let db = ws.analysis.compilation.get_db();
    let decl = db
        .get_type_index()
        .find_type_decl(file_id, "Person", None)
        .expect("Person inside PLoop() should still be registered");
    assert!(decl.is_class());
}

#[test]
fn test_ploop_parenthesized_class_call() {
    let mut ws = VirtualWorkspace::new();
    let file_id = ws.def(
        r#"
        class("Person", function(_ENV)
            property("Name", { type = String })
        end)
        "#,
    );
    let db = ws.analysis.compilation.get_db();
    let decl = db
        .get_type_index()
        .find_type_decl(file_id, "Person", None)
        .expect("parenthesized class() should register Person");
    assert!(decl.is_class());
}
