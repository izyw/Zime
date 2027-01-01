# 跨平台 FFI 与轻量数据分层（v1）

本文件定义自研引擎进入 Linux / macOS / Android / iOS 前的公共边界；Windows TSF 宿主仍可继续直接使用 engine-core，不必改为 FFI。

## 1. C ABI（engine-ffi）

- crate：`engine/crates/engine-ffi`，产物：`rlib` + `staticlib` + `cdylib`
- 头文件：`engine/crates/engine-ffi/include/zime_engine.h`
- ABI 版本：`ZIME_ENGINE_ABI_VERSION = 1`，`zime_engine_abi_version()`
- 约定：
  - 不透明句柄 `ZimeEngine` / `ZimeSession` / `ZimeStep`，不暴露 Rust 结构体布局；
  - 所有字符串为 UTF-8 C 字符串，返回的指针在所属 handle 释放前有效；
  - 每个事件返回新的 `ZimeStep`，调用方用 `zime_step_free` 释放；
  - FFI 层捕获 Rust panic，参数错误写 `err_buf`；
  - `engine-core` 保持 `#![deny(unsafe_code)]`，`unsafe` 只存在于 FFI 边界；
  - Session 内部保留 Workspace 引用，engine 可先释放；同一 Session/Step 不可并发访问，不同 Session 可并行。

### 已覆盖的事件

`text`、`backspace`、`delete_forward`、`select`、`page`、`move_cursor`、`commit`、`cancel`、`commit_raw`；
配置：`set_option`（page_size/fuzzy/learn/abbrev/correction/traditional/emoji/show_raw/nbest_full/beam_width）；
上下文：`set_context_text`、`set_time`；
用户层：`import_user_tsv`、`export_user_tsv`；
输出：预编辑（raw/cursor/hint/segments）、候选（text/comment/kind/source/span/score）、effect（commit/persist/beep）。

### 构建与验证

```bash
cd engine
cargo build --release -p engine-ffi
cargo test --release -p engine-ffi -- --test-threads=1
```

`engine-data` 不存在时 C ABI 测试会跳过数据相关断言；需要实际数据时设置：

```bash
ZIME_ENGINE_DATA=/path/to/engine-data cargo test --release -p engine-ffi -- --test-threads=1
```

## 2. 轻量数据分层

`engine-data` 通过 `scripts/build_data_layers.py` 拆为：

```text
data-layers/
  core/       # manifest.bin + 词典文件 + 小型内建表（punct/symbols/emoji/english/traditional）
  extras/     # abbrev.bin、rerank-*、ctx-rerank.json、short-word-freq.bin 等可选能力
  layers.json # 每层文件、大小、SHA-256
```

生成：

```bash
python3 engine/scripts/build_data_layers.py --src engine-data --out dist/data-layers
# 极简核心：core 也只保留 manifest + 词典，连小型扩展都放入 extras
python3 engine/scripts/build_data_layers.py --src engine-data --out dist/data-layers --minimal
```

加载：

```c
/* 基础包 + 可选包；缺失的可选扩展自动降级 */
engine = zime_engine_open_layered(core_dir, extras_dirs, extras_count, 1, err, sizeof err);
```

CLI 验证同等能力：

```bash
engine-cli batch --data dist/data-layers/core --allow-missing-ext ...
engine-cli batch --data dist/data-layers/core --extra-data dist/data-layers/extras ...
```

当前实测分层大小（2027-01-01 数据）：

- `core`：**84,943,883 字节**（manifest + pinyin.full.lex + 小型内建表；不含 abbrev 与统计重排表）
- `extras`：**108,999,068 字节**（abbrev 34MB、rerank-char/slot/word、ctx-rerank、short-word-freq）
- 分层打开与完整数据目录在 `nihao`、`tailang`、`dandang`、长句样例上候选结果与分数完全一致。
- 只打开 `core` 且 `allow_missing_ext=1` 时，引擎正常启动，缺失的简拼/重排能力按不可用降级。

说明：`short-word-freq.bin` 是宿主展示层可选数据，不属于 engine-core 必需文件；`--allow-missing-ext` 只放宽 manifest 登记的扩展产物，词典方案文件缺失仍会报错并阻止启动。

## 3. 后续平台接入约定

- Linux：薄适配层调用 C ABI（fcitx5/IBus），候选窗渲染在宿主；
- macOS：InputMethodKit 宿主链接静态库（`libzime_engine_ffi.a`）；
- Android：Kotlin `InputMethodService` 通过 JNI 调 `.so`（按 ABI 构建），数据用 core + 可选包；
- iOS：Swift/ObjC 键盘扩展链接静态库，App Group 共享数据，优先只加载 core，重数据按需放入 extras。

所有平台继续复用同一套 `engine-replay` query/session 门禁与 `engine-ffi` 契约测试；移动端可在轻量数据上单独设定可接受的准确率/内存预算，而不是降低引擎正确性要求。
