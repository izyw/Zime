# Quickstart（5 分钟跑通）

以下命令均在 `engine/` 目录下执行（独立仓库里即为仓库根目录）。需要稳定版 Rust 工具链（edition 2021）。首次构建会联网下载 `memmap2` / `serde_json` 两个依赖；离线环境可加 `--offline` 使用本地缓存。

## 1. 用最小示例词库编译数据

仓库自带一个几十条词的演示词库 `examples/minidict/`（**仅供演示**，不是完整词典）：

```sh
cargo run --release -p engine-compiler -- build --source examples/minidict --out target/minidata
cargo run --release -p engine-compiler -- inspect --out target/minidata
```

预期输出（节选）：

```text
数据格式版本：2
生成工具：engine-compiler 0.0.1
方案数：4
扩展产物：3 个（symbols=2(2), traditional=5(5), abbrev=6(6)）
  方案 pinyin.full（全拼）：… 
```

产物目录 `target/minidata/` 里有 `manifest.bin`、`pinyin.full.lex`（四方案共享）、`symbols.bin`、`traditional.bin`、`abbrev.bin` 等（扩展产物视词库源与资产而定；`default.yaml` 存在时另有 `punct.bin` 等）。

## 2. 跑最小嵌入示例（Rust 宿主视角）

`crates/engine-core/examples/minimal.rs` 演示完整链路：`Workspace::open` → `Session::new` → 逐字符 `step(Event::Text)` → 打印预编辑与当前页 → `Event::Select` / `Event::Commit` → 处理 `Effect::Commit`（上屏）与 `Effect::Persist`（学习批次，宿主负责落盘）。

```sh
cargo run --release -p engine-core --example minimal -- --data target/minidata nihao
```

预期输出（节选）：

```text
工作区就绪：4 个方案，数据格式 v2，内容哈希 …
预编辑：nihao（分段 ni'hao，光标 5）
第 1 页（前页=false 后页=false，本页 2 项）
> 0 你好  [Dictionary]
  1 你  [Dictionary]
上屏：你好
学习批次：1 条（宿主负责写入用户层）
  学习 你好 音节=[…] 累计次数=1
提交后仍在组字：false
```

可选参数：`--schema pinyin.double.ziran|pinyin.double.ms|pinyin.double.xiaohe`、`--page 1..=10`、`--fuzzy zh-z,ch-c`、`--traditional`、`--emoji`。换成其它键串试：`nue`、`buzheng`、`shurufa`、`zhongguo`。

## 3. 交互试打（参考 CLI）

```sh
cargo run --release -p engine-cli -- --data target/minidata
```

交互指令（每行一条）：

| 指令 | 含义 |
|---|---|
| `t <文本>` | 输入键串（逐字符喂入） |
| `s <i>` | 选当前页第 i 项（0 起）并上屏 |
| `p <±n>` | 翻页 |
| `b` / `d` | 退格 / 删除后一项 |
| `c` | 提交当前选中项；`raw` 原样提交；`esc` 取消 |
| `opt key=val;...` | 选项热更新（如 `opt page=5;fuzzy=zh-z,trad=1;emoji=1;learn=0`） |
| `q` | 退出 |

示例会话：

```text
> t nihao
...（显示候选）
> s 0
上屏：你好
> t zhongguo
> c
> q
```

批量模式（用例 → JSONL 结果）：

```sh
cargo run --release -p engine-cli -- batch --data target/minidata --cases <query.tsv> --out <out.jsonl>
cargo run --release -p engine-cli -- batch --data target/minidata --cases <query.jsonl> --out <out.jsonl>
cargo run --release -p engine-cli -- batch --data target/minidata --cases <script.zscript|脚本目录> --out <scripts.jsonl>
```

- TSV / `.jsonl`：每例输出一行查询结果（候选、`select0` 等）；JSONL 输入字段 `id/cat/schema/options/input/expect/require`（`input` 必填，`expect` 可为 `a|b` 或数组）。
- `.zscript` / 脚本目录：按会话脚本逐条断言，每脚本输出一行 `{"kind":"script",…,"passed":…,"error":…}`，有失败脚本时退出码 1。

## 4. 使用真实词库编译数据

换用你自己的词库源目录（例如社区维护的完整拼音词库，或自建词表）：

```sh
cargo run --release -p engine-compiler -- build --source <词库源目录> --out <data-dir>
cargo run --release -p engine-cli -- --data <data-dir>
```

词库源目录约定（`--source`）：

