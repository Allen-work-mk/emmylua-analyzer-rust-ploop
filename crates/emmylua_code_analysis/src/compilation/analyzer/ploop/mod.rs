mod class;

use emmylua_parser::{LuaAstNode, LuaCallExpr};

use crate::{compilation::analyzer::AnalysisPipeline, db_index::DbIndex, profile::Profile};

use super::AnalyzeContext;

pub struct PloopAnalysisPipeline;

impl AnalysisPipeline for PloopAnalysisPipeline {
    fn analyze(db: &mut DbIndex, context: &mut AnalyzeContext) {
        let _p = Profile::cond_new("ploop analyze", context.tree_list.len() > 1);
        let tree_list = context.tree_list.clone();
        for in_filed_tree in tree_list.iter() {
            for call in in_filed_tree.value.descendants::<LuaCallExpr>() {
                class::analyze_class_call(db, in_filed_tree.file_id, call);
            }
        }
    }
}

#[cfg(test)]
mod tests;
