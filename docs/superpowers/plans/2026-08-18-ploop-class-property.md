# PLoop class / property 第一刀 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让分析器把 `class "Name" (function(_ENV) ... end)` 和 `property "X" { type = T }` 降解进现有 `LuaTypeDecl` / `LuaMember`，从而补全、悬停、跳转能看见 PLoop 类。

**Architecture:** 不改 parser。在 `decl → doc → **ploop** → flow → lua → unresolve` 插入一趟只读 CST、只写索引的 pass。识别必须按链式调用：`class "Person" (function(_ENV) end)` 是两次 `LuaCallExpr`，外层 prefix 是内层 `class "Person"`，外层实参是闭包。

**Tech Stack:** Rust, `emmylua_parser` CST, `emmylua_code_analysis` `DbIndex` / `VirtualWorkspace`

## Global Constraints

- 不改 `emmylua_parser` 的语法；parser 测试只锁定 CST 形状。
- crate 包名保持 `emmylua_*`；不改 LSP handler。
- 不做 inherit / enum / `__Arguments__` / Module 环境树 / 表形式 class。
- 测试用 `VirtualWorkspace`，命令：`cargo test -p emmylua_code_analysis --lib compilation::analyzer::ploop` 与 `cargo test -p emmylua_parser --lib syntax::node::lua::test::tests::test_ploop_`。
- `self` 的语义类型必须从方法**体内**的 `LuaNameExpr` 取（`ParamName` token 走 `signature.param_docs`，和 `bind_type` 不是同一条路）。
- 构造：给类型加 `LuaOperatorMetaMethod::Call` + `OperatorFunction::Call { params: vec![], ret: LuaType::Ref(id) }`，并把全局名绑成 `LuaType::Def(id)`。

---

## File structure

| 文件 | 职责 |
| --- | --- |
| `crates/emmylua_code_analysis/src/compilation/analyzer/mod.rs` | `mod ploop`；`doc` 之后 `run_analysis::<ploop::PloopAnalysisPipeline>` |
| `crates/emmylua_code_analysis/src/compilation/analyzer/ploop/mod.rs` | pipeline，遍历 `LuaCallExpr` |
| `crates/emmylua_code_analysis/src/compilation/analyzer/ploop/class.rs` | 识别与降解 |
| `crates/emmylua_code_analysis/src/compilation/analyzer/ploop/tests.rs` | 验收测试 |
| `crates/emmylua_code_analysis/src/db_index/declaration/mod.rs` | 增加 `get_decl_tree_mut`，以便插入合成全局名 |
| `crates/emmylua_parser/src/syntax/node/lua/test.rs` | 把探索测试改成严格 CST 断言 |

关键 API（已存在）：

- `LuaTypeDecl::new` + `LuaTypeDeclId::global` + `LuaDeclTypeKind::Class`
- `LuaMember::new` + `LuaMemberOwner::Type` + `LuaMemberFeature::FileFieldDecl|FileMethodDecl`
- `bind_type`（`compilation/analyzer/common/mod.rs`）
- `LuaSignatureId::from_closure`
- `LuaOperator::new` + `OperatorFunction::Call`
- `LuaDecl::new(..., LuaDeclExtra::Global { kind }, None)` + `LuaGlobalIndex::add_global_decl`
- 参数 `LuaDeclId::new(file_id, param.get_position())`（decl pass 已建 Param）

识别伪代码：

```rust
fn match_class_def(call: &LuaCallExpr) -> Option<(String, TextRange, LuaLiteralExpr, LuaClosureExpr)> {
    // 链式: class "Name" (function ... )
    if let Some(LuaExpr::CallExpr(inner)) = call.get_prefix_expr() {
        let name_expr = match inner.get_prefix_expr()? { LuaExpr::NameExpr(n) => n, _ => return None };
        if name_expr.get_name_text()?.as_str() != "class" { return None; }
        let (name, range, lit) = exactly_one_string_arg(&inner)?;
        let closure = exactly_one_closure_arg(call)?;
        return Some((name, range, lit, closure));
    }
    // 一次调用: class("Name", function ... )
    let name_expr = match call.get_prefix_expr()? { LuaExpr::NameExpr(n) => n, _ => return None };
    if name_expr.get_name_text()?.as_str() != "class" { return None; }
    let (name, range, lit) = exactly_one_string_among_args(call)?;
    let closure = exactly_one_closure_among_args(call)?;
    Some((name, range, lit, closure))
}
```

`property` 同构；无 table 的 `property "Name"` 走一次调用路径。只扫描定义体闭包的直接 `LuaStat`。

---

### Task 1: 锁定链式调用 CST

**Files:**
- Modify: `crates/emmylua_parser/src/syntax/node/lua/test.rs`

- [ ] **Step 1: 把 `test_ploop_class_call_shape` 改成严格断言**

