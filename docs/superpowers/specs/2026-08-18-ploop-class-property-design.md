# PLoop class / property 第一刀设计

日期：2026-08-18  
仓库：`emmylua-analyzer-rust-ploop`  
范围：只做 `class` + `property` + 类方法上的 `self`，让现有补全 / 悬停 / 跳转吃到类型。

## 背景与前提

PLoop 不是新语言。`class`、`property` 是私有 `_ENV` 上的普通 Lua 函数；

```lua
class "Person" (function(_ENV)
    property "Name" { type = String }
    function Greet(self)
        print(self.Name)
    end
end)
```

在 CST 里这是**链式调用**，不是一次调用两个参数。Lua 里 `f "str" (expr)` 会解析成两次 `LuaCallExpr`：

```
外层 CallExpr
  prefix = 内层 CallExpr(class "Person")
  args   = [ClosureExpr]
内层 CallExpr
  prefix = NameExpr("class")
  args   = [Literal "Person"]
```

`property "Name" { type = String }` 同理：外层 prefix 是 `property "Name"` 这次调用，外层实参是 table。

Lua 解析器已经能完整解析。语言服务器缺的是定义期语义：这段调用在构造类型，而不是随便调函数。

EmmyLua 分析器已有完整类型索引：`---@class` 在 decl pass 登记 `LuaTypeDecl`，`---@field` 在 doc pass 挂 `LuaMember`，补全 / 悬停 / 定义跳转只读 `DbIndex`。第一刀把 PLoop 降解进这套索引，不改 parser，不改 LSP handler。

## 目标与非目标

### 目标（验收）

在 `VirtualWorkspace` 中定义上面这段 PLoop 代码之后：

1. 类型索引里存在名为 `Person` 的 `LuaDeclTypeKind::Class`。
2. `Person` 作为名字表达式解析为 `LuaType::Def(Person)`。
3. `Person()` 的返回类型是 `LuaType::Ref(Person)`（实例）。
4. 在 `Greet` 方法体内，`self` 的类型是 `LuaType::Ref(Person)`（或等价的该类引用）。
5. `self.Name` 的类型来自 `property` 的 `type` 字段；`type = String` 时为 `LuaType::String`。
6. `self.` 的成员列表包含 `Name` 和 `Greet`。
7. 跳转到 `Name` 落在 `property "Name"` 的字符串实参；跳转到 `Greet` 落在 `function Greet` 的函数名。

以上 1–6 由 `emmylua_code_analysis` 单测锁定。第 7 条由成员 `LuaMemberId` 指向对应 CST 节点保证，不在第一刀加 LSP 集成测试。

### 非目标（明确不做）

- 改 `emmylua_parser` 或发明 PLoop token。
- `inherit` / `extend` / `super`。
- `enum` / `struct` / `interface` / `event`。
- `namespace` / `import` / `Module` / `Application` 的环境解析（见下方「嵌套」：包在 `PLoop`/`Module` 闭包里的 `class` 仍会被扫到）。
- `__Static__`、`__Arguments__`、`__ctor` 之外的构造约定、getter/setter、indexer、attribute 系统。
- 表形式 `class "Person" { Name = String }` 与字符串形式 `class "Person" [[ ... ]]`。
- 配置开关。本 fork 默认开启，看到匹配的调用就降解。
- 客户端 middleware、注解生成、诊断文案本地化。

## 架构

现有流水线：

```
decl → doc → flow → lua → unresolve
```

插入：

```
decl → doc → ploop → flow → lua → unresolve
```

放在 `doc` 之后、`flow`/`lua` 之前，是因为：

- 类型声明和成员必须在推断 `self.` 之前进入 `DbIndex`。
- 不碰 parser；ploop pass 只读 CST、只写索引。
- 不改 `emmylua_ls` 的 completion / hover / definition handler。

新增模块：

| 文件 | 职责 |
| --- | --- |
| `crates/emmylua_code_analysis/src/compilation/analyzer/ploop/mod.rs` | `PloopAnalysisPipeline`，按文件遍历 `LuaCallExpr` |
| `crates/emmylua_code_analysis/src/compilation/analyzer/ploop/class.rs` | 识别 `class` 调用、登记类型、挂成员、绑 `self`、登记构造 |
| `crates/emmylua_code_analysis/src/compilation/analyzer/ploop/tests.rs` | `VirtualWorkspace` 验收测试 |
| `crates/emmylua_code_analysis/src/compilation/analyzer/mod.rs` | `mod ploop`，在 `doc` 之后 `run_analysis::<ploop::PloopAnalysisPipeline>` |

