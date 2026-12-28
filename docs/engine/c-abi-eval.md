# C ABI 再评估（P4，2026-12-29）

> 状态：评估完成。**结论：v1 不提供 C ABI**（维持 `design.md §10` / P0-D5「C ABI、daemon 协议、插件系统不进 v1」）。
> 本文件记录评估依据、成本与风险、重新立项的触发条件，以及将来若立项时的最小接口草案，供后续版本直接引用。

## 1. 背景

- `design.md §10` v1 开放承诺：源码可读、Rust API（`engine-core`）可用、示例（CLI + 最小嵌入）可跑；C ABI、daemon、文档站与社区治理在 Zime 切换后评估。
- P3 已完成宿主切换（`zime-server` 直接 Rust 依赖 `engine-core`，旧引擎与 librime 已移除）；P4 按计划对 C ABI 做再评估。
- 接口现状见 `api-v0.md`：`Workspace`（`Send + Sync`，mmap 只读）、`Session`（单线程状态机）、`Event` / `StepOutput` / `Effect`、`SessionOptions` 与 `OptionChange`、`UserOverlay`（共享句柄 + 覆盖层 TSV v1）、`Candidate`（含 `Arc<str>` 文本、来源、span、分数）。

## 2. 需求侧评估

| 潜在集成方 | 现状 | 是否需要 C ABI |
|---|---|---|
| Zime 输入法宿主（唯一生产集成方） | Rust 原生依赖 `engine-core` 路径 crate，零 FFI、无字符串拷贝、直接消费 `Effect::Persist` | 否 |
| 非 Rust 桌面 IME / 编辑器 / 浏览器原生层 | 目前没有已确认的集成需求；社区若接入，通常先要 C/C++ 可链接的 `.dll`/`.so` | 潜在，但未发生 |
| 脚本/批处理/验证工具（任意语言） | `engine-cli batch`（TSV/JSONL 查询或 `.zscript` 播放 → JSONL 结果）+ `.zscript` 会话脚本（`engine-testkit`） | 否（跨语言走进程即可） |
| Rust 第三方项目 | 直接依赖 `engine-core`（拆仓后可用 path/git 依赖） | 否 |

关键判断：**C ABI 的收益完全取决于是否存在真实非 Rust 集成方**；当前唯一集成方与所有验收工具都不需要它，先做会形成无人使用的长期兼容负担。

## 3. 成本与风险

| 维度 | 问题 | 代价 |
|---|---|---|
| 所有权与生命周期 | `StepOutput` 的 `Candidate`/`Preedit`/`Effect` 拥有 Rust 字符串与 `Vec`；C 侧需要借用视图（有效期至下一次 `step`/`destroy`）或调用方释放的拷贝；`UserOverlay` 共享句柄需引用计数或显式 clone/free | 需定义清晰的 view 生命周期并全部写进头文件；边界处易出悬挂指针/泄漏 |
| 字符串与编码 | 全部文本为 UTF-8，无 NUL 终止保证；错误信息为中文 | 统一 `(ptr, len)` + 显式 `\0` 终止备用；错误信息需拷贝到线程局部缓冲 |
| 错误与 panic 边界 | `engine-core` 全 crate `#![deny(unsafe_code)]`、`step` 无 panic 设计，但 FFI 边界仍需 `catch_unwind` 防御并转换为错误码 | 每个入口包一层防御 + 错误码枚举 + 线程局部错误串 |
| 枚举与选项 | `Event`/`Effect`/`OptionChange`/`CandidateKind` 等为 `#[non_exhaustive]`，Rust 侧可演进；C ABI 需整数 tag + 未知值兜底 + 结构体 `size`/版本字段 | 每次加事件/效果/选项都要扩 ABI 并保持旧头兼容 |
| 线程模型 | `Workspace` 可跨线程共享，`Session` 单线程独占；C 侧常假设可任意跨线程调用 | 需在文档与运行时明确“Session 只能单线程使用、Workspace 创建后可共享”，并处理误用 |
| 构建与分发 | `cdylib` + 静态库两套产物；Windows MSVC/GNU 运行库差异；导出符号与头文件维护；CI 增加多平台矩阵 | 持续维护成本；与“单 crate 零 unsafe”的简洁性相悖 |
| 性能 | 每键一次 FFI 调用本身可忽略（< 1 µs），但候选文本跨 FFI 需要拷贝/借用转换；Rust 侧 `Arc<str>` 零拷贝优势在 C 侧消失 | 相对 Rust 原生嵌入有可测开销（预计每页候选拷贝 < 10 µs 量级，仍远低于渲染预算），但会失去“零拷贝”卖点 |
| 许可与合规 | `cdylib` 方便非 Rust 方集成，但编译产物词库来自上游（如 GPL-3.0） | 分发文档需强调 `NOTICE.md` 的数据许可 |

