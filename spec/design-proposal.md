# 独立协议设计提案：BranchSync v1

**评审基线：** `attyd` · `experiment/protocol-v2` · `7d0b735`  
**分析范围：** `docs/protocol.md`、`docs/protocol-r4-design.md`、`src/protocol/`、`shared/`、相关 HTTP 实现、参考客户端及 [#240](https://github.com/)（通过 `gh issue view 240` 读取）。

**建议将 r4 的同步机制和写入裁决机制抽成独立协议，而不是把整个 attyd 协议通用化。**

r4 最有价值的设计已经基本成立：

- 服务端不保存每个客户端的历史副本，就能提供局部差量恢复。
- 客户端不持有整棵树，就能验证自己关心的子树。
- 不依赖无限请求账本，就能实现固定请求的至多一次执行和有限历史内的结果裁决。
- 桌面端、浏览器和微控制器可以消费同一个权威状态的不同投影。

真正需要重新设计的是：**领域 Schema 注入、设备资源上限、流式解码契约，以及写入生命周期的通用表达。**

以下区分现有 r4 行为与建议新增的 v1 行为。未修改仓库文件，未进行设备实测。

---

# 1. 协议定位、核心抽象与命名

## 1.1 建议命名

**BranchSync — Partial State Replication & Serialized Operations**

中文：**局部状态树同步与串行操作协议**。

建议的工程名称：

| 名称 | 用途 |
|---|---|
| `branchsync` | 协议规范及主仓库 |
| `branchsync-core` | Rust 状态树、哈希、差量、写入裁决 |
| `branchsync-server` | Rust HTTP/SSE 服务端 |
| `@branchsync/client` | TypeScript 客户端 |
| `branchsync-c` | C99 嵌入式客户端 |
| `attyd-branchsync` | attyd 领域适配层 |

名称为建议名，未检查包注册表占用情况。

## 1.2 协议解决的问题

```text
                 有状态业务后端
       ┌─────────────┼─────────────┐
       │             │             │
   ACP Bridge     Book2Wiki    Agent Gateway
       │             │             │
       └─────────────┼─────────────┘
                     │
              Domain Adapter
           业务状态 → 声明式状态树
           业务操作 ← 写入准入结果
                     │
         ┌───────────▼────────────┐
         │      BranchSync        │
         │                        │
         │ Tree / Merkle / Window │
         │ Snapshot / Patch       │
         │ Admission / Outcome    │
         └───────────┬────────────┘
                     │ HTTP + SSE
          ┌──────────┼──────────┐
          │          │          │
       Browser    Desktop    ESP32-C3
       完整副本    局部副本    有界流式副本
```

协议只需要五个核心抽象：

| 抽象 | 职责 |
|---|---|
| `Tree` | 单一权威状态，由原子提交更新 |
| `Selection` | 客户端选择的节点路径及文本窗口 |
| `Replica` | 客户端持有的局部状态、路径版本和验证结果 |
| `Target` | 串行执行操作的逻辑资源 |
| `View` | 同一提交内产生的只读派生节点 |

`Target` 不必等于整棵树，也不必等于用户订阅的节点。

例如，ESP32 只读 `/views/S/output/latest`，却可以向 `/sessions/S` 提交操作。

## 1.3 明确“无状态”的含义

这里的无状态应定义为：

> **恢复协议不依赖服务端保存客户端历史状态。**

服务器仍然保存：

- 当前业务状态树；
- 节点版本及哈希缓存；
- 每个写入目标有限的操作记录；
- 活跃 SSE 连接的发送队列、订阅集合和最后发送版本。

连接断开后，服务端可以丢弃该连接的全部状态。客户端携带 `instance + have` 即可重新恢复，不需要持久化订阅 ID、历史事件日志或客户端确认游标。

这正是 r4 相对传统事件回放协议最值得保留的性质。

## 1.4 与 ACP、现有标准的边界

当前 `/api/v2` 是 attyd 自定义应用协议的命名空间。`docs/protocol.md` 已明确其版本独立于 ACP；当前 `admission.rs` 还直接引用 `agent_client_protocol::schema::v1`。

因此不建议称之为 ACP v2。

| 问题 | 使用的机制 |
|---|---|
| 编辑器/宿主与 Agent 交互 | ACP |
| 状态节点寻址 | RFC 6901 JSON Pointer |
| JSON 规范化 | RFC 8785 JCS |
| 内容哈希 | SHA-256 |
| 服务端推送 | SSE |
| 操作提交和条件读取 | HTTP |
| 消息结构约束 | JSON Schema 2020-12 |
| 局部状态恢复、窗口验证、写入裁决 | BranchSync |

不引入通用查询语言、CRDT、多主合并、持久消息队列或新的 Agent RPC 框架。

BranchSync 的前提是**单一权威提交顺序**，而不是多主离线编辑。

---

# 2. 数据模型与版本、哈希机制

## 2.1 状态树

直接保留 r4 的四类节点。

| 节点 | 自有内容 | 子节点 |
|---|---|---|
| `value` | 任意 JSON | 无 |
| `object` | 固定自有字段 | 命名子节点 |
| `map` | 动态键集合 | 每个键一个节点 |
| `list` | 长度 | 每个索引一个节点 |

**节点不是任意 JSON 字段。** 只有 Schema 声明的节点可以独立订阅、拥有路径版本及 Merkle 哈希。

例如：

```text
· /books                         map
  · /books/B                     object: {title, author}
    · /books/B/op                value
    · /books/B/ops               list
    · /books/B/chapters          list
      · /books/B/chapters/0      value
    · /books/B/progress          value

· /views/B/reading/latest        value
· /views/B/device/status         value
```

ESP32 可以只跟随最后两个视图和 `/books/B/op`，不需要下载所有章节。

### 新增：独立的 Domain Schema

当前树形状分别硬编码于：

- Rust `src/protocol/tree_doc.rs`
- Rust `src/protocol/tree_stream/params.rs::is_node`
- TypeScript `shared/tree-shape.ts::shapeAt`
- Rust/TS 两套文本位置识别逻辑

独立协议首先要消除这几处重复定义。

建议提供可声明、可生成代码的 Shape Schema：

```json
{
  "id": "reader.v1",
  "nodes": {
    "/books": {
      "kind": "map"
    },
    "/books/{bookId}": {
      "kind": "object",
      "children": ["op", "ops", "chapters", "progress"]
    },
    "/books/{bookId}/op": {
      "kind": "value",
      "schema": "OpHead"
    },
    "/books/{bookId}/chapters": {
      "kind": "list"
    },
    "/books/{bookId}/chapters/{index}": {
      "kind": "value",
      "text": ["/body"]
    },
    "/views/{bookId}/reading/latest": {
      "kind": "value",
      "text": ["/text"],
      "readonly": true
    }
  }
}
```

复杂领域可以增加带类型判别的文本位置规则，或者生成专用 resolver，覆盖 attyd 中 `Entry` 的多种内容结构。

Shape Schema 与 Wire JSON Schema 分开：

- **Wire Schema** 定义如何同步。
- **Shape Schema** 定义同步什么、如何解释和哈希。
- **Domain Schema** 定义具体业务字段和操作参数。

ESP32 可在编译时生成固定路径表，无需运行时加载 Schema。

## 2.2 版本模型

沿用 `tree.rs`。

```text
instance    服务端实例标识，128 位随机数
rev         全局提交版本
node.rev    节点自身最后变更版本
node.srev   整个子树的最大变更版本
```

```text
srev(node) = max(node.rev, srev(child₀), ...)
```

必要不变量：

1. 一次原子提交只增加一次全局 `rev`。
2. 无发布内容变化，不增加 `rev`。
3. 任何路径的内容发生变化，其 `srev` 必须推进。
4. 删除再创建、列表索引移动、派生视图切换，按路径而不是对象身份计算版本。
5. 不同 `instance` 的版本不可比较。
6. 客户端持有的是路径 `srev`，不是事件的全局 `rev`。

例如：

```text
全局 rev = 100

/books/B           srev = 98
/books/B/op        srev = 51
/books/B/progress  srev = 98
```

订阅 `/books/B/op` 的客户端持有版本 `51`。下一次该节点在提交 `105` 变化，增量必须是：

```json
{
  "path": "/books/B/op",
  "from": 51,
  "ops": []
}
```

实际 commit 中应携带真实变更 ops；这里仅展示版本链接关系。客户端不要求全局版本连续。

**建议 v1 限制版本、长度、偏移等整数为 `0..2^53-1`，保证 Rust、JavaScript、C99 一致。** C99 使用 `uint64_t` 接收。

## 2.3 无历史差量恢复

客户端声明：

```text
have=/books/B:80
```

服务端只需要当前树：

```text
srev ≤ 80  → 不发送内容
srev > 80  → 继续遍历
value      → 发送整个当前值
container  → 发送当前结构 + 变化子节点
```

map/object 总是发送新的完整键集合，list 发送当前长度，因此删除不需要 tombstone 日志。

这是 r4 最值得保留的算法：

> 不通过重放 `81..100` 的历史补丁恢复，而是使用当前状态及最后修改版本构造差量快照。

代价也要写入规范：大 map、list 的结构和哈希仍可能需要线性工作；`have` 不能保证响应大小只与更改字段数量成正比。

## 2.4 Merkle 哈希

保留 r4 的哈希格式，以复用现有验证向量。

```text
H      = SHA-256
J      = RFC 8785 JCS
U64    = 8 字节大端整数
||     = 字节连接
```

| 类型 | 哈希定义 |
|---|---|
| value | `H("v" ‖ J(value'))` |
| object | `H("o" ‖ J(own') ‖ ∥(J(name) ‖ childHash))` |
| map | `H("m" ‖ ∥(J(key) ‖ childHash))` |
| list | `H("l" ‖ U64(length) ‖ ∥childHash)` |

规则：

- 子节点哈希使用完整 32 字节。
- 对象键按 JCS 的 UTF-16 code unit 顺序排序。
- 线上节点哈希取 SHA-256 前 16 字节，base64url 无填充，22 字符。
- 文本链状态使用完整 32 字节，base64url 无填充，43 字符。
- 版本、路径、窗口大小不参加内容哈希。
- 文本位置替换为 `"#" + base64url(fullTextHash)` 后再计算 `value'`。

保留 r4 的双精度数值语义，同时建议业务精确大整数使用十进制字符串，避免浏览器精度损失。

## 2.5 链式文本与窗口

保留：

```text
L = 4096 bytes
```

按 UTF-8 字节从头贪心分段，不切断 Unicode 码点。

```text
c[-1] = 32 个零字节
c[i]  = H(c[i-1] || segment[i])

textHash = H("t" || U64(totalBytes) || c[last])
```

窗口：

```json
{
  "before": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
  "length": 12,
  "offset": 0,
  "text": "你好世界"
}
```

```text
length = 全文 UTF-8 字节数
offset = 窗口起点，必须是分段边界
before = 起点之前的链状态
text   = 从 offset 到结尾的文本
```

验证时：

```text
从 before 开始
    ↓
依次处理窗口中的完整段和末段
    ↓
得到 c[last]
    ↓
计算 textHash
    ↓
计算 valueHash
```

所以：

```text
Hash(完整文本) == Hash(任意合法窗口)
```

注意这个性质只适用于**同一个逻辑文本节点**。如果业务视图主动截断全文形成一个新的短字符串，那是另一份内容，拥有独立哈希。

### ESP32 实现上的关键点

客户端不需要持有 4096 字节文本才能计算一个段的 SHA-256。

只需保留：

- 当前段 SHA-256 context；
- 当前段已经接收的字节数；
- 上一段链状态；
- UTF-8 解码余量；
- 渲染所需的尾部环形缓冲。

末段追加时必须保留**未 finalize 的 SHA-256 context**，检查点使用 context 的复制品完成计算。只保存已经 finalize 的末段摘要不能继续原段追加。

---

# 3. 针对 #240 的协议级修订

建议将以下内容作为 BranchSync v1 相对 attyd r4 的强制修订。

## 3.1 修订总表

| # | 当前 r4 | BranchSync v1 建议 | 优先级 |
|---|---|---|---|
| D01 | 字符串 trim 使用 UTF-16 | 全部字符串长度采用 UTF-8 字节 | P0 |
| D02 | `N ≥ 4096` | `N ≥ 1`，保持 `L=4096` | P0 |
| D03 | 无事件线上硬上限 | `maxEvent`，超限返回有界标记 | P0 |
| D04 | 字段顺序依赖序列化实现 | 固定流式编码顺序 | P0 |
| D05 | 副本校验后安装 | 增加边显后验及版本链档位 | P0 |
| D06 | 检查点固定 500 ms / 2 s | 允许协商检查点周期 | P1 |
| D07 | GET 单路径，按版本判断 | 多路径 GET、`hash` 条件读取 | P0 |
| D08 | 丢失写入 `at` 指向目标 | 明确允许 `W/op` 的版本 | P0 |
| D09 | 部分头部含无界字符串 | 可验证的 bounded view 契约 | P0 |
| D10 | 权限请求原样携带 ACP | 有界权限及设备状态视图 | P0 |
| D11 | 深度休眠后目标释放 | 生命周期声明、有界发现、显式 unknown | P1 |
| D12 | 协议常量没有协商 | 首帧声明版本、Schema 和常量 | P1 |

## 3.2 D01：统一 UTF-8 trim

当前实际代码：

- `src/protocol/tree_stream/windowed_ops.rs:145` 使用 `char::len_utf16`
- `src/protocol/diff.rs:108` 使用 `utf16_len`
- `shared/patch.ts:78` 使用 JavaScript `slice(count)`

因此修改必须覆盖普通字符串、终端尾部和文本窗口，不能只改 `windowed_ops.rs`。

建议 Wire：

```json
{
  "op": "trim",
  "path": "/text/text",
  "count": 7
}
```

规则：

- 字符串：`count` 是 UTF-8 字节数。
- 数组：`count` 是元素数量。
- 超出长度或落在码点中间，整条事件应用失败。
- JSON Pointer 的路径规则仍是 RFC 6901。

示例：

```text
原文：你🙂abc

UTF-8：3 + 4 + 3 = 10 bytes

trim 7 → abc
trim 4 → invalid
```

这是破坏性变更，必须使用新的协议版本或端点，不能在现有 r4 上静默切换。

## 3.3 D02：将窗口下限降到 1

建议：

```text
window=<path>:<N>
1 ≤ N ≤ server.maxWindow
L = 4096
```

当前算法已经基本支持小 N，主要限制位于：

- `src/protocol/tree_stream/params.rs:155`
- `src/server.rs` 的单路径 GET 参数解析
- 相关测试与客户端约束

保留窗口定义：

> 至少包含 N 字节的最短完整尾段序列；不足 N 时返回全文。

因此：

```text
min(N, length) ≤ windowBytes < N + L
```

| N | 窗口最大文本字节数 |
|---:|---:|
| 128 | 4223 |
| 256 | 4351 |
| 512 | 4607 |
| 4096 | 8191 |

**必须明确：降低 N 不等于保证只收到 N 字节。**

因为 `before` 必须落在哈希分段边界上。

不建议 v1 把 `L` 改成每个客户端可协商的参数，否则不同设备对同一文本的哈希不同。

如果设备要求严格的 256 字节内容上限，应订阅业务提供的 `preview` 有界视图，或使用后述流式解析器。

## 3.4 D03：增加真正的 `maxEvent` 线上硬限制

建议：

```http
GET /stream?follow=/views/S/output/latest
           &window=/views/S/output/latest:256
           &maxEvent=8192
```

定义：

```text
maxEvent = 一条完整 SSE 消息的最大 UTF-8 字节数
```

计算范围包括：

- `data:` 前缀；
- JSON 结构和转义后的内容；
- 事件结束换行；
- 全部路径变化、检查点和元数据。

不包括 TCP、TLS、HTTP chunk framing。

v1 固定 SSE 为单行紧凑 JSON：

```text
data:<compact-json>\n\n
```

即：

```text
wireBytes = 5 + utf8Bytes(json) + 2
```

当前 `tree_stream.rs` 的 `QUEUE_BUDGET = 1 << 20` 是服务器积压预算，不是单事件上限。`scripts/reference-client-smoke.ts` 对事件大小的断言也不是协议保证。

### 超限处理

服务器在发送前计算序列化后的实际长度。

如果超过上限，发送一个替代事件：

```json
{
  "rev": 218,
  "overflow": {
    "bytes": 26984,
    "paths": [
      {
        "path": "/views/S/output/latest",
        "at": 218,
        "hash": "H"
      }
    ]
  }
}
```

其中 `H` 为简写，下文示例同。

行为：

1. 不发送被截断的 JSON 或一部分 ops。
2. 不推进客户端的路径版本。
3. 不把部分路径作为完整原子提交安装。
4. 发送 overflow 后结束当前流。
5. 客户端缩减订阅、切换有界视图，或显式提高预算后恢复。
6. 禁止相同参数无限自动重试。

若连路径摘要也超过预算，退化为：

```json
{
  "rev": 218,
  "overflow": {
    "bytes": 26984,
    "all": true
  }
}
```

首帧超限仍须携带 `instance` 等必要协商信息。

建议 v1 最小有效 `maxEvent=512`，更小的请求直接 `400`。`maxEvent` 必须覆盖初始快照、增量、合并恢复和检查点，不能只限制普通增量。

HTTP 条件读取使用对应的 `maxResponse`，计算 JSON body 字节数。

### 为什么不能只用 `N + L`

最坏 JSON 转义下：

```text
N = 256
L = 4096

最大窗口文本 = 4351 bytes
最坏 JSON 内容 = 4351 × 6 = 26106 bytes
```

即使不考虑其他字段，也可能明显超过 8 KiB。

因此 `window` 和 `maxEvent` 是两个独立的约束。

## 3.5 D04：固定流式 Wire 字段顺序

JSON Schema 本身无法约束 JSON object 成员顺序，因此必须新增独立的 **Wire Encoding Profile**。

| 对象 | 强制发送顺序 |
|---|---|
| 首帧 | `protocol, schema, instance, limits, rev, changes` |
| 普通事件 | `rev, changes` |
| 增量 | `path, from, ops` |
| 快照变化 | `path, snapshot` |
| Snapshot | `base, at, hash, node` |
| Window | `before, length, offset, text` |
| Op | `op, path, count/value/text/values` |
| Check | `path, at, hash` |
| 有界业务值 | Schema 声明的头部在前，大文本在最后 |

流式客户端必须先知道：

```text
这是哪个路径？
当前版本是否匹配？
应该采用哪种解析器？
文本的链状态从哪里开始？
```

然后才消费大字符串。

实现注意：

- 不能依赖 `serde_json::Value` 内部排序。
- Rust `window.rs` 的 `TextWindow` 当前声明顺序实际为 `length, offset, before, text`。
- `tree_stream/wire.rs` 的结构体与中间 `Value` 转换可能产生不同顺序。
- GET 与 SSE 必须共用同一个流式 encoder。
- JCS 哈希排序和线上字段顺序是两套规则，不能混为一谈。

## 3.6 D05：三档客户端一致性

这是解决 #240 内存问题最重要的修订。

| 档位 | `strict` | `stream` | `version` |
|---|---|---|---|
| 版本链检查 | 必须 | 必须 | 必须 |
| 快照哈希 | 必须 | 必须 | 可跳过 |
| 检查点哈希 | 必须 | 必须 | 可跳过 |
| 接收期间提前显示 | 否 | 允许 | 允许 |
| 整事件副本 | 逻辑原子安装 | 不要求 | 不要求 |
| 内容损坏检测 | 有 | 有 | 无 |
| 典型客户端 | 浏览器 | ESP32-C3 | 极小型显示端 |

### strict

维持当前 r4 行为：

- 快照在候选副本应用并验证后安装。
- 一条事件的所有路径一起安装。
- 增量在检查点确认。

### stream

新增设备模式：

```text
接收 JSON token
    ↓
校验 path / from
    ↓
边接收、边哈希、边显示
    ↓
完整事件结束
    ↓
推进 appliedVersion
    ↓
快照或检查点验证
    ↓
推进 verifiedVersion
```

允许显示未确认文本，但必须区分：

```text
appliedVersion
verifiedVersion
```

发生以下任一错误：

- JSON 不完整；
- 版本链断裂；
- UTF-8 非法；
- 窗口元数据不一致；
- 哈希不匹配；

应将受影响的进行中状态标记无效，清理暂时显示，重新申请完整快照。

不能把部分接收的事件版本作为下次 `have`。

**stream 放宽的是展示原子性，不放宽承诺的内容验证。**

### version

只检查：

- `instance`
- `from`
- `base`
- `at`
- `rev`
- 操作可应用性及长度约束

不计算内容哈希。

可用于只显示状态灯、简单进度条等客户端，但不能报告“内容已验证”，也不能保证发现版本连续的内容损坏。

### 设备一致性限制

对状态控制、权限确认等需要多个字段共同解释的内容，设备必须等待完整事件结束后再开放操作，不得根据半条 JSON 中已经显示出的选项触发写入。

## 3.7 D06：检查点节奏可协商

当前 `pacing.rs`：

```text
PAUSE = 500 ms
LIMIT = 2 s
```

建议：

```http
GET /stream?...&checkMs=10000&quietMs=750
```

| 参数 | 默认 | 设备建议 |
|---|---:|---:|
| `checkMs` | 2000 | 10000 |
| `quietMs` | 500 | 750 |
| `heartbeatMs` | 15000 | 服务端声明 |

语义：

- 连续变化时，最长每 `checkMs` 发送一次检查点。
- 变化暂停后 `quietMs` 内发送最终检查点。
- 快照始终携带哈希。
- `version` 模式仍可接收廉价版本检查点，发现最后一次变更丢失。

服务器应在首帧回显实际采用的参数。

## 3.8 D07：多路径和条件 GET

当前：

```http
GET /api/v2/nodes/{path}?instance&have&window&cwd
```

存在两个问题：

1. 只能读取一条路径。
2. `feed.rs` 中 `VIEW_LINGER = 30s`，视图重新物化后版本可能更新，但内容完全相同。

建议新增统一批量读取：

```http
GET /read?follow=/views/S/output/latest
         &follow=/sessions/S/op
         &window=/views/S/output/latest:256
         &hash=/views/S/output/latest:H
         &have=/sessions/S/op:72
         &instance=I
```

保留单路径简写：

```http
GET /nodes/books/B/progress?hash=H
```

返回：

```json
{
  "instance": "I",
  "rev": 120,
  "results": [
    {
      "path": "/views/S/output/latest",
      "at": 119,
      "hash": "H",
      "unchanged": true
    },
    {
      "path": "/sessions/S/op",
      "snapshot": {
        "base": 72,
        "at": 118,
        "hash": "H2",
        "node": {
          "v": {
            "id": "X",
            "status": "completed"
          }
        }
      }
    }
  ]
}
```

规则：

1. 所有路径在同一个提交切面读取。
2. 同实例、相同 Schema、相同表示方式，且哈希匹配，返回 `unchanged + at + hash`。
3. 哈希相同但 `at` 更新，客户端可推进对应路径版本。
4. 哈希不符、有可信 `have` 且版本较旧，允许差量快照。
5. 同版本哈希不符必须完整快照。
6. 新实例默认完整恢复，不凭旧实例版本推断内容。
7. 客户端已丢失实际内容或必要哈希 context 时，不得仅凭保留的哈希声明自己仍持有可继续应用的副本。

最后一点对深度休眠尤其重要：RTC 中保存摘要可以用于发现变化，但不等于保存了可继续接收增量的文本链状态。

可以在后续版本增加：

```text
waitMs=25000
```

实现长轮询。MVP 先支持普通批量条件 GET。

## 3.9 D08：明确丢失写入的 `at`

现有规范 §6.6 表述为目标 `W` 的路径版本。

但 `scripts/reference-client-smoke.ts:164` 实际使用：

```ts
const at = stream.opVersion!;
```

Rust 的实际判定：

```rust
target.held_since.is_some_and(|since| since > request.at)
```

也就是说，`at` 真正需要证明的是：**发起请求时所观察到的目标属于哪一次生命周期。**

建议明确修订为：

> `at` 是客户端观察到 `expect` 时，目标 `W` 或其 `W/op` 节点的路径版本。

```text
允许：
  at = srev(W)
  at = srev(W/op)

不允许：
  at = 无关输出节点版本
  at = 当前查询时的新版本
  at = 客户端本地时间
```

设备发起写入前，持久化：

```json
{
  "target": "sessions/S",
  "instance": "I",
  "at": 164,
  "id": "X",
  "expect": "E"
}
```

如果允许丢失应答后重发，还必须保留原始 `kind/args` 或其可无歧义重建的来源。

## 3.10 D09–D11：有界视图与深度休眠

当前 r4 的 `OpHead` 等结构虽然排除了大请求体，但 `messageId`、部分 ID 和领域字符串仍可能是 Agent 提供的任意长度值。

建议追加标准的有界视图契约：

```json
{
  "profile": "device-v1",
  "maxWireBytes": 1536,
  "maxDepth": 5,
  "maxArrayItems": 4,
  "maxStringBytes": 96,
  "numbers": "safe-integers",
  "textPositions": []
}
```

这里的 `maxWireBytes` 必须按最终 JSON 编码计算，不能只根据字段数量估算。

### attyd 领域适配建议

新增：

```text
/views/device/agent
/views/device/sessions/recent
/views/<id>/device/status
/views/<id>/device/interaction
/views/<id>/device/output
```

状态视图：

```json
{
  "phase": "ready",
  "operation": "running",
  "stopReason": null,
  "tool": {
    "title": "正在读取项目文件"
  },
  "pending": 1
}
```

权限视图：

```json
{
  "interactionId": "P",
  "kind": "permission",
  "title": "允许读取工作区文件？",
  "options": [
    {
      "optionId": "A",
      "name": "允许一次",
      "kind": "allow_once"
    },
    {
      "optionId": "B",
      "name": "拒绝",
      "kind": "reject_once"
    }
  ],
  "complete": true,
  "actionable": true
}
```

建议：

- 标题、工具名称按 UTF-8 码点边界截断。
- 不截断有语义的 ID；超长 ID 映射为后端分配的有限长度引用。
- 无法完整呈现必要选项或上下文时，返回 `actionable:false`。
- 不透传完整 ACP permission request。
- 工具执行期间保留工具标题，避免 `entry:null` 导致整个屏幕空白。

### 有界会话发现

```json
{
  "items": [
    {
      "ref": "S",
      "title": "项目讨论",
      "lastActiveRev": 182,
      "resumeRef": "R"
    }
  ],
  "more": false
}
```

设备使用有界的 `resumeRef`，由 attyd 解析真实 `sessionId/cwd`，解决 `src/bridge/streams.rs` 冷加载时需要 `cwd` 的问题。

### 生命周期

建议领域层公布：

```json
{
  "viewLingerMs": 30000,
  "targetRetentionMs": 300000,
  "outcomeDepth": 64
}
```

应明确：

**条件哈希读取解决重复传输，不解决目标被释放后历史丢失。**

深度休眠后若需要可靠查询过去写入结果，必须由业务层提供更长生命周期的 outcome 存储。通用内核仍允许返回 `unknown/released`，不承诺无限期找回结果。

---

# 4. 核心 Wire Schema

以下为建议的 v1 最小规范。示例中 `I`、`H`、`X`、`E` 等为简写，实际使用规定长度的 base64url。

## 4.1 端点

```text
GET  /bs/v1/stream
GET  /bs/v1/read
GET  /bs/v1/nodes/{path}
GET  /bs/v1/nodes/{path}/segments/{index}

POST /bs/v1/targets/{target}/ops
GET  /bs/v1/targets/{target}/ops/{id}
POST /bs/v1/targets/{target}/actions/{action}
```

建议协议前缀由部署配置指定，客户端库不得硬编码 `/api/v2`。

## 4.2 订阅

```http
GET /bs/v1/stream
    ?follow=/books/B/op
    &follow=/views/B/reading/latest
    &instance=I
    &have=/books/B/op:15
    &window=/views/B/reading/latest:256
    &maxEvent=8192
    &profile=stream
    &checkMs=10000
```

约束：

- `follow` 可重复，不允许路径重叠。
- `have`、`window` 必须对应已选择路径。
- `have` 需要 `instance`。
- 用最后一个 `:` 拆分路径和值，沿用 r4。
- 改变窗口大小或表示方式，必须清除该路径旧 `have`。
- 重新建立订阅后，旧连接失去安装事件的资格。

## 4.3 消息类型

精简 TypeScript 表达如下，实际规范以 JSON Schema 为准：

```ts
type Rev = number;
type Hash = string;
type Path = string;

type Event =
  | {
      protocol: "branchsync/1";
      schema: string;
      instance: string;
      limits: Limits;
      rev: Rev;
      changes: Change[];
    }
  | {
      rev: Rev;
      changes: Change[];
    }
  | {
      rev: Rev;
      check: Check[];
    }
  | {
      instance?: string;
      rev: Rev;
      overflow: Overflow;
    };

type Change =
  | { path: Path; snapshot: Snapshot }
  | { path: Path; from: Rev; ops: Op[] }
  | { path: Path; end: End };

interface Snapshot {
  base: Rev | null;
  at: Rev;
  hash: Hash;
  node: SNode;
}

type SNode =
  | { v: unknown }
  | { o: object; k: string[]; c: Children }
  | { m: string[]; c: Children }
  | { l: number; c: Children }
  | { same: true };

type Children = Record<string, SNode>;

interface Check {
  path: Path;
  at: Rev;
  hash: Hash;
}

interface End {
  reason: "absent" | "deleted" | "replaced" | "unavailable";
  final: boolean;
  code?: string;
}
```

`final` 是建议新增字段。当前 r4 的固定视图和普通会话路径对 `absent` 有不同的结束行为，独立客户端不应通过识别 `/views/.../history/...` 来判断是否继续跟随。

### 首帧

```json
{
  "protocol": "branchsync/1",
  "schema": "reader.v1",
  "instance": "I",
  "limits": {
    "segmentBytes": 4096,
    "maxEvent": 8192,
    "checkMs": 10000,
    "outcomeDepth": 64
  },
  "rev": 100,
  "changes": [
    {
      "path": "/books/B/op",
      "snapshot": {
        "base": null,
        "at": 92,
        "hash": "H",
        "node": {
          "v": {
            "id": "E",
            "kind": "read",
            "status": "completed"
          }
        }
      }
    }
  ]
}
```

## 4.4 差量快照

客户端已有版本 `80`，当前路径版本 `95`：

```json
{
  "path": "/books/B",
  "snapshot": {
    "base": 80,
    "at": 95,
    "hash": "H",
    "node": {
      "o": {
        "title": "协议设计"
      },
      "k": ["op", "chapters", "progress"],
      "c": {
        "progress": {
          "v": {
            "chapter": 7
          }
        }
      }
    }
  }
}
```

客户端：

- 保留 `op` 和 `chapters`。
- 替换 `progress`。
- 删除不在 `k` 中的旧子节点。
- 更新自有字段。
- 验证最终节点哈希。

没有变化：

```json
{
  "base": 95,
  "at": 95,
  "hash": "H",
  "node": {
    "same": true
  }
}
```

保留 r4 已经处理过的重要边界：

> 同版本快照必须验证本地已有内容，而不是重新安装快照载荷。

这能检测客户端在断线前接收错误内容、但未等到检查点的情况，对应当前验收规范中的 #224。

## 4.5 增量 Ops

保留当前五种形式：

```ts
type Op =
  | { op: "set"; path: string; value: unknown }
  | { op: "remove"; path: string }
  | { op: "append"; path: string; values: unknown[] }
  | { op: "append"; path: string; text: string }
  | { op: "trim"; path: string; count: number };
```

JSON Pointer 相对于订阅路径。

```json
{
  "rev": 101,
  "changes": [
    {
      "path": "/views/B/reading/latest",
      "from": 98,
      "ops": [
        {
          "op": "append",
          "path": "/text/text",
          "text": "世界"
        },
        {
          "op": "set",
          "path": "/text/length",
          "value": 12
        }
      ]
    }
  ]
}
```

对于窗口：

```text
追加量 < N + L
    append text
    set length
    [trim text]
    [set offset]
    [set before]

追加量 ≥ N + L 或文本被替换
    set 整个 TextWindow
```

小客户端在纯追加时继续现有 SHA context；收到整窗 `set` 时，从新的 `before` 重新初始化。

这不是 RFC 6902 JSON Patch 的直接实现。保留自有 `append/trim`，因为它们是流式文本的关键优化。

## 4.6 接收状态机

| 输入 | 行为 |
|---|---|
| `instance` 改变 | 丢弃旧实例副本和旧请求安装权 |
| snapshot `at < held` | 忽略 |
| snapshot `at == held` | 验证已有内容，不重装 |
| snapshot `base:null` | 完整替换 |
| snapshot `base == held` | 差量安装 |
| ops `rev <= held` | 重复事件，忽略 |
| ops `from == held` | 应用，推进到事件 `rev` |
| ops `from != held` | 断链，携带可信 `have` 恢复 |
| check `at > held` | 存在遗漏，重新订阅 |
| check `at == held` 且哈希不符 | 丢弃对应副本，不带 `have` 恢复 |
| end | 清除路径，根据 `final` 决定继续跟随 |
| overflow | 不推进版本，调整订阅预算 |

慢客户端保留 r4 的 coalescing：

> 从实际已发送的路径版本构造当前差量快照，替换积压事件；保留尚未送达的终止消息。

不要求服务端永久保存每一条中间事件。

## 4.7 条件读取

请求：

```http
GET /bs/v1/nodes/books/B/progress?hash=H
```

未变化：

```json
{
  "instance": "I",
  "rev": 150,
  "at": 141,
  "hash": "H",
  "unchanged": true
}
```

已变化：

```json
{
  "instance": "I",
  "rev": 150,
  "change": {
    "path": "/books/B/progress",
    "snapshot": {
      "base": null,
      "at": 149,
      "hash": "H2",
      "node": {
        "v": {
          "chapter": 8
        }
      }
    }
  }
}
```

保留文本分段读取：

```http
GET /bs/v1/nodes/views/B/reading/latest/text/segments/3?instance=I&at=149
```

```json
{
  "before": "C",
  "segment": "..."
}
```

段在 `at` 后变化，返回 `409 stale`。

## 4.8 幂等写与乐观锁

### 核心模型

```ts
interface OpHead {
  id: string;
  kind: string;
  status: "running" | "completed" | "failed" | "cancelled";
  after: string | null;
}

interface OpRecord {
  id: string;
  after: string | null;
  kind: string;
  rev: number;
  status: OpHead["status"];
  error?: { code: string };
}

interface Write {
  id: string;
  expect: string;
  kind: string;
  args: unknown;
}
```

提交：

```http
POST /bs/v1/targets/books/B/ops
```

```json
{
  "id": "X",
  "expect": "E",
  "kind": "advance",
  "args": {
    "chapter": 8
  }
}
```

`id`、`expect` 是 128 位随机 ID，base64url 无填充。

准入顺序：

```text
1. 检查请求格式与 ID
2. id == current.id        → 202，重复请求，不执行
3. expect != current.id    → 409 stale
4. current.running         → 409 not_allowed
5. 其他占用目标冲突          → 409 not_allowed
6. 业务参数和能力检查
7. 原子安装新操作及占用记录
8. 返回 202，执行实际操作
```

```json
{
  "op": "X"
}
```

`202` 只代表准入，不表示执行成功。

同一个 `id` 只能用于同一个逻辑请求，`kind/args/expect` 必须保持不变。可以记录当前请求的参数摘要以检测错误复用。

### 非常重要的约束

`expect` 是**操作头 CAS**，不是状态树版本 CAS。

```text
expect = op.id
```

即使业务树因后台任务发生变化，只要操作头未变，写入仍可能被接受。

Book2Wiki 修改章节等确实需要内容级乐观锁的场景，建议由领域层附加前置条件：

```json
{
  "id": "X",
  "expect": "E",
  "kind": "editChapter",
  "args": {
    "chapter": 7,
    "expectedHash": "H",
    "text": "新内容"
  }
}
```

领域前置条件与操作头检查必须在同一原子准入过程中执行。

### 多目标占用

保留 r4 的占用模型：

```text
operation X occupies [A, B]

A.ops → {id:X, after:A0}
B.ops → {id:X, after:B0}
```

每个目标记录自己被替换的 `after`。

操作结束后不恢复旧 `op.id`，避免 ABA 问题。目标重新安装或服务重启时必须生成新的初始操作 ID。

通用库负责原子检查和更新，业务适配器负责决定某个操作占用哪些目标。

### Action

取消、权限回答等对运行中对象的控制输入采用独立 action：

```http
POST /bs/v1/targets/books/B/actions/cancel
```

```json
{
  "expect": "X"
}
```

不替换当前操作头，不排队等待操作完成。

Action 是否可重复由其领域契约声明，不能直接继承普通 operation 的保证。

## 4.9 丢失应答的四态裁决

保留：

```text
K = 64
```

查询：

```http
GET /bs/v1/targets/books/B/ops/X?expect=E&instance=I&at=92
```

按以下顺序判断：

| 顺序 | 条件 | 裁决 |
|---:|---|---|
| 1 | 实例不匹配 | `unknown/restarted` |
| 2 | 目标已释放或 `heldSince > at` | `unknown/released` |
| 3 | `ops` 包含 `X` | `admitted` |
| 4 | 当前 `op.id == E` | `open` |
| 5 | `ops` 存在 `after == E` 的其他操作 | `superseded` |
| 6 | 其他 | `unknown/expired` |

注意：这里以 `docs/protocol.md §6.6` 和 `src/protocol/outcome.rs:63-87` 为准。`docs/protocol-r4-design.md §9.3` 的旧表格把 `superseded` 放在 `open` 前，应避免继承这一差异。

响应示例：

```json
{
  "outcome": "admitted",
  "record": {
    "id": "X",
    "after": "E",
    "kind": "advance",
    "rev": 93,
    "status": "completed"
  }
}
```

```json
{"outcome":"open"}
```

```json
{"outcome":"superseded"}
```

```json
{"outcome":"unknown","reason":"released"}
```

客户端行为必须写入规范：

| 裁决 | 客户端行为 |
|---|---|
| `admitted` | 不重复执行，观察结果 |
| `open` | 只允许原样重复 `(X,E,kind,args)` |
| `superseded` | 确定未执行，可创建新 ID 和新 expect |
| `unknown` | 不自动重发，交由用户处理 |

**固定请求至多一次，与结果可永久查询是两个不同保证。**

前者依赖操作头不回退以及 ID 不复用；后者受 `K`、目标生命周期及实例生命周期限制。

---

# 5. 当前 attyd 代码精确拆分表

## 5.1 Rust：可以直接迁入或低成本迁入

以下路径相对于 `src/protocol/`。

| 当前文件 | 独立库目标 | 迁移方式 |
|---|---|---|
| `window.rs` | `core/window.rs` | 基本直接迁入，保留 `TextWindow`、缓存窗口计算及 `appends` |
| `tree_stream/snapshot.rs` | `core/snapshot.rs` | 基本直接迁入，已有纯树差量算法 |
| `pacing.rs` | `server/pacing.rs` | 直接迁入，常量改为配置；当前依赖 Tokio Instant |
| `tree_stream/segments.rs` | `core/segments.rs` | 保留分段与 stale 判断，替换具体 `TextRule` |
| `tree_stream/windowed_ops.rs` | `core/windowed_ops.rs` | 修改 UTF-8 trim，解除具体文本位置规则依赖 |
| `diff.rs` | `core/patch.rs` | 保留 diff、JSON Pointer 和 patch，修改字符串 trim 单位 |
| `tree_stream/client.rs` | `conformance/rust_replica.rs` | 作为测试参考模型迁入，不作为生产客户端 |
| `tree_stream.rs` | `server/config.rs` | 提取 heartbeat 和队列预算配置 |

这些文件构成第一阶段迁移的主体。

## 5.2 Rust：必须拆开后迁入

| 当前文件 | 可进入独立库的部分 | 必须剥离的耦合 |
|---|---|---|
| `tree.rs` | `Spec`、`Node`、`Tree`、`Committed`、版本传播、缓存、Pointer | `TextRule`、`VIEWS = "views"`、`text_mode()` 中的 `/terminals/.../output` |
| `hash.rs` | `L`、`TextChain`、SHA 链、各类 Merkle 计算 | `TextRule::{Entry,Terminal,OutputView}` 和 `text_pointers()` 的业务识别 |
| `canon.rs` | `canonical_json()` 及 JCS 序列化 | `Attachments`、`AttachmentRef`、ContentBlock normalization |
| `digest.rs` | `Hash`、`wire()` | r3 的 entry/session/scope digest 不进入 v1 |
| `mod.rs` | `Op`、`AppendTail` | `SessionControls`、`SessionInfo` 等 ACP 领域类型 |
| `tree_stream/wire.rs` | `Event`、`Change`、`Snapshot`、`SNode`、`Check` | `tree_doc::ErrorSummary`、领域 EndReason，新增协议级 End |
| `tree_stream/params.rs` | `Follow`、订阅参数、重叠检查 | `is_node()` 硬编码路径、`session_of()`、`cwd`、领域错误 |
| `tree_stream/subscriber.rs` | 队列、版本游标、检查点、合并恢复 | `View::of()`、`views::gone()`、`session_of()`、`remember_cwd()`、`end_session()` |
| `outcome.rs` | `Logged`、`TargetState`、`Request`、`Outcome`、`outcome()` | `state_of()` 对 tree 字段的读取、`resolve()` 对 `sessions/` 的识别 |
| `admission.rs` | ID 校验、repeat、expect CAS、running 检查 | ACP 类型、kind 枚举、附件、capability、session 特有校验 |
| `op.rs` | `operation_id()`、通用操作槽状态机 | `OperationKind`、`ProtocolError`、prompt normalization |
| `tree_doc.rs` | `OpRecord`、有限 OpLog、目标安装版本 | 具体全局/会话投影、ACP 错误映射 |
| `feed.rs` | subscriber 管理、发布和唤醒机制 | Registry、AgentInfo、views pins、session hold/load、附件读取 |

### 特别值得关注的三个耦合

**① `tree.rs` 并不完全通用。**

`tree.rs:783`：

```rust
if path.contains("/terminals/")
    && path.ends_with("/output")
```

应替换为 Schema 提供的文本更新策略：

```rust
enum TextMode {
    Grow,
    Tail,
}
```

**② `hash.rs` 的算法是通用的，文本位置发现不是。**

当前：

```rust
enum TextRule {
    None,
    Entry,
    Terminal,
    OutputView,
}
```

建议改为：

```rust
trait Shape {
    fn node(&self, path: &Path) -> Option<NodeKind>;

    fn text_positions(
        &self,
        path: &Path,
        value: &Value,
    ) -> Vec<TextPosition>;
}
```

由领域 Schema resolver 返回位置和更新策略。

**③ `outcome.rs` 的前半部分已经很接近独立库。**

`outcome.rs:63-87` 的纯函数可以直接复用。

从 `state_of()` 开始才真正依赖目标的树结构；应改为由通用 `TargetStore` 提供 `TargetState`。

## 5.3 Rust：明确留在 attyd 适配层

| 文件 | 原因 |
|---|---|
| `controls.rs` | ACP modes、配置、命令和 usage |
| `documents.rs` | attyd scope、领域错误、操作及交互类型 |
| `project.rs` | Bridge 状态投影 |
| `publication.rs` | Agent generation、waiting sessions 生命周期 |
| `registry.rs` | Session、Timeline、Terminal、Interaction 注册关系 |
| `timeline.rs` | ACP 历史、消息分块、工具调用及 turn 语义 |
| `timeline_doc.rs` | Timeline 的领域表示 |
| `tree_doc.rs` 的业务投影 | `/global`、`/catalog`、`/sessions` 具体内容 |
| `views.rs` | OutputView、固定 turn 选择、historyRev 绑定 |
| `wire.rs` | ACP prompt 等具体应用 DTO |
| `typescript.rs` | 现有 ACP 领域 TypeScript 类型生成 |
| `tree_stream/documents.rs` | 旧 scope 测试所需的文档重组 |

尤其不能把 `timeline.rs`、`registry.rs` 或完整 `feed.rs` 一起打包进独立库，否则独立库仍是一个缩小版 ACP Bridge。

## 5.4 TypeScript 拆分

以下相对于 `shared/`，覆盖当前全部 19 个文件。

| 当前文件 | 去向 | 处理 |
|---|---|---|
| `digest.ts` | Core | 直接迁入，SHA-256、JCS、wire hash |
| `request-order.ts` | Core | 直接迁入，跨实例请求安装顺序 |
| `exhaustive.ts` | Core 工具 | 可直接迁入 |
| `patch.ts` | Core | 替换 Op 类型来源，字符串改 UTF-8 trim |
| `tree-hash.ts` | Core + Adapter | 保留文本链、Merkle、缓存；移出具体 `TextRule` 与 Entry 遍历 |
| `tree-replica.ts` | Core + Client | 注入 Shape；移出 `cwd`、`sessionOf()`、硬编码 `/api/v2` |
| `tree-feed.ts` | Client | 保留 EventSource、退避、旧连接隔离；配置 endpoint |
| `outcome.ts` | Core | 保留四态函数；泛化 `OperationKind`、`ErrorCode` |
| `write-resolution.ts` | Core + Adapter | 保留 ID、重试裁决；移出依赖 `origin` 的会话查找 |
| `write-client.ts` | Client + Adapter | 保留发起、查询、重试；移出 Target 映射及 terminal action |
| `protocol-client.ts` | Client + Adapter | 提取 HTTP、错误解码；业务排队和资源调用留在应用 |
| `tree-shape.ts` | Adapter | 改为由领域 Shape Schema 生成 |
| `scope-feed.ts` | Adapter | r4 树重组为现有 UI scope 文档 |
| `protocol.ts` | Adapter | 当前为 Rust 生成的 ACP 相关类型，独立生成通用 wire 类型 |
| `bridge.ts` | Adapter | ACP Terminal 等桥接类型 |
| `content-validation.ts` | Adapter | ACP ContentBlock、媒体类型校验 |
| `documents.ts` | Adapter | r3 风格领域文档兼容结构 |
| `entries.ts` | Adapter | ACP Entry、Prompt、Turn 类型 |
| `protocol-coverage.ts` | Adapter | ACP SDK 能力覆盖清单 |

迁移后，`@branchsync/client` 不应依赖：

```text
@agentclientprotocol/sdk
React
attyd 的 Session 类型
任何 /sessions、/catalog 等固定路径
```

## 5.5 HTTP 层也必须纳入拆分

只迁移 `src/protocol/` 并不完整。

| 当前位置 | 迁移内容 |
|---|---|
| `src/server.rs:625` 附近 | 通用 nodes、stream 路由注册 |
| `src/server.rs:1117` 起 | segment read |
| `src/server.rs:1171` 起 | 单路径 GET、`have/window` 解析 |
| `src/server.rs:1236` 起 | SSE 建立、消息编码、keepalive |
| `src/bridge/streams.rs` | 保留 attyd 会话观察、cwd、加载和恢复逻辑 |

特别是 `maxEvent` 必须放在最终 wire encoder 一侧执行，不能只在 `Tree` 或 `Window` 层估算。

## 5.6 建议内核依赖边界

```text
branchsync-core
    ↑
branchsync-server
    ↑
attyd adapter / book2wiki adapter / demo
```

最小扩展接口：

```rust
trait DomainShape {
    fn shape_at(&self, path: &Path) -> Option<Shape>;
    fn text_positions(&self, path: &Path, value: &Value)
        -> Vec<TextPosition>;
}

trait DomainProjection {
    fn project(&self) -> Spec;
    fn derive_views(&self, tree: &Tree) -> Spec;
}

trait OperationPolicy {
    fn plan(&self, request: &Write) -> Result<Occupation, Error>;
    fn validate(&self, request: &Write) -> Result<(), Error>;
}

trait Lifecycle {
    fn observe(&self, path: &Path);
    fn unobserve(&self, path: &Path);
}
```

注意准入检查、业务校验和操作头更新必须共享同一个提交临界区。不能把 CAS 做成预检查，再交给异步业务代码另行安装，否则会重新引入竞争窗口。

---

# 6. 独立 Demo Library MVP

## 6.1 MVP 目标

用一个完全不依赖 ACP 的演示后端，证明以下四件事：

1. 不依赖历史事件日志就能恢复任意局部子树。
2. 浏览器完整副本和 ESP32 文本窗口能验证相同逻辑内容。
3. 两个并发写入客户端不会重复执行同一个固定请求。
4. 设备协议层内存不随历史长度或单次业务输出长度增长。

## 6.2 推荐目录

```text
branchsync/
├── README.md
├── Cargo.toml
├── package.json
│
├── spec/
│   ├── protocol.md
│   ├── hashing.md
│   ├── operations.md
│   ├── streaming-profile.md
│   ├── device-profile.md
│   └── schemas/
│       ├── event.schema.json
│       ├── snapshot.schema.json
│       ├── patch.schema.json
│       ├── window.schema.json
│       ├── read.schema.json
│       ├── write.schema.json
│       ├── outcome.schema.json
│       ├── shape.schema.json
│       └── limits.schema.json
│
├── crates/
│   ├── branchsync-core/
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── tree.rs
│   │       ├── shape.rs
│   │       ├── pointer.rs
│   │       ├── canon.rs
│   │       ├── hash.rs
│   │       ├── window.rs
│   │       ├── patch.rs
│   │       ├── snapshot.rs
│   │       ├── segments.rs
│   │       ├── admission.rs
│   │       ├── target.rs
│   │       ├── outcome.rs
│   │       └── wire.rs
│   │
│   ├── branchsync-server/
│   │   └── src/
│   │       ├── router.rs
│   │       ├── params.rs
│   │       ├── feed.rs
│   │       ├── subscriber.rs
│   │       ├── pacing.rs
│   │       ├── encoder.rs
│   │       ├── limits.rs
│   │       └── read.rs
│   │
│   └── branchsync-demo/
│       └── src/
│           ├── main.rs
│           ├── model.rs
│           ├── projection.rs
│           ├── operations.rs
│           └── views.rs
│
├── packages/
│   └── client/
│       └── src/
│           ├── wire.ts
│           ├── shape.ts
│           ├── digest.ts
│           ├── tree-hash.ts
│           ├── patch.ts
│           ├── replica.ts
│           ├── stream.ts
│           ├── read.ts
│           ├── write.ts
│           ├── outcome.ts
│           └── request-order.ts
│
├── c/
│   ├── CMakeLists.txt
│   ├── include/
│   │   └── branchsync.h
│   ├── src/
│   │   ├── sse.c
│   │   ├── json_stream.c
│   │   ├── utf8.c
│   │   ├── base64url.c
│   │   ├── text_chain.c
│   │   ├── replica.c
│   │   ├── outcome.c
│   │   └── sha256_port.c
│   ├── host/
│   │   └── verify.c
│   └── esp-idf/
│       └── main/
│           └── main.c
│
├── examples/
│   ├── reader/
│   │   ├── shape.json
│   │   └── domain.schema.json
│   ├── browser/
│   └── voice-terminal/
│
└── conformance/
    ├── vectors/
    │   ├── hash.json
    │   ├── shape.json
    │   ├── outcome.json
    │   ├── window.json
    │   ├── utf8-trim.json
    │   └── streaming.json
    ├── traces/
    ├── fault-injection/
    └── memory/
```

## 6.3 演示业务：Reader / 流式陪读

建议不用另一个聊天 Agent 作为 Demo，而使用一个确定性的陪读服务，便于验证协议独立性。

```text
· /books/B
    · op
    · ops
    · chapters
    · progress
    · requests

· /views/B/latest
· /views/B/status
· /views/B/interaction
```

支持操作：

```text
read
advance
summarize
edit
```

支持控制输入：

```text
cancel
answer
```

`summarize` 使用确定性文本生成器模拟流式输出，不接入真实 LLM。

同一后端提供三种客户端：

| 客户端 | 订阅 | 行为 |
|---|---|---|
| Browser | `/books/B` | 全量状态、章节列表、操作记录 |
| TypeScript 小客户端 | `/views/B/latest`、`/books/B/op` | 窗口跟随、条件读取 |
| ESP32 | `latest`、`status`、`op` | 流式显示、语音命令模拟、休眠恢复 |

## 6.4 C99 最小流式客户端

C99 MVP 不需要实现任意 JSON 树、任意 object 的 JCS 编码或通用 patch 引擎。

第一版只承诺支持固定 Shape 的设备 Profile：

- `value` 节点。
- 单个主要文本位置。
- 只含安全整数的有界头部。
- 固定字段名、可生成的哈希顺序。
- 文本窗口快照。
- append、trim、set。
- `OpHead`。
- checkpoint、end、overflow。
- 四态 outcome。

### 建议 API

```c
typedef struct bs_client bs_client_t;

typedef struct {
    uint32_t max_event;
    uint16_t display_bytes;
    uint8_t max_paths;
    uint8_t max_depth;
} bs_config_t;

int bs_init(
    bs_client_t *client,
    const bs_config_t *config
);

int bs_feed(
    bs_client_t *client,
    const uint8_t *data,
    size_t length
);

int bs_finish(
    bs_client_t *client
);
```

通过回调输出：

```c
on_text_chunk(...)
on_status(...)
on_verified(...)
on_gap(...)
on_overflow(...)
on_outcome(...)
```

解析过程：

```text
TCP/HTTP 输入块
    ↓
SSE framing
    ↓
增量 JSON tokenizer
    ↓
JSON escape / Unicode 解码
    ↓
字段状态机
    ├── SHA-256 context
    ├── 版本链状态
    ├── 有界头部
    └── 显示环形缓冲
```

禁止：

```text
先缓存完整 SSE event
    ↓
解析完整 JSON DOM
    ↓
复制完整 window
```

ESP-IDF 端使用可复制 SHA-256 context 的加密实现；host 端使用同一抽象接口，验证逻辑共享。

## 6.5 ESP32 内存预算

以下为**设计目标**，不是测量结果。

设备配置：

```text
profile       = stream
window        = 256
maxEvent      = 8192
maxPaths      = 3
displayBytes  = 512
maxDepth      = 8
```

建议静态预算：

| 组件 | 目标上限 |
|---|---:|
| HTTP 输入缓冲 | 512 B |
| SSE framing | 128 B |
| JSON tokenizer / UTF-8 decoder | 512 B |
| SHA-256 contexts 和链状态 | 512 B |
| 显示环形缓冲 | 512 B |
| 路径、版本、hash | 512 B |
| 有界设备状态与操作头 | 1024 B |
| 临时工作区 | 1024 B |
| **协议工作集目标** | **约 4.6 KiB** |

建议验收门槛：

```text
协议固定缓冲 + heap ≤ 6 KiB
协议增量 stack       ≤ 2 KiB
协议总工作集          ≤ 8 KiB
运行时动态分配        = 0（初始化后）
```

这不包括 Wi-Fi、TLS、TCP/IP、显示驱动、音频缓冲和 RTOS 自身占用，它们应在 ESP32 整机验收时单独统计。

需要验证的重要性质：

```text
输入事件长度增加
    ≠
协议工作集同比增加
```

即使允许接收 32 KiB 的事件，流式解析器也不应申请 32 KiB 缓冲。

## 6.6 跨语言一致性测试

直接复用已有三组基线：

```text
tests/fixtures/protocol-r4-hash-vectors.json
tests/fixtures/protocol-r4-outcome-vectors.json
tests/fixtures/protocol-r4-shape.json
```

其中 Shape 向量需拆分成通用规则向量和 attyd 领域兼容向量。

新增测试：

| 场景 | 验收标准 |
|---|---|
| UTF-8 边界 | 中文、emoji、组合字符在 4096 边界正确分段 |
| 小窗口 | `N=1,128,256,4095,4096` 均满足窗口不变量 |
| UTF-8 trim | Rust、TS、C 输出一致，拒绝半个码点 |
| 1 MiB 追加 | 设备工作集保持上限，接收整窗 set 或 overflow |
| JSON 转义膨胀 | 最终 SSE 字节数不超过 maxEvent |
| 多路径首帧 | 超限不安装部分提交 |
| 任意网络分片 | 每次 1 字节、随机块、跨转义序列均能解析 |
| 完整与窗口 | 同一逻辑节点的完整 hash 和窗口 hash 一致 |
| 丢包与乱序 | `from` 断链触发恢复 |
| 同版本损坏 | `same` 快照仍能检测副本损坏 |
| 慢消费者 | 合并恢复后收敛，终止消息不丢失 |
| 条件 GET | 视图重新物化、内容不变时不返回正文 |
| 并发写 | 相同 expect 竞争只准入一个 |
| 重复提交 | 同一固定请求仅执行一次 |
| 丢失应答 | 四态与 Rust、TS、C 对照向量一致 |
| 目标释放 | 正确得到 `unknown/released` |
| 实例重启 | 旧请求不能再次准入，旧实例事件不能覆盖新副本 |

测试应延续 `docs/protocol.md §12.4` 的原则：预期结果来自独立 fixture 或业务状态，不使用待测试的生产 reducer 自己生成预期值。

## 6.7 端到端演示验收

建议把原设计 S1–S5 扩展为七个演示场景。

| 场景 | 演示内容 |
|---|---|
| S1 | ESP32 只跟随最新文本、操作头和状态，不下载历史章节 |
| S2 | 浏览器完整状态与设备窗口在相同版本验证一致 |
| S3 | 注入重复事件、断链、损坏内容，自动恢复 |
| S4 | 浏览器与设备同时提交，只有一个操作准入 |
| S5 | 运行期间取消、回答交互请求，不等待操作结束 |
| S6 | 设备深度休眠后批量条件 GET，区分视图重建、目标释放和实例重启 |
| S7 | 1 MiB 输出、超长 ID、转义膨胀、超限事件，设备内存不突破预算 |

建议 C host 验证程序和真实 ESP32 使用同一套 trace，分别报告：

```text
bytesReceived
maxWireEventBytes
maxDecodedTextBytes
peakStaticBytes
peakHeapBytes
peakStackBytes
appliedVersion
verifiedVersion
finalHash
resubscribeCount
```

---

# 落地顺序与评审建议

建议分四个阶段，避免同时重写 attyd 和协议内核。

| 阶段 | 交付物 | 通过条件 |
|---|---|---|
| M1：提取内核 | Rust Tree、Hash、Snapshot、Outcome，TS Replica | 现有 r4 哈希及裁决向量通过 |
| M2：独立 Schema | Shape、Wire Schema、Rust Server、Reader Demo | 独立仓库运行，不依赖 ACP |
| M3：设备 Profile | UTF-8 trim、maxEvent、字段顺序、批量 GET、C99 客户端 | Host 跨语言一致性与内存预算通过 |
| M4：回接 attyd | ACP Adapter、有界视图、ESP32 实机 Demo | 原有行为验收及 S1–S7 通过 |

兼容策略：

```text
attyd /api/v2       保留 r4 语义
BranchSync /bs/v1   使用新 Wire 契约
```

两者可以共享内部 Tree、Merkle、Snapshot 和 Outcome 算法，但 UTF-16/UTF-8 trim、字段顺序、设备 Profile 等差异由版本化编码层处理。

## 最终建议拍板的八项决策

1. **独立协议命名 BranchSync v1**，完全独立于 ACP 版本。
2. **保留 r4 的树版本、Merkle、链式文本和四态裁决算法**，不重新发明同步机制。
3. **Shape Schema 成为领域边界**，独立内核不认识 Session、Entry、Terminal。
4. **统一 UTF-8 字节，允许 `N ≥ 1`，固定 `L = 4096`。**
5. **`maxEvent` 是最终线上字节硬限制**，超限绝不发送半个提交。
6. **提供 strict / stream / version 三档**，ESP32 推荐 stream。
7. **有界视图成为正式契约**，而不是依靠“这些字段通常很小”的假设。
8. **用独立 C99 客户端和确定性 Reader Demo 作为协议成立的验收基准。**

最核心的判断是：**r4 已经拥有一个相当完整的通用同步协议雏形。独立化的关键不是增加更多功能，而是消除领域硬编码，并把客户端资源消耗从实现经验变成可测试的协议契约。**