## 识别规则（无歧义）

PLoop 源码里常见的是无括号链式调用。第一刀同时识别两种合法 Lua 写法。

### class：链式（主路径）

匹配外层 `LuaCallExpr`，**同时**满足：

1. `get_prefix_expr()` 是 `LuaExpr::CallExpr`（内层调用）。
2. 内层 `get_prefix_expr()` 是 `LuaExpr::NameExpr`，名字文本恰好为 `class`（大小写敏感，不匹配 `Class` / `M.class`）。
3. 内层实参**恰好一个**，且是字符串字面量。类名是该字符串的值，允许含点（`"System.Person"` 的类型 id 用完整字符串，与 `LuaTypeDeclId::global` 一致）。
4. 外层实参**恰好一个**，且是 `LuaClosureExpr`，作为定义体。

内层那次只有字符串、没有闭包的 `class "Person"` **单独出现时不登记类型**。遍历到它时因缺少闭包而跳过；真正登记的是带闭包的外层调用。

### class：一次调用（次路径）

也匹配 `class("Person", function(_ENV) ... end)` 这种括号写法：

1. `get_prefix_expr()` 是 `LuaExpr::NameExpr`，名字恰好为 `class`。
2. 实参里**恰好一个**字符串字面量，作为类名。
3. 实参里**恰好一个** `LuaClosureExpr`，作为定义体。
4. 允许还有其它实参（例如将来的父类引用）；第一刀忽略它们，只要 2、3 仍各恰好一个。

不匹配则整段跳过。因此 `foo("Person", function() end)` 不会变成类。

定义体是该闭包的函数体。只扫描这个闭包的直接语句，不递归扫描闭包内再套的闭包（避免把嵌套 `class` 的方法挂到外层）。嵌套的 `class "Child" (function(_ENV) ... end)` 作为另一次顶层 `LuaCallExpr` 遍历会被单独处理。

`PLoop(function(_ENV) class "Person" (function(_ENV) ... end) end)` 能工作：外层是普通调用，内层 `class` 调用仍满足规则 1–3。第一刀不理解 `Module` 的环境树，但也不需要它才能看见内层 `class`。

## 降解规则

对每个匹配的 `class` 调用，按顺序执行。

### 1. 登记类型

用类名字符串登记 `LuaTypeDecl`：

- `kind = LuaDeclTypeKind::Class`
- `id = LuaTypeDeclId::global(name)`（与无 namespace 的 `---@class` 相同）
- `range` = 类名字符串 token 的 `TextRange`
- `file_id` = 当前文件

若同名全局 class 已存在，按现有 `add_type_decl` 合并 location，不新建冲突类型。

### 2. 登记可调用的类名

PLoop 会把类对象写进当前环境，源码里类名只出现在字符串里。分析器需要一个可解析的名字：

- 若当前文件声明树里**没有**同名 global/local，则在类名字符串的 range 上插入 `LuaDeclExtra::Global`。
- 将该声明（新的或已有的）`bind_type` 为 `LuaTypeCache::DocType(LuaType::Def(class_id))`。

并给该类型加 `__call`：

- `LuaOperatorMetaMethod::Call`
- `OperatorFunction::Call { params: vec![], ret: LuaType::Ref(class_id) }`

这样 `Person()` 得到实例。第一刀不解析 `__ctor` / `function Person(self, ...)` 的形参作构造签名；构造永远是 `fun(...): Person`。

### 3. 成员：property

只扫描定义体闭包的**直接语句**。对其中的 `LuaCallExprStat` 取这次调用，按与 class 相同的链式/一次调用两种形状匹配 `property`：

- **链式（主路径）**：外层 prefix 是内层 `CallExpr`；内层 prefix 名为 `property` 且唯一实参是字符串（属性名）；外层唯一实参是 table（可缺省：没有外层调用、只有 `property "Name"` 时类型为 `Any`）。
- **一次调用（次路径）**：prefix 名为 `property`；恰好一个字符串实参作为属性名；可选一个 table 实参。

table 的赋值字段里找键名为 `type` 的字段。

`type` 值的类型解析（只做这些，否则 `LuaType::Any`）：