## 4. 结论

1. **v1 不提供 C ABI**，`design.md §10` / P0-D5 维持不变；P4 不新增稳定 FFI 承诺，也不引入 `unsafe` 到 `engine-core`。
2. 非 Rust 集成的现成路径记入 README/Quickstart：跨语言批处理用 `engine-cli batch`（TSV/JSONL 查询或 `.zscript` 播放 → JSONL 结果），交互式/低延迟集成用 Rust 嵌入 `engine-core`（示例 `crates/engine-core/examples/minimal.rs`）。
3. 若将来出现真实需求，按 §5 的触发条件立项，以**独立可选 crate**（如 `engine-c-api`）提供，不改动 `engine-core` 的 Rust API 与 `deny(unsafe_code)` 约束。

## 5. 重新立项的触发条件（满足其一）

1. 出现 ≥ 2 个真实的非 Rust 宿主集成需求（如 C++ IME 框架、编辑器原生插件、浏览器扩展原生层）；
2. 进程内嵌入的性能/延迟预算无法通过跨进程（CLI/管道）满足，且有可复现的基准对比；
3. 社区有维护者愿意承接该 crate 的跨平台构建、头文件与兼容性测试。

## 6. 将来最小 C ABI 草案（仅留档，未实现）

原则：只暴露 `Workspace` / `Session` / `step` / 选项热更新 / 用户层最小集；字符串 UTF-8 `(ptr, len)`；输出借用视图有效期到下一次调用；所有入口返回 `int` 错误码（0 成功，负值为错误类别）并可取线程局部错误串；所有结构体首字段为 `size` 与 `abi_version`。

```c
/* zime_engine.h — 草案，未实现 */
#define ZE_ABI_VERSION 1
typedef struct ze_workspace ze_workspace; /* 线程安全，引用计数由调用方持有 */
typedef struct ze_session   ze_session;   /* 单线程使用 */

typedef struct ze_options {
    uint32_t size;          /* = sizeof(ze_options) */
    uint16_t page_size;     /* 1..=10，默认 7 */
    uint16_t fuzzy_mask;    /* FuzzyMask 位集 */
    uint8_t  learn, abbrev, correction, traditional, emoji, symbols, show_raw;
} ze_options;

enum ze_event_kind {
    ZE_EV_TEXT = 1, ZE_EV_BACKSPACE, ZE_EV_DELETE_FORWARD, ZE_EV_SELECT,
    ZE_EV_PAGE, ZE_EV_MOVE_CURSOR, ZE_EV_COMMIT, ZE_EV_CANCEL, ZE_EV_COMMIT_RAW
};
typedef struct ze_event {
    uint32_t kind;
    const char* text; uint32_t text_len; /* ZE_EV_TEXT */
    int32_t  arg0;                         /* index / delta */
    int32_t  arg1;                         /* MoveUnit */
} ze_event;

typedef struct ze_candidate_view {
    const char* text; uint32_t text_len;
    const char* comment; uint32_t comment_len; /* 可为空 */
    uint32_t kind, source;
} ze_candidate_view;

typedef struct ze_output_view {
    const ze_candidate_view* page; uint32_t page_len;
    int32_t selected;
    uint32_t page_index, page_size, has_prev, has_next;
    const char* preedit_raw; uint32_t preedit_len;
    uint32_t effect_count; /* 取值用 ze_output_effect_*() */
} ze_output_view;

/* 打开数据目录（manifest + mmap）；失败返回 NULL 并写 *err */
ze_workspace* ze_workspace_open(const char* data_dir, int32_t* err);
void         ze_workspace_free(ze_workspace* ws);

ze_session*  ze_session_new(const ze_workspace* ws, const char* schema_id,
                            const ze_options* opts, int32_t* err);
void         ze_session_free(ze_session* s);
int32_t      ze_session_step(ze_session* s, const ze_event* ev,
                             ze_output_view* out);       /* 视图有效期至下次调用/free */
int32_t      ze_session_set_option(ze_session* s, uint32_t kind, uint64_t val,
                                   ze_output_view* out);
/* 效果按索引读取：0=Commit(text, origin)，1=Persist(条目数)；具体以后续头文件为准 */
int32_t      ze_output_effect_kind(const ze_output_view* out, uint32_t i);
const char*  ze_output_effect_text(const ze_output_view* out, uint32_t i, uint32_t* len);
const char*  ze_last_error(void);                          /* 线程局部，直到下次调用 */
```

**工作量预估（若立项）**：crate 骨架 + 头文件 + 借用/释放生命周期 + 错误码 + 冒烟测试约 1–2 天；跨平台 CI、选项/枚举演进规则、ABI 兼容测试与文档约 3–5 天；不含 daemon 协议（引擎不开 socket/管道，宿主协议由宿主定义）。