- 根目录的 `*.dict.yaml` 主表：YAML 头含 `import_tables: [...]`，列出要加载的子表（如 `cn_dicts/8105`、`cn_dicts/base` 等；不带后缀时自动补 `.dict.yaml`）。若找不到主表，按默认顺序尝试 `cn_dicts/zime_extra`、`cn_dicts/zime_extra_pin`、`cn_dicts/8105`、`cn_dicts/base`、`cn_dicts/ext`、`cn_dicts/tencent`、`cn_dicts/others` 及同名根级表。
- 子表格式：`---` 头（可选 `columns: [text, pinyin, weight]`，缺省即此三列）→ `...` → 每行 `text<TAB>pinyin<TAB>weight`。`pinyin` 为空格分隔的无调小写音节；单字表（名称以 `8105` 开头）用于字表与自动注音，缺失时由词库中显式单字积累。
- 可选文件（存在才会产出对应扩展产物）：`default.yaml`（标点 `punctuator`，产出 `punct.bin`）、`symbols_v.yaml`（v 面板分类）、`opencc/emoji.txt`（表情附加，产出 `emoji.bin`）、`en_dicts/*`（英文与中英混输表，产出 `english.bin`）。
- 资产 `assets/symbols/symbols.tsv`、`assets/opencc/STCharacters.txt`、`STPhrases.txt` 默认从仓库 `assets/` 读取（也可 `--assets <目录>` 指定）。
- 小白验证：`cargo run --release -p engine-compiler -- verify --out <data-dir>`。

> 数据许可：编译产物是派生数据，权利随你使用的上游词库（例如 GPL-3.0 词库的署名与源码提供义务），见 [NOTICE.md](NOTICE.md)。

## 5. 在 Rust 项目里嵌入

```toml
[dependencies]
engine-core = { path = "../engine/crates/engine-core" }   # 或拆仓后的独立仓库路径
```

核心用法（完整可运行版本见 `crates/engine-core/examples/minimal.rs`）：

```rust
use engine_core::types::{Effect, Event, SchemaId, SessionOptions};
use engine_core::{Session, Workspace};

let ws = Workspace::open(std::path::Path::new("data"))?;           // 打开编译产物（mmap，只读，可跨线程共享）
let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), SessionOptions::default(), None)?;

for ch in "nihao".chars() {
    let out = s.step(Event::Text(std::sync::Arc::from(ch.to_string().as_str())));
    // 显示 out.preedit / out.page；翻页用 Event::Page { delta }；退格 Event::Backspace；取消 Event::Cancel
}
let out = s.step(Event::Commit);
for eff in out.effects {
    match eff {
        Effect::Commit { text, .. } => { /* 写入宿主文本服务 */ }
        Effect::Persist(batch) => { /* 学习批次：异步写入用户层 user.tsv */ }
        _ => {}
    }
}
```

- `Session` 单线程使用（不实现 `Sync`），`Workspace` 可跨线程共享。
- 选项热更新用 `s.set_option(OptionChange::PageSize(5))` 等；切方案 = 新建 `Session`。
- 用户层（学习/置顶/删除/短语/TSV）用 `s.user()` / `s.pin_candidate(i)` / `s.erase_candidate(i)` / `s.add_phrase(code, text)` / `s.export_user_tsv()` / `s.import_user_tsv(tsv)`。
- 完整类型与不变量见 [docs/engine/api-v0.md](../docs/engine/api-v0.md)。

## 6. 跑测试与验收

```sh
# 工作区全部单元/集成测试（契约测试需要数据目录才真正运行）
cargo test --release --workspace

# Linux / macOS / Git Bash
ZIME_ENGINE_DATA=<data-dir> cargo test --release --workspace
# PowerShell
$env:ZIME_ENGINE_DATA = "<data-dir>"; cargo test --release --workspace
```

- 未设置 `ZIME_ENGINE_DATA` 时 `tests/contract.rs` 会打印「跳过」并返回通过；设置后 22 项契约全部执行。
- 基准与质量对拍（需要完整词库数据与 `docs/baseline/`）：
  ```sh
  cargo run --release -p engine-testkit --bin engine-bench -- --data <data-dir> --gate docs/baseline/perf-v1.6.7.json --out <out-dir>
  cargo run --release -p engine-testkit --bin engine-replay -- --cases docs/cases --old snapshot docs/baseline/quality-v1.6.7.json --new "<engine-cli 路径> --data <data-dir>" --modes query,session --out <out-dir>
  cargo run --release -p engine-testkit --bin engine-fuzz -- --steps 100000 --seed 1
  ```
- 一键验收编排：`python scripts/accept.py --stage p2 --data <data-dir> --out <out-dir>`（独立仓库中默认跳过宿主侧；宿主仓库内可 `--stage p3` 连同 Zime 侧回归）。

## 常见问题

- **`Workspace::open` 报缺 `manifest.bin` / 版本不符**：数据目录必须是 `engine-compiler build --out` 的产物；旧格式请重新 `build`。
- **契约测试显示 0 项或「跳过」**：设置 `ZIME_ENGINE_DATA` 指向数据目录后重跑。
- **想换双拼/模糊音**：`--schema pinyin.double.xiaohe`、`--fuzzy zh-z,ch-c`（CLI 交互里用 `opt fuzzy=...`）。
- **数据许可**：见 [NOTICE.md](NOTICE.md)；本仓库不分发任何预编译词库数据。