| 表达式 | 结果 |
| --- | --- |
| 名字 `String` | `LuaType::String` |
| 名字 `Number` | `LuaType::Number` |
| 名字 `Boolean` | `LuaType::Boolean` |
| 其它 `NameExpr` | `find_type_decl` 命中则 `LuaType::Ref(id)`，否则 `LuaType::Any` |
| `IndexExpr`（如 `System.String`） | 取最后一段名字，按上一行规则查找 |
| 其它 | `LuaType::Any` |

然后：

- `LuaMemberId` 用属性名那个字符串字面量表达式的 `syntax_id`（跳转落在 `property "Name"` 的字符串实参）
- `LuaMemberKey::Name(属性名)`
- `LuaMemberFeature::FileFieldDecl`
- `LuaMemberOwner::Type(class_id)`
- `bind_type(member_id, DocType(解析出的类型))`

忽略 `get` / `set` / `field` / `default` / `event` 等其它表字段。没有 table 的 `property "X"` 类型为 `LuaType::Any`。

### 4. 成员：function

定义体里的 `LuaFuncStat`（`function Name(...)`，非 `local function`，非 `function t:f()`）：

- 函数名来自 `get_func_name()` 的 `NameExpr`
- 加入 class：`LuaMemberFeature::FileMethodDecl`，key 为函数名
- `LuaMemberId` 用该函数名 `NameExpr` 的 syntax id（跳转落在 `function Greet` 的函数名）
- 成员类型绑成 `LuaType::Signature(LuaSignatureId::from_closure(file_id, &closure))`；闭包取自该 `LuaFuncStat`。decl pass 已经会为这个闭包建签名，这里只引用，不新建一套参数表。

`self` 绑定：若闭包参数列表**第一个参数名**为 `self`（大小写敏感），对该参数的 `LuaDeclId` 执行 `bind_type(..., DocType(LuaType::Ref(class_id)))`。

`function Person(self, ...)`（名与类名相同）和普通 `function Greet(self)` 用同一套规则。第一刀不单独建模 `__ctor`。

不处理 `local function`、`function obj:Method`、赋值形式 `Greet = function(self) end`。

## 错误处理

- 不匹配的调用：静默跳过。
- `property` 的 `type` 解析失败：成员仍登记，类型 `Any`，不发诊断。
- 同名 property 与 method：都登记，行为与现有重复 `@field` 一致（后写进入索引），第一刀不新增诊断。
- 本 pass 不引入新的 `DiagnosticCode`。

## 测试

文件：`crates/emmylua_code_analysis/src/compilation/analyzer/ploop/tests.rs`  
方式：`VirtualWorkspace::new()` + `def()`，与现有 `semantic/infer/test.rs` 相同。

必须覆盖：

1. **登记 class**：定义后 `db.get_type_index().find_type_decl` 能找到 `Person`，且 `is_class()`。
2. **property 类型**：在方法里对 `self.Name` 取语义类型，为 `LuaType::String`。
3. **self 类型**：`self` 名字 token 的语义类型为该类的 `Ref`。
4. **成员列表**：`get_members(LuaMemberOwner::Type(Person))` 含 `Name` 与 `Greet`。
5. **构造**：`local p = Person()` 中 `p` 的类型为 `Ref(Person)`。
6. **否定**：`foo("Person", function(_ENV) property "Name" { type = String } end)` 不产生 `Person` 类型。
7. **嵌套环境**：外层 `PLoop(function(_ENV) ... class "Person" ... end)` 仍能登记 `Person`。

不测：hover 文案、VS Code UI、跨文件 inherit。

## 风险与边界

- `class` 不是 PLoop、但恰好 `class("X", function() end)` 或 `class "X" (function() end)` 的代码会被误伤。第一刀接受；本产品面向 PLoop 工程。
- 全局插入 `Person` 可能与文件里已有的 `Person` 局部变量重叠。规则是：已有同名 local/global 则只 bind 类型，不插入第二条声明。
- `__call` 无参签名会让 `Person("Ann")` 在类型上也通过。第一刀接受，不在此时做 `__Arguments__`。
- `String` 映射到 `LuaType::String`，不是 PLoop 的 `System.String` struct。对补全和标量赋值已经够用；struct 校验留到后续。

## 后续切片（不在本次实现）

1. `inherit` / `extend` → `add_super_type`
2. `enum` / `struct` / `interface`
3. `__Arguments__` 与真实构造签名
4. namespace 解析顺序（与 PLoop `Environment.GetValue` 对齐）
5. 表形式 / 字符串形式 class 定义体
