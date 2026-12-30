# 许可与第三方声明（NOTICE）

本仓库是 Zime 拼音引擎的源码仓库。代码以 **GPL-3.0**（SPDX：`GPL-3.0-only`）发布，随仓库分发的数据资产与**不随仓库分发**的编译产物分别说明如下。

## 1. 代码

- 范围：`crates/`（`engine-core` / `engine-compiler` / `engine-cli` / `engine-testkit`）与 `scripts/`。
- 许可：**GNU General Public License v3.0（仅第 3 版，SPDX：`GPL-3.0-only`）**，全文见同目录 [`LICENSE`](LICENSE)。
- 版权：`Copyright (c) 2026 izyw`

## 2. 随仓库分发的数据资产（`assets/`）

| 路径 | 来源 | 许可 | 说明 |
|---|---|---|---|
| `assets/opencc/STCharacters.txt`、`assets/opencc/STPhrases.txt` | Open Chinese Convert (OpenCC) 简繁转换词表 | Apache-2.0 | 文件头保留 OpenCC 原始声明；`engine-compiler build` 用其生成 `traditional.bin` |
| `assets/symbols/symbols.tsv` | 本项目整理 | GPL-3.0-only（随本仓库） | 49 组精确符号码表（与 Zime 宿主符号表同源） |
| `assets/lm/zh_wordfreq.tsv` | 派生自 jieba `dict.txt`（MIT，`Copyright (c) 2013 Sun Junyi`，https://github.com/fxsjy/jieba） | 上游 MIT（全文见 `assets/lm/LICENSE-jieba.txt`）；随本仓库以 GPL-3.0-only 分发 | 中文 unigram 词频表（136,547 条：原表词频 ≥ 5、含中文、无空白，去重取最大；另含 1 条 Zime 手工补充词条「传男不传女」，2026-12-30 用户反馈加入，仅作同码占位词频排序）；`engine-compiler build` 读取，仅用于 `ext` / `tencent` 占位权重词条的同码词频校准 |

> `engine-compiler build --source <词库源目录>` 还会读取词库源目录内的 `default.yaml`（标点）、`symbols_v.yaml`（v 面板分类）、`opencc/emoji.txt`（表情附加）、`en_dicts/*`（英文与混输表）；这些文件由使用者自备，其权利与许可随各自上游。

## 3. 不随仓库分发的编译产物（派生数据）

`engine-compiler build` 生成的 `manifest.bin`、`pinyin.full.lex`、`abbrev.bin`、`emoji.bin`、`english.bin`、`symbols.bin`、`punct.bin`、`traditional.bin` 是**派生数据**，不提交到本仓库，由使用者用自备的词库源与 `assets/` 资产自行编译：

- 词库源（例如社区维护的 GPL-3.0 拼音词库）的版权与许可随其上游；编译出的索引数据受上游许可约束（如 GPL-3.0 要求分发时提供对应源码/获取方式并保留署名）。
- `traditional.bin` 派生自 `assets/opencc/`（Apache-2.0）。
- 本仓库对派生数据本身不作额外授权，也不分发任何预编译数据包。

## 4. 依赖

- 运行时：`memmap2`（MIT OR Apache-2.0）；`engine-core` 不依赖其它第三方 crate。
- 工具/测试：`serde_json`（MIT OR Apache-2.0），仅 `engine-testkit` 开发与验收工具使用。
