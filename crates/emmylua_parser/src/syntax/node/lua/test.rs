#[cfg(test)]
mod tests {
    use crate::{
        LuaAstNode, LuaCallExpr, LuaIndexExpr, LuaNameExpr, LuaParser, LuaSyntaxTree, ParserConfig,
        PathTrait,
    };

    fn get_tree(code: &str) -> LuaSyntaxTree {
        let config = ParserConfig::default();

        LuaParser::parse(code, config)
    }

    #[test]
    fn test_call_access_path() {
        let code = "call.ddd()";
        let tree = get_tree(code);
        let root = tree.get_chunk_node();
        let call_expr = root.descendants::<LuaCallExpr>().next().unwrap();
        assert_eq!(call_expr.get_access_path().unwrap(), "call.ddd");
    }

    #[test]
    fn test_call_access_path2() {
        let code = "call[1].aaa.bbb.ccc()";
        let tree = get_tree(code);
        let root = tree.get_chunk_node();
        let call_expr = root.descendants::<LuaCallExpr>().next().unwrap();
        assert_eq!(call_expr.get_access_path().unwrap(), "call.1.aaa.bbb.ccc");
    }

    #[test]
    fn test_name_access_path() {
        let code = "local a = name";
        let tree = get_tree(code);
        let root = tree.get_chunk_node();
        let name_expr = root.descendants::<LuaNameExpr>().next().unwrap();
        assert_eq!(name_expr.get_access_path().unwrap(), "name");
    }

    #[test]
    fn test_index_expr_access_path() {
        let code = "local a = name.bbb.ccc";
        let tree = get_tree(code);
        let root = tree.get_chunk_node();
        let index_expr = root.descendants::<LuaIndexExpr>().next().unwrap();
        assert_eq!(index_expr.get_access_path().unwrap(), "name.bbb.ccc");
    }

    #[test]
    fn test_index_expr_access_path2() {
        let code = "local a = name[okok.yes]";
        let tree = get_tree(code);
        let root = tree.get_chunk_node();
        let index_expr = root.descendants::<LuaIndexExpr>().next().unwrap();
        assert_eq!(index_expr.get_access_path().unwrap(), "name.[okok.yes]");
    }

    #[test]
    fn test_ploop_class_is_chained_calls() {
        use crate::LuaExpr;

        let tree = get_tree(r#"class "Person" (function(_ENV) end)"#);
        let calls: Vec<_> = tree.get_chunk_node().descendants::<LuaCallExpr>().collect();
        assert_eq!(calls.len(), 2, "class name + body is two CallExprs");

        match calls[0].get_prefix_expr() {
            Some(LuaExpr::CallExpr(_)) => {}
            other => panic!("outer prefix should be CallExpr, got {other:?}"),
        }
        let outer_args: Vec<_> = calls[0].get_args_list().unwrap().get_args().collect();
        assert_eq!(outer_args.len(), 1);
        assert!(matches!(outer_args[0], LuaExpr::ClosureExpr(_)));

        match calls[1].get_prefix_expr() {
            Some(LuaExpr::NameExpr(name)) => {
                assert_eq!(name.get_name_text().as_deref(), Some("class"));
            }
            other => panic!("inner prefix should be NameExpr(class), got {other:?}"),
        }
        let inner_args: Vec<_> = calls[1].get_args_list().unwrap().get_args().collect();
        assert_eq!(inner_args.len(), 1);
        match &inner_args[0] {
            LuaExpr::LiteralExpr(lit) => {
                let crate::LuaLiteralToken::String(s) = lit.get_literal().unwrap() else {
                    panic!("inner arg should be string literal");
                };
                assert_eq!(s.get_value(), "Person");
            }
            other => panic!("inner arg should be LiteralExpr, got {other:?}"),
        }
    }

    #[test]
    fn test_ploop_property_is_chained_calls() {
        use crate::LuaExpr;

        let tree = get_tree(r#"property "Name" { type = String }"#);
        let calls: Vec<_> = tree.get_chunk_node().descendants::<LuaCallExpr>().collect();
        assert_eq!(calls.len(), 2, "property name + table is two CallExprs");

        match calls[0].get_prefix_expr() {
            Some(LuaExpr::CallExpr(_)) => {}
            other => panic!("outer prefix should be CallExpr, got {other:?}"),
        }
        let outer_args: Vec<_> = calls[0].get_args_list().unwrap().get_args().collect();
        assert_eq!(outer_args.len(), 1);
        assert!(matches!(outer_args[0], LuaExpr::TableExpr(_)));

        match calls[1].get_prefix_expr() {
            Some(LuaExpr::NameExpr(name)) => {
                assert_eq!(name.get_name_text().as_deref(), Some("property"));
            }
            other => panic!("inner prefix should be NameExpr(property), got {other:?}"),
        }
        let inner_args: Vec<_> = calls[1].get_args_list().unwrap().get_args().collect();
        assert_eq!(inner_args.len(), 1);
        match &inner_args[0] {
            LuaExpr::LiteralExpr(lit) => {
                let crate::LuaLiteralToken::String(s) = lit.get_literal().unwrap() else {
                    panic!("inner arg should be string literal");
                };
                assert_eq!(s.get_value(), "Name");
            }
            other => panic!("inner arg should be LiteralExpr, got {other:?}"),
        }
    }
}