外层 `calls[0]`：prefix 是 `CallExpr`，唯一实参是 `ClosureExpr`。
内层 `calls[1]`：prefix 是 `NameExpr("class")`，唯一实参是字符串 `"Person"`。
`property "Name" { type = String }` 同样：外层 prefix 是 `CallExpr`，实参是 `TableExpr`。

- [ ] **Step 2: 跑测试确认通过**

Run: `cargo test -p emmylua_parser --lib syntax::node::lua::test::tests::test_ploop_ -- --nocapture`

- [ ] **Step 3: 不单独提交，并入本切片最后一次 commit**

---

### Task 2: 登记 class 类型（TDD）

**Files:**
- Create: `crates/emmylua_code_analysis/src/compilation/analyzer/ploop/{mod,class,tests}.rs`
- Modify: `crates/emmylua_code_analysis/src/compilation/analyzer/mod.rs`
- Modify: `crates/emmylua_code_analysis/src/db_index/declaration/mod.rs`

- [ ] **Step 1: 写失败测试 `test_ploop_registers_class`**

```rust
let file_id = ws.def(r#"
    class "Person" (function(_ENV)
    end)
"#);
let db = ws.analysis.compilation.get_db();
let decl = db.get_type_index().find_type_decl(file_id, "Person", None)
    .expect("Person class should exist");
assert!(decl.is_class());
```

- [ ] **Step 2: 跑测试确认失败**

Expected: `Person class should exist` panic / None。

- [ ] **Step 3: 最小实现**

1. `LuaDeclIndex::get_decl_tree_mut`
2. 空 `PloopAnalysisPipeline` 挂进 `analyze()`
3. `match_class_def` + `LuaTypeDecl::new(..., Class, ..., LuaTypeDeclId::global(&name))` + `add_type_decl`

- [ ] **Step 4: 测试通过**

---

### Task 3: 全局名 + 构造 + property + 方法 + self

**Files:** 同上 `class.rs` / `tests.rs`

必须覆盖的测试（均可在 `tests.rs`）：

1. `test_ploop_class_name_is_def`：`ws.expr_ty("Person")` 为 `LuaType::Def`
2. `test_ploop_constructs_instance`：`ws.expr_ty("Person()")` 为 `LuaType::Ref`
3. `test_ploop_property_type_on_self`：方法体内 `self.Name` 为 `LuaType::String`
4. `test_ploop_self_is_class_ref`：方法体内 `self` 为 `LuaType::Ref(Person)`
5. `test_ploop_members_include_name_and_greet`：`get_members(Type(Person))` 含 `Name` 与 `Greet`
6. `test_ploop_ignores_unrelated_call`：`foo("Person", function(_ENV) ... end)` 不产生类型
7. `test_ploop_nested_ploop_env`：`PLoop(function(_ENV) class "Person" ... end)` 仍登记
8. （额外）`test_ploop_parenthesized_class_call`：`class("Person", function(_ENV) end)` 也登记

实现要点：

- 无同名 global 时，在类名字符串 range 上插入 `LuaDeclExtra::Global`，`add_global_decl`，`bind_type(DocType(Def(id)))`。
- 已有同名 global：只 `bind_type`，不插入第二条。
- `__call`：`OperatorFunction::Call { params: vec![], ret: LuaType::Ref(id) }`。
- property：`FileFieldDecl`，member id = 字符串字面量 expr；`type = String/Number/Boolean` 映射到对应 `LuaType`；其它 `NameExpr` 走 `find_type_decl` 得 `Ref`，否则 `Any`。
- `function Name(self)`：仅 `LuaVarExpr::NameExpr`；member id = 函数名 expr；类型 `Signature(from_closure)`；若第一参数名为 `self`，对该 `LuaDeclId` `bind_type(DocType(Ref(id)))`，并写入 `signature.param_docs[0]`（decl pass 已填 `signature.params`）。
- 只处理定义体直接语句：`CallExprStat` / `FuncStat`。

- [ ] **Step 1: 先写上述失败测试并确认失败原因是缺语义而不是测试写错**
- [ ] **Step 2: 实现降解**
- [ ] **Step 3: `cargo test -p emmylua_code_analysis --lib compilation::analyzer::ploop` 全绿**
- [ ] **Step 4: `cargo test -p emmylua_code_analysis --lib` 确认无回归**

---

### Task 4: Commit

```bash
git add docs/superpowers/specs/2026-08-18-ploop-class-property-design.md \
        docs/superpowers/plans/2026-08-18-ploop-class-property.md \
        crates/emmylua_parser/src/syntax/node/lua/test.rs \
        crates/emmylua_code_analysis/src/compilation/analyzer/mod.rs \
        crates/emmylua_code_analysis/src/compilation/analyzer/ploop \
        crates/emmylua_code_analysis/src/db_index/declaration/mod.rs
git commit -m "$(cat <<'EOF'
feat: degrade PLoop class/property into type index

Recognize chained class/property calls and register LuaTypeDecl,
members, self, and a default __call constructor.
EOF
)"
```
