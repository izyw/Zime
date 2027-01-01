//! 打包期编译器：词库 YAML → 版本化二进制（`.lex` + `manifest.bin` + 扩展产物）。
//!
//! 子命令：
//! - `build   --source <dir> --out <dir> [--schemas a,b]`（默认全拼 + 自然码/微软/小鹤三套双拼）
//! - `inspect --out <dir>`
//! - `verify  --out <dir> [--source <dir>]`（校验哈希/结构；给 `--source` 时重编两次比对字节）
//! - `migrate`（P2 旧用户数据迁移）
//!
//! 产物格式与 `engine-core::data` 严格对应（manifest v2 + LEX v1，全部小端；相同输入两次构建逐字节一致）。
//! 四套方案共享同一份词库文件 `pinyin.full.lex`（词典键是规范音节，与编码类型无关），
//! 方案差异只在 manifest 里登记的 `codec`（0=全拼，1/2/3=自然码/微软/小鹤）。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use engine_core::data::{
    ext_tag, lex_bloom_step, lex_hash_ids, lex_offsets, sha256, LexStats, Workspace,
    LEX_BUCKET_SLOT_LEN, LEX_BUCKET_TAG_MASK, LEX_BUCKET_TAG_SHIFT, LEX_ENTRY_LEN,
    LEX_ENTRY_WORD_ID_MASK, LEX_HEADER_LEN,
    LEX_KEY_MAX_ARENA_BYTES, LEX_KEY_MAX_ENTRIES, LEX_KEY_MAX_ENTRY_LEN, LEX_KEY_MAX_LEN,
    LEX_KEY_REC_LEN, LEX_MAX_ENTRY_SCORE, LEX_MAX_KEYS_PER_SLOT, LEX_MAX_WORDS, LEX_MAGIC,
    LEX_VERSION, LEX_WORD_MAX_TEXT_BYTES, LEX_WORD_REC_LEN, LEX_WORD_SINGLE_FLAG, MANIFEST_MAGIC,
    MANIFEST_VERSION,
};
use engine_core::pinyin::{segment, syllable_count, syllable_id, syllable_str};
use engine_core::rank::score_from_weight;
use engine_core::types::{CodecKind, SchemaId, WorkspaceOptions};
use engine_core::user::{
    demote_legacy_single_count, normalize_phrase_code, normalize_phrase_text,
    parse_code_syllables, tsv_escape, UserOverlay, PHRASE_MAX,
};

const TOOL: &str = concat!("engine-compiler ", env!("CARGO_PKG_VERSION"));
const DEFAULT_SCHEMAS: &[&str] = &[
    "pinyin.full",
    "pinyin.double.ziran",
    "pinyin.double.ms",
    "pinyin.double.xiaohe",
];

/// 可构建的方案规格（id、显示名、描述、编码类型）。
struct SchemaSpec {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    codec: CodecKind,
}

const SCHEMA_SPECS: &[SchemaSpec] = &[
    SchemaSpec {
        id: "pinyin.full",
        name: "全拼",
        description: "全拼拼音方案（内置词库，engine-compiler 编译）",
        codec: CodecKind::Full,
    },
    SchemaSpec {
        id: "pinyin.double.ziran",
        name: "双拼·自然码",
        description: "双拼（自然码键位）",
        codec: CodecKind::DoublePinyinZiran,
    },
    SchemaSpec {
        id: "pinyin.double.ms",
        name: "双拼·微软",
        description: "双拼（微软键位；ing 为 ; 键）",
        codec: CodecKind::DoublePinyinMs,
    },
    SchemaSpec {
        id: "pinyin.double.xiaohe",
        name: "双拼·小鹤",
        description: "双拼（小鹤键位）",
        codec: CodecKind::DoublePinyinXiaohe,
    },
];

fn schema_spec(id: &str) -> Option<&'static SchemaSpec> {
    SCHEMA_SPECS.iter().find(|s| s.id == id)
}

/// 共享词库产物文件名（四套方案共用；词典键是规范音节 id 序列）。
const LEX_FILE: &str = "pinyin.full.lex";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        print_usage();
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("{}", TOOL);
        return ExitCode::SUCCESS;
    }
    let cmd = args[0].as_str();
    let rest = &args[1..];
    let r = match cmd {
        "build" => cmd_build(rest),
        "inspect" => cmd_inspect(rest),
        "verify" => cmd_verify(rest),
        "migrate" => match cmd_migrate(rest) {
            Ok(code) => return code,
            Err(e) => Err(e),
        },
        other => Err(format!("未知子命令：{other}")),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("engine-compiler: {e}");
            ExitCode::from(1)
        }
    }
}

fn print_usage() {
    println!(
        "{TOOL}\n\
         用法：\n  \
         engine-compiler build   --source <词库源目录> --out <data-dir> [--schemas a,b] [--assets <dir>]\n  \
         engine-compiler inspect --out <data-dir>\n  \
         engine-compiler verify  --out <data-dir> [--source <词库源目录>]\n  \
         engine-compiler migrate --legacy-user <旧版用户目录或 Zime 数据根> [--legacy-syncdir <旧同步目录>] --out <dir> [--data <engine-data-dir>]\n\
         也支持 --version / -V。"
    );
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

// ---------------------------------------------------------------------------
// build
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct RawDict {
    path: PathBuf,
    cols: Vec<String>,
    rows: Vec<Vec<String>>,
}

fn parse_dict_file(path: &Path) -> Result<RawDict, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
    let mut cols: Vec<String> = Vec::new();
    let mut in_body = false;
    let mut in_cols = false;
    let mut rows = Vec::new();
    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        if !in_body {
            let t = line.trim();
            if t == "..." {
                in_body = true;
                in_cols = false;
                continue;
            }
            if t == "---" {
                continue;
            }
            if t.starts_with("columns:") {
                in_cols = true;
                continue;
            }
            if in_cols {
                if let Some(c) = t.strip_prefix("- ") {
                    cols.push(c.trim().to_string());
                    continue;
                }
                in_cols = false;
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<String> = line.split('\t').map(|s| s.to_string()).collect();
        rows.push(fields);
    }
    if cols.is_empty() {
        cols = vec![
            "text".to_string(),
            "pinyin".to_string(),
            "weight".to_string(),
        ];
    }
    Ok(RawDict {
        path: path.to_path_buf(),
        cols,
        rows,
    })
}

fn col_index(cols: &[String], name: &str) -> Option<usize> {
    cols.iter().position(|c| c == name)
}

fn parse_import_tables(raw: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_list = false;
    for line in raw.lines() {
        let t = line.trim();
        if t == "import_tables:" {
            in_list = true;
            continue;
        }
        if in_list {
            if t == "..." || (!line.starts_with(' ') && !line.starts_with('\t') && !t.is_empty()) {
                break;
            }
            if t.starts_with('#') || t.is_empty() {
                continue;
            }
            if let Some(rest) = t.strip_prefix("- ") {
                let item = rest.split('#').next().unwrap_or("").trim();
                if !item.is_empty() {
                    names.push(item.to_string());
                }
            }
        }
    }
    names
}

/// 扫描词库源根目录下的主词表，由 `import_tables` 决定词库顺序；
/// 优先选择引入 `cn_dicts/` 子表的主词表；找不到时按固定默认顺序查找。
fn resolve_tables(source: &Path) -> Result<Vec<PathBuf>, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = fs::read_dir(source) {
        for ent in rd.flatten() {
            let p = ent.path();
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if p.is_file() && name.ends_with(".dict.yaml") {
                candidates.push(p);
            }
        }
    }
    candidates.sort();
    let mut main_tables: Vec<Vec<String>> = Vec::new();
    for p in candidates {
        let raw = fs::read_to_string(&p)
            .map_err(|e| format!("读取 {} 失败：{e}", p.display()))?;
        let imports = parse_import_tables(&raw);
        if !imports.is_empty() {
            main_tables.push(imports);
        }
    }
    let mut names: Vec<String> = main_tables
        .iter()
        .find(|imp| imp.iter().any(|n| n.starts_with("cn_dicts/")))
        .or_else(|| main_tables.first())
        .cloned()
        .unwrap_or_default();
    if names.is_empty() {
        names = vec![
            "cn_dicts/zime_extra".into(),
            "cn_dicts/zime_extra_pin".into(),
            "cn_dicts/8105".into(),
            "cn_dicts/base".into(),
            "cn_dicts/ext".into(),
            "cn_dicts/tencent".into(),
            "cn_dicts/others".into(),
            "zime_extra".into(),
            "zime_extra_pin".into(),
            "8105".into(),
            "base".into(),
            "ext".into(),
            "tencent".into(),
            "others".into(),
        ];
    }
    let mut paths = Vec::new();
    for n in names {
        let mut p = source.join(&n);
        if p.extension().is_none() {
            p.set_extension("dict.yaml");
        } else if p.extension().and_then(|e| e.to_str()) != Some("yaml")
            && p.extension().and_then(|e| e.to_str()) != Some("yml")
        {
            let mut q = p.as_os_str().to_os_string();
            q.push(".dict.yaml");
            p = PathBuf::from(q);
        }
        if !p.is_file() {
            return Err(format!("词库文件不存在：{}", p.display()));
        }
        paths.push(p);
    }
    Ok(paths)
}

/// 解析单字读音表（8105）：字 → 读音 → 最高权重。
type CharTable = HashMap<char, Vec<(String, u32)>>;

fn build_char_table(dicts: &[(RawDict, String)]) -> Result<CharTable, String> {
    // 优先使用 8105 字表；否则从所有显式单字词条积累。
    let idx = dicts
        .iter()
        .position(|(_, name)| name == "8105" || name.starts_with("8105."));
    let mut table: HashMap<char, BTreeMap<String, u32>> = HashMap::new();
    {
        let push = |ch: char, py: &str, w: u32, table: &mut HashMap<char, BTreeMap<String, u32>>| {
            let e = table.entry(ch).or_default();
            e.entry(py.to_string())
                .and_modify(|old| {
                    if w > *old {
                        *old = w;
                    }
                })
                .or_insert(w);
        };
        match idx {
            Some(i) => {
                let (d, _) = &dicts[i];
                let ti = col_index(&d.cols, "text")
                    .ok_or_else(|| format!("{} 缺少 text 列", d.path.display()))?;
                let pi = col_index(&d.cols, "pinyin")
                    .ok_or_else(|| format!("{} 缺少 pinyin 列", d.path.display()))?;
                let wi = col_index(&d.cols, "weight");
                for row in &d.rows {
                    let Some(text) = row.get(ti) else { continue };
                    let Some(py_raw) = row.get(pi) else { continue };
                    let mut chars = text.chars();
                    let (Some(ch), None) = (chars.next(), chars.next()) else {
                        continue;
                    };
                    let w = wi
                        .and_then(|k| row.get(k))
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .map(|v| v.max(0.0) as u32)
                        .unwrap_or(1);
                    for py in py_raw.split_whitespace() {
                        let lower = py.to_ascii_lowercase();
                        if syllable_id(&lower).is_some() {
                            push(ch, &lower, w, &mut table);
                        }
                    }
                }
            }
            None => {
                for (d, _) in dicts {
                    let ti = col_index(&d.cols, "text").unwrap_or(0);
                    let pi = col_index(&d.cols, "pinyin");
                    let wi = col_index(&d.cols, "weight");
                    for row in &d.rows {
                        let Some(text) = row.get(ti) else { continue };
                        let mut chars = text.chars();
                        let (Some(ch), None) = (chars.next(), chars.next()) else {
                            continue;
                        };
                        let Some(py_raw) = pi.and_then(|k| row.get(k)) else {
                            continue;
                        };
                        let w = wi
                            .and_then(|k| row.get(k))
                            .and_then(|s| s.trim().parse::<f64>().ok())
                            .map(|v| v.max(0.0) as u32)
                            .unwrap_or(1);
                        for py in py_raw.split_whitespace() {
                            let lower = py.to_ascii_lowercase();
                            if syllable_id(&lower).is_some() {
                                push(ch, &lower, w, &mut table);
                            }
                        }
                    }
                }
            }
        }
    }
    if table.is_empty() {
        return Err("找不到 8105 字表，无法为无注音词条自动注音".to_string());
    }
    let mut out = HashMap::with_capacity(table.len());
    for (ch, reads) in table {
        // 按权重降序、读音字典序，保证确定性
        let mut v: Vec<(String, u32)> = reads.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out.insert(ch, v);
    }
    Ok(out)
}

/// 多音字参与自动注音的读音（权重 > 最高权重 * 5/100）。
fn participating_readings(table: &CharTable, ch: char) -> Option<Vec<String>> {
    let reads = table.get(&ch)?;
    let max = reads.first()?.1;
    let part: Vec<String> = reads
        .iter()
        .filter(|(_, w)| (*w as u64) * 20 > (max as u64))
        .map(|(py, _)| py.clone())
        .collect();
    if part.is_empty() {
        reads.first().map(|(py, _)| vec![py.clone()])
    } else {
        Some(part)
    }
}

/// 无注音词条按字表自动注音：每字取参与读音，笛卡尔积（上限 64 组）。
fn auto_pinyin(table: &CharTable, text: &str) -> Option<Vec<Vec<String>>> {
    const MAX_COMBOS: usize = 64;
    let mut opts: Vec<Vec<String>> = Vec::with_capacity(text.len());
    for ch in text.chars() {
        opts.push(participating_readings(table, ch)?);
    }
    let mut out: Vec<Vec<String>> = vec![Vec::with_capacity(opts.len())];
    for choices in opts {
        let mut next = Vec::new();
        for prefix in &out {
            for c in &choices {
                let mut p = prefix.clone();
                p.push(c.clone());
                next.push(p);
                if next.len() >= MAX_COMBOS {
                    break;
                }
            }
            if next.len() >= MAX_COMBOS {
                break;
            }
        }
        out = next;
    }
    Some(out)
}

/// 词典条目：分数 + 是否来自占位权重短语库（`ext` / `tencent`）。
#[derive(Clone, Copy)]
struct DictEntry {
    score: i32,
    phrase_lib: bool,
}

/// 去重后的词条：ids → 文本 → 分数（先出现的权重生效，按 import 顺序）。
#[derive(Default)]
struct Collected {
    /// 键按 id 序列字典序排序（BTreeMap 的键是 Vec<u16>）。
    by_key: BTreeMap<Vec<u16>, BTreeMap<String, DictEntry>>,
    skipped_bad_syllable: u64,
    skipped_auto_missing: u64,
    skipped_empty: u64,
    skipped_long_text: u64,
    /// 占位短语库里被丢弃的「代词开头 3 字」口语句碎片条数（见
    /// [`phrase_dropped_pronoun_phrase`]）。
    skipped_pronoun_phrase: u64,
    read_entries: u64,
}

const MAX_TEXT_BYTES: usize = u16::MAX as usize;

/// 占位短语库（`ext` / `tencent`）里被丢弃的「代词开头纯汉字 3 字」条目（共 3115 条）。
///
/// 这两库的权重只是统一占位 100，3 字条目大量是口语句碎片（「你好嘛」「你亲爹」「你大爷」
/// 「我西望」「他世界」），不是词典词条；若编译进词库，它们会以 100_000 先验与同键真实词
/// 正面竞争（`nihaoma` 的「你好嘛」压过 base 真词「你好吗」），并把短输入首屏塞满编造的
/// 三字短语。这类口语输入按「代词单字 + 常用词 / 逐字」即可上屏；base 里带真实权重的
/// 真实惯用语（「我爱你」「我想你」「你放心」）不受影响。≥4 字的占位短语（长句组合用）保留。
fn phrase_dropped_pronoun_phrase(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !"我你他她它咱俺您".contains(first) {
        return false;
    }
    let mut n = 1usize;
    for c in chars {
        if !('\u{4e00}'..='\u{9fff}').contains(&c) {
            return false;
        }
        n += 1;
    }
    n == 3
}

/// 短语词库（`ext` / `tencent`）的权重只是“存在性”占位值（90–100，无词频区分）。
/// 若直接取对数，整词短语的节点分会远低于“高频二字词 + 单字”的拆分路径，
/// 导致“我们一起去公园玩”（tencent 有整词“去公园玩”）永远输给“公园完/万/晚”。
/// 编译期统一校准为一个中等先验权重，配合 `edge_score` 的每词下沉常数，
/// 让长词短语与常见拆分路径可比。
const PHRASE_PRIOR_WEIGHT: u32 = 100_000;
const PHRASE_LIBS: &[&str] = &["ext", "tencent"];

/// 词频校准的档差（定点分 1.0 = 4096）。同键组内按词频排出的名次每落后一名扣一档；
/// 档差 1 个定点单位（1/4096 分），只决定同键候选的先后，不改变词条在跨键路径上的量级，
/// 也保证同键上百个同音词时分数不会下溢。
const PHRASE_LM_TIER_STEP: i32 = 1;
/// 占位短语被真实词条压过时的整体下沉量（定点分，1.0 = 4096，与引擎 Score::SCALE 一致）。
/// 16.0 分：降权后基础分归零（`max_real - gap ≤ 0`），即占位词不再参与首屏词条竞争——
/// 即便叠加整词精确加成也只落在低频单字附近（如 fuwuqi 的 tencent 占位词 副武器
/// 让位给 服务器/服务 与常用单字）；未冲突的占位短语（只在长句里拼接使用、同键无
/// 真实低频词）不受影响，仍可按原权重参与整句组合。
const PHRASE_DEMOTE_GAP: i32 = 16 * 4096;

impl Collected {
    fn insert(&mut self, ids: Vec<u16>, text: &str, score: i32, phrase_lib: bool) {
        if text.is_empty() {
            self.skipped_empty += 1;
            return;
        }
        if text.len() > MAX_TEXT_BYTES || ids.len() > u16::MAX as usize {
            self.skipped_long_text += 1;
            return;
        }
        let key_entry = self.by_key.entry(ids).or_default();
        key_entry
            .entry(text.to_string())
            .or_insert(DictEntry { score, phrase_lib });
    }
}

fn collect_dicts(dicts: Vec<(RawDict, String)>) -> Result<Collected, String> {
    let table = build_char_table(&dicts)?;
    let mut out = Collected::default();
    for (d, name) in &dicts {
        let ti = col_index(&d.cols, "text")
            .ok_or_else(|| format!("{} 缺少 text 列", d.path.display()))?;
        let pi = col_index(&d.cols, "pinyin");
        let wi = col_index(&d.cols, "weight");
        let phrase_lib = PHRASE_LIBS.contains(&name.as_str());
        for row in &d.rows {
            out.read_entries += 1;
            let Some(text_raw) = row.get(ti) else {
                out.skipped_empty += 1;
                continue;
            };
            let text = text_raw.trim();
            if text.is_empty() {
                out.skipped_empty += 1;
                continue;
            }
            if phrase_lib && phrase_dropped_pronoun_phrase(text) {
                out.skipped_pronoun_phrase += 1;
                continue;
            }
            let weight = if phrase_lib {
                PHRASE_PRIOR_WEIGHT
            } else {
                wi.and_then(|k| row.get(k))
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .map(|v| v.max(1.0) as u32)
                    .unwrap_or(1)
            };
            let score = score_from_weight(weight);
            let py_raw = pi
                .and_then(|k| row.get(k))
                .map(|s| s.trim())
                .unwrap_or("");
            if !py_raw.is_empty() {
                let mut ids: Vec<u16> = Vec::new();
                let mut bad = false;
                for tok in py_raw.split_whitespace() {
                    let lower = tok.to_ascii_lowercase();
                    match syllable_id(&lower) {
                        Some(id) => ids.push(id),
                        None => {
                            bad = true;
                            out.skipped_bad_syllable += 1;
                            break;
                        }
                    }
                }
                if bad {
                    continue;
                }
                if ids.is_empty() {
                    out.skipped_bad_syllable += 1;
                    continue;
                }
                out.insert(ids, text, score, phrase_lib);
            } else {
                // 无注音：按字表自动注音
                match auto_pinyin(&table, text) {
                    Some(combos) => {
                        for c in combos {
                            let mut ids = Vec::with_capacity(c.len());
                            let mut bad = false;
                            for tok in &c {
                                match syllable_id(tok) {
                                    Some(id) => ids.push(id),
                                    None => {
                                        bad = true;
                                        break;
                                    }
                                }
                            }
                            if !bad && !ids.is_empty() {
                                out.insert(ids, text, score, phrase_lib);
                            }
                        }
                    }
                    None => out.skipped_auto_missing += 1,
                }
            }
        }
    }
    Ok(out)
}

/// 词频资产（`assets/lm/zh_wordfreq.tsv`，jieba dict.txt 派生的中文 unigram 词频）解析：
/// 每行 `词<TAB>词频`，`#` 开头与空行跳过；格式错误直接报错（不静默丢数据）。
fn parse_wordfreq(text: &str) -> Result<HashMap<String, u32>, String> {
    let mut out: HashMap<String, u32> = HashMap::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split('\t');
        let word = parts.next().unwrap_or("").trim();
        let Some(freq_raw) = parts.next() else {
            return Err(format!("词频资产第 {} 行缺列（应为 词<TAB>词频）", idx + 1));
        };
        let freq: u32 = freq_raw
            .trim()
            .parse()
            .map_err(|_| format!("词频资产第 {} 行词频不是非负整数：{freq_raw}", idx + 1))?;
        if !word.is_empty() && freq > 0 {
            out.entry(word.to_string()).or_insert(freq);
        }
    }
    Ok(out)
}

/// 词频校准统计（构建报告用）。
#[derive(Default)]
struct LmStats {
    /// 加载的词频条目数（0 = 未找到词频资产，未做校准）。
    terms: u64,
    /// 发生改动的同键组数。
    keys_calibrated: u64,
    /// 因压过真实权重词条而被降权的占位词条数。
    demoted: u64,
    /// 全占位组内按词频重排的占位词条数。
    reordered: u64,
}

/// 占位权重词条的同码词频校准（编译期一次性，运行期零开销、零额外内存）。
///
/// 背景：`ext` / `tencent` 两库的权重是“存在性”占位值（统一 `PHRASE_PRIOR_WEIGHT`），
/// 同码竞争时只能按文本字节序，会出现“生僻/笔误占位短语压过真实高频词”：
/// `chuliqi` 出力气 > 处理器（两者皆占位，同分比字节序）、
/// `shunqiziran` 顺气自然 > 顺其自然（占位 100_000 压过 base 25600）。
/// 校准只作用于 `phrase_lib` 词条，不触碰 `base` / `zime_extra` 等真实权重词条：
/// 1) 同键组里占位词条压过真实词条（占位分 > 真实最高分）且该组真实词在词频表里
///    有记录（f>0）时，占位词条整体降到真实最高分之下并按词频排序；
///    真实词无词频记录时整组不动（保留口语长尾的占位短语先手）；
/// 2) 同键组里全是占位词条时，按词频（未知记 0）排序，未知/低频排后；
/// 3) 词频只在同键组内决定先后（档差 1 个定点单位 = 1/4096 分），不改跨键量级。
fn calibrate_phrase_lm(collected: &mut Collected, freq: &HashMap<String, u32>) -> LmStats {
    let mut stats = LmStats {
        terms: freq.len() as u64,
        ..Default::default()
    };
    let prior_score = score_from_weight(PHRASE_PRIOR_WEIGHT);
    for map in collected.by_key.values_mut() {
        if !map.values().any(|e| e.phrase_lib) {
            continue;
        }
        let has_real = map.values().any(|e| !e.phrase_lib);
        let mut placeholders: Vec<(String, u32)> = map
            .iter()
            .filter(|(_, e)| e.phrase_lib)
            .map(|(text, _)| (text.clone(), freq.get(text).copied().unwrap_or(0)))
            .collect();
        placeholders.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.as_bytes().cmp(b.0.as_bytes()))
        });
        let mut demoted = false;
        let mut reordered = false;
        if has_real {
            // 只要同键组里有真实权重词（base / zime_extra 等），占位词一律降权到真实词之下：
            // 占位权重 100 只是“存在性”占位，不代表它比真实词更常用；否则就会出现
            // `nihaoma` 的占位「你好嘛」压过 base 真词「你好吗」这类“编出来的词排真词前”。
            // （此前仅在真实词有 jieba 词频记录时降权，遗留了「你好吗」f=0 未降权的口子。）
            // 即使占位分本来低于真实最高分（如 fuwuqi：服务器 500960 高于占位 100000，
            // 但占位词 副武器 仍会靠整词加成挤进首屏），也整体下沉到真实词之下。
            demoted = true;
        } else {
            // 纯占位组：>=2 个占位词且词频不全相同才按词频重排。
            if placeholders.len() < 2 {
                continue;
            }
            let top_freq = placeholders[0].1;
            if placeholders.iter().all(|p| p.1 == top_freq) {
                continue;
            }
            reordered = true;
        }
        let max_real = map
            .values()
            .filter(|e| !e.phrase_lib)
            .map(|e| e.score)
            .max();
        for (rank, (text, _)) in placeholders.iter().enumerate() {
            let tier = rank as i32 * PHRASE_LM_TIER_STEP;
            let new_score = if demoted {
                max_real
                    .unwrap_or(prior_score)
                    .saturating_sub(PHRASE_DEMOTE_GAP)
                    - PHRASE_LM_TIER_STEP
                    - tier
            } else {
                prior_score - tier
            }
            .max(0);
            if let Some(e) = map.get_mut(text) {
                e.score = new_score;
            }
        }
        stats.keys_calibrated += 1;
        if demoted {
            stats.demoted += placeholders.len() as u64;
        } else if reordered {
            stats.reordered += placeholders.len() as u64;
        }
    }
    stats
}

fn put_u16(b: &mut [u8], off: usize, v: u16) {
    b[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn put_u32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_u64(b: &mut [u8], off: usize, v: u64) {
    b[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

fn fnv_ids(ids: &[u16]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &id in ids {
        h ^= (id & 0xff) as u32;
        h = h.wrapping_mul(0x0100_0193);
        h ^= (id >> 8) as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// 词典键的规划记录（`encode_lex` 与简拼索引 `encode_abbrev` 共用）。
struct KeyPlan {
    ids: Vec<u16>,
    entry_start: u32,
    entry_len: u16,
}

const ABBREV_MAGIC: &[u8; 4] = b"ZABV";
const ABBREV_VERSION: u32 = 2;
const ABBREV_HEAD_LEN: usize = 32;
const ABBREV_KEY_REC_LEN: usize = 16;
const ABBREV_ENTRY_REC_LEN: usize = 12;
const ABBREV_OFF_FILTER_OFF: usize = 28;

/// 简拼索引（`abbrev.bin`，tag=6）：对词典每个键（规范音节序列）取每个音节全拼的
/// 首字母拼成全缩写码（如 `zhong guo` → `zg`），把该键下的全部词条挂到缩写码下。
/// 同缩写码内按 `(score 降序, 词文本字节序升序, lex_key_idx 升序)` 排序，查询端直接取前 N 条。
fn encode_abbrev(
    keys: &[KeyPlan],
    entries: &[(u32, i32)],
    words: &[(String, bool)],
    freq: Option<&HashMap<String, u32>>,
    phrase: Option<&HashSet<String>>,
) -> Result<Vec<u8>, String> {
    // 缩写码 → [(score, word_id, lex_key_idx)]
    let mut groups: BTreeMap<String, Vec<(i32, u32, u32)>> = BTreeMap::new();
    for (ki, k) in keys.iter().enumerate() {
        let mut code = String::with_capacity(k.ids.len());
        let mut ok = true;
        for &id in &k.ids {
            match engine_core::syllable_str(id) {
                Some(s) if !s.is_empty() => code.push(s.as_bytes()[0] as char),
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || code.is_empty() {
            continue;
        }
        let start = k.entry_start as usize;
        let end = start + k.entry_len as usize;
        if end > entries.len() {
            return Err(format!("词典键 {ki} 的条目范围越界"));
        }
        let list = groups.entry(code).or_default();
        for &(word_id, score) in entries[start..end].iter() {
            list.push((score, word_id, ki as u32));
        }
    }
    let n_keys = groups.len();
    let n_entries: usize = groups.values().map(|v| v.len()).sum();
    if n_keys > u32::MAX as usize || n_entries > u32::MAX as usize {
        return Err("简拼索引规模超出 u32".into());
    }
    for list in groups.values_mut() {
        list.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| {
                    words[a.1 as usize].0.as_bytes().cmp(words[b.1 as usize].0.as_bytes())
                })
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.1.cmp(&b.1))
        });
        // 简拼同码同分时（如「传男不传女」「传女不传男」同为 ext 占位 100）按词频先后；
        // 只对「同分运行段全是占位词（phrase_lib）且词频不同」的段做重排 + 极小分档（1 分/档），
        // 不碰 base / zime_extra 等真实词权重（与 calibrate_phrase_lm 的口径一致）。
        if let (Some(fq), Some(ph)) = (freq, phrase) {
            let mut i = 0usize;
            while i < list.len() {
                let base = list[i].0;
                let mut j = i + 1;
                while j < list.len() && list[j].0 == base {
                    j += 1;
                }
                if j - i > 1
                    && (i..j).all(|k| ph.contains(words[list[k].1 as usize].0.as_str()))
                {
                    list[i..j].sort_by(|a, b| {
                        let fa = fq.get(&words[a.1 as usize].0).copied().unwrap_or(0);
                        let fb = fq.get(&words[b.1 as usize].0).copied().unwrap_or(0);
                        fb.cmp(&fa).then_with(|| {
                            words[a.1 as usize].0.as_bytes().cmp(words[b.1 as usize].0.as_bytes())
                        })
                    });
                    let mut tier = 0i32;
                    let mut prev_f = u32::MAX;
                    for k in i..j {
                        let f = fq.get(&words[list[k].1 as usize].0).copied().unwrap_or(0);
                        if k > i && f != prev_f {
                            tier += 1;
                        }
                        prev_f = f;
                        list[k].0 = base - tier;
                    }
                }
                i = j;
            }
        }
    }
    let key_off = ABBREV_HEAD_LEN;
    let entry_off = key_off + n_keys * ABBREV_KEY_REC_LEN;
    let str_off = entry_off + n_entries * ABBREV_ENTRY_REC_LEN;
    let str_len: usize = groups.keys().map(|k| k.len()).sum();
    // v2：文件尾追加键布隆过滤器（位图长度由 n_keys 推导），未命中查询免去二分触页。
    let filter_bits = engine_core::abbrev::abbrev_filter_bits(n_keys);
    let filter_len = filter_bits / 8;
    let filter_off = str_off + str_len;
    let total = filter_off + filter_len;
    if total > u32::MAX as usize {
        return Err("简拼索引超过 4 GiB，不支持".into());
    }
    let mut buf = vec![0u8; total];
    buf[0..4].copy_from_slice(ABBREV_MAGIC);
    put_u32(&mut buf, 4, ABBREV_VERSION);
    put_u32(&mut buf, 8, n_keys as u32);
    put_u32(&mut buf, 12, n_entries as u32);
    put_u32(&mut buf, 16, key_off as u32);
    put_u32(&mut buf, 20, entry_off as u32);
    put_u32(&mut buf, 24, str_off as u32);
    put_u32(&mut buf, ABBREV_OFF_FILTER_OFF, filter_off as u32);
    let mut entry_cursor = 0usize;
    let mut str_cursor = str_off;
    for (i, (code, list)) in groups.iter().enumerate() {
        if code.len() > u16::MAX as usize {
            return Err(format!("简拼键过长：{}", code.len()));
        }
        let rec = key_off + i * ABBREV_KEY_REC_LEN;
        put_u32(&mut buf, rec, str_cursor as u32);
        put_u16(&mut buf, rec + 4, code.len() as u16);
        put_u32(&mut buf, rec + 8, entry_cursor as u32);
        put_u32(&mut buf, rec + 12, list.len() as u32);
        buf[str_cursor..str_cursor + code.len()].copy_from_slice(code.as_bytes());
        str_cursor += code.len();
        for &(score, word_id, key_idx) in list.iter() {
            let er = entry_off + entry_cursor * ABBREV_ENTRY_REC_LEN;
            put_u32(&mut buf, er, word_id);
            put_u32(&mut buf, er + 4, score as u32);
            put_u32(&mut buf, er + 8, key_idx);
            entry_cursor += 1;
        }
    }
    let fmask = filter_bits - 1;
    for code in groups.keys() {
        let step = (engine_core::abbrev::abbrev_key_step(code) as usize) & fmask;
        let mut pos = (engine_core::abbrev::abbrev_key_hash(code) as usize) & fmask;
        for _ in 0..engine_core::abbrev::ABBREV_FILTER_K {
            buf[filter_off + (pos >> 3)] |= 1u8 << (pos & 7);
            pos = (pos + step) & fmask;
        }
    }
    Ok(buf)
}

fn encode_lex(
    collected: &Collected,
    freq: Option<&HashMap<String, u32>>,
    phrase: Option<&std::collections::HashSet<String>>,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let key_count = collected.by_key.len();
    if key_count > (u32::MAX as usize) - 1 {
        return Err("键数超出 u32".into());
    }
    // 1) 分配键序号（BTreeMap 已按 ids 字典序）与条目表
    let mut keys: Vec<KeyPlan> = Vec::with_capacity(key_count);
    // 条目：(word_id, score)；词条文本先收集
    let mut entries: Vec<(u32, i32)> = Vec::new();
    let mut words: Vec<(String, bool)> = Vec::new();
    let mut word_map: HashMap<String, u32> = HashMap::new();
    let mut total_entries: usize = 0;
    for (ids, words_map) in &collected.by_key {
        // 同键内：分数降序 → 文本字节序升序（确定性）
        let mut list: Vec<(&String, i32)> = words_map.iter().map(|(t, e)| (t, e.score)).collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.as_bytes().cmp(b.0.as_bytes())));
        if list.len() > u16::MAX as usize {
            return Err(format!("同一个键下词条过多（{}）", list.len()));
        }
        let entry_start = total_entries as u32;
        for (text, score) in list {
            let word_id = match word_map.get(text) {
                Some(&id) => id,
                None => {
                    let id = words.len() as u32;
                    let single = text.chars().count() == 1;
                    words.push((text.clone(), single));
                    word_map.insert(text.clone(), id);
                    id
                }
            };
            entries.push((word_id, score));
            total_entries += 1;
        }
        keys.push(KeyPlan {
            ids: ids.clone(),
            entry_start,
            entry_len: (total_entries - entry_start as usize) as u16,
        });
    }
    let entry_count = entries.len() as u32;
    let word_count = words.len() as u32;
    if words.len() > LEX_MAX_WORDS {
        return Err("词文本数超出条目位域上限（22 位 word_id）".into());
    }

    // 2) 字符串池与键区
    let mut str_pool: Vec<u8> = Vec::new();
    let mut word_recs: Vec<(u32, u16, u8)> = Vec::with_capacity(words.len());
    for (text, single) in &words {
        let off = str_pool.len() as u32;
        str_pool.extend_from_slice(text.as_bytes());
        word_recs.push((
            off,
            text.len() as u16,
            if *single { LEX_WORD_SINGLE_FLAG } else { 0 },
        ));
    }
    let mut key_arena: Vec<u8> = Vec::new();
    let mut key_recs: Vec<(u32, u16, u32, u16)> = Vec::with_capacity(keys.len());
    for k in &keys {
        let koff = key_arena.len() as u32;
        for &id in &k.ids {
            key_arena.extend_from_slice(&id.to_le_bytes());
        }
        key_recs.push((koff, k.ids.len() as u16, k.entry_start, k.entry_len));
    }

    // 3) 桶：开放寻址，槽 4 字节，桶值 = key_idx + 1（低 21 位，0 为空）+ 11 位哈希标签；
    //    桶数 ≈ 4/3× 键数（负载 ≤ 0.75）。11 位标签把误配率压到 1/2048，收紧桶数后探测链
    //    仍几乎不触达键记录/键区，同时桶表总页数和驻留页同步减少。
    if key_count > LEX_MAX_KEYS_PER_SLOT {
        return Err(format!("键数 {key_count} 超出桶槽 21 位索引上限"));
    }
    if key_arena.len() > LEX_KEY_MAX_ARENA_BYTES
        || entries.len() > LEX_KEY_MAX_ENTRIES
        || key_recs.len() != key_count
    {
        return Err("词典规模超出紧凑记录位域上限".into());
    }
    let bucket_count: usize = (((key_count as u64) * 4 + 2) / 3).max(8) as usize;
    if bucket_count > (u32::MAX as usize) / LEX_BUCKET_SLOT_LEN {
        return Err("桶数超出 u32".into());
    }
    let mut buckets: Vec<u32> = vec![0; bucket_count];
    for (ki, k) in keys.iter().enumerate() {
        let h = fnv_ids(&k.ids);
        let mut slot = (h as usize) % bucket_count;
        while buckets[slot] != 0 {
            slot += 1;
            if slot == bucket_count {
                slot = 0;
            }
        }
        let tag =
            ((h >> LEX_BUCKET_TAG_SHIFT) & LEX_BUCKET_TAG_MASK) << LEX_BUCKET_TAG_SHIFT;
        buckets[slot] = ((ki as u32) + 1) | tag;
    }

    // 4) 布局
    let buckets_off = LEX_HEADER_LEN;
    let keys_off = buckets_off + bucket_count * LEX_BUCKET_SLOT_LEN;
    let entries_off = keys_off + key_recs.len() * LEX_KEY_REC_LEN;
    let words_off = entries_off + entries.len() * LEX_ENTRY_LEN;
    let str_off = words_off + word_recs.len() * LEX_WORD_REC_LEN;
    let key_arena_off = str_off + str_pool.len();
    // 键布隆过滤器（追加于文件末尾）：位图长度取 2 的幂，每键 ≥ 4 bit（满词库 2^23 bit =
    // 1 MiB，实际 4.79 bit/键，误判率 ≈10%）；k=3 位探测（该负载下最优）。过滤器对 13 万+
    // 查询的未命中以少量误判换取常驻页减半（2 MiB → 1 MiB）；误判仅多一次桶探测（11 位标签
    // 过滤后不触达键记录/键区）。
    let mut filter_bits: u64 = 1 << 16;
    while filter_bits < (key_count as u64).saturating_mul(4) {
        filter_bits = filter_bits
            .checked_mul(2)
            .ok_or_else(|| "过滤器规模溢出".to_string())?;
    }
    let filter_len = (filter_bits / 8) as usize;
    let filter_k: u32 = 3;
    let filter_mask = (filter_bits - 1) as usize;
    let mut filter = vec![0u8; filter_len];
    for k in &keys {
        let h1 = lex_hash_ids(&k.ids);
        let step = (lex_bloom_step(&k.ids) as usize) & filter_mask;
        let mut pos = (h1 as usize) & filter_mask;
        for _ in 0..filter_k {
            filter[pos >> 3] |= 1u8 << (pos & 7);
            pos = (pos + step) & filter_mask;
        }
    }
    let filter_off = key_arena_off + key_arena.len();
    let total = filter_off + filter_len;
    if total > u32::MAX as usize {
        return Err("产物超过 4 GiB，v1 不支持".into());
    }

    let mut buf = vec![0u8; total];
    buf[0..4].copy_from_slice(LEX_MAGIC);
    put_u32(&mut buf, lex_offsets::VERSION, LEX_VERSION);
    put_u32(&mut buf, lex_offsets::FLAGS, 0);
    put_u32(&mut buf, lex_offsets::ENTRY_COUNT, entry_count);
    put_u32(&mut buf, lex_offsets::KEY_COUNT, key_count as u32);
    put_u32(&mut buf, lex_offsets::WORD_COUNT, word_count);
    put_u32(&mut buf, lex_offsets::BUCKET_COUNT, bucket_count as u32);
    put_u64(&mut buf, lex_offsets::BUCKETS_OFF, buckets_off as u64);
    put_u64(&mut buf, lex_offsets::KEYS_OFF, keys_off as u64);
    put_u64(&mut buf, lex_offsets::ENTRIES_OFF, entries_off as u64);
    put_u64(&mut buf, lex_offsets::WORDS_OFF, words_off as u64);
    put_u64(&mut buf, lex_offsets::STR_OFF, str_off as u64);
    put_u64(&mut buf, lex_offsets::STR_LEN, str_pool.len() as u64);
    put_u64(&mut buf, lex_offsets::KEY_ARENA_OFF, key_arena_off as u64);
    put_u64(&mut buf, lex_offsets::KEY_ARENA_LEN, key_arena.len() as u64);
    put_u64(&mut buf, lex_offsets::FILTER_OFF, filter_off as u64);
    put_u64(&mut buf, lex_offsets::FILTER_LEN, filter_len as u64);
    put_u32(&mut buf, lex_offsets::FILTER_K, filter_k);

    for (i, v) in buckets.iter().enumerate() {
        put_u32(&mut buf, buckets_off + i * LEX_BUCKET_SLOT_LEN, *v);
    }
    for (i, (koff, klen, es, el)) in key_recs.iter().enumerate() {
        if (*koff as usize) % 2 != 0
            || *klen as usize > LEX_KEY_MAX_LEN
            || *el as usize > LEX_KEY_MAX_ENTRY_LEN
        {
            return Err("键记录超出紧凑位域上限（音节数/条目数/键区偏移）".into());
        }
        let rec = keys_off + i * LEX_KEY_REC_LEN;
        let w: u64 = (((*koff as u64) / 2) & 0x01FF_FFFF)
            | (((*es as u64) & 0x003F_FFFF) << 25)
            | (((*el as u64) & 0xFF) << 47)
            | (((*klen as u64) & 0x3F) << 55);
        put_u64(&mut buf, rec, w);
    }
    for (i, (word_id, score)) in entries.iter().enumerate() {
        if *score < 0 || (*score as u32) > LEX_MAX_ENTRY_SCORE {
            return Err(format!("词条分值 {score} 超出紧凑条目位域范围（0..={LEX_MAX_ENTRY_SCORE}）"));
        }
        if (*word_id as usize) >= LEX_MAX_WORDS {
            return Err("词条 word_id 超出紧凑条目位域上限".into());
        }
        let rec = entries_off + i * LEX_ENTRY_LEN;
        let v: u64 = ((*word_id as u64) & LEX_ENTRY_WORD_ID_MASK)
            | (((*score as u64) & 0x3_FFFF) << 22);
        buf[rec..rec + LEX_ENTRY_LEN].copy_from_slice(&v.to_le_bytes()[..LEX_ENTRY_LEN]);
    }
    for (i, (off, len, flags)) in word_recs.iter().enumerate() {
        if *len as usize > LEX_WORD_MAX_TEXT_BYTES {
            return Err("词文本超出 255 字节上限".into());
        }
        let rec = words_off + i * LEX_WORD_REC_LEN;
        put_u32(&mut buf, rec, *off);
        buf[rec + 4] = *len as u8;
        buf[rec + 5] = *flags;
    }
    buf[str_off..str_off + str_pool.len()].copy_from_slice(&str_pool);
    buf[key_arena_off..key_arena_off + key_arena.len()].copy_from_slice(&key_arena);
    buf[filter_off..filter_off + filter_len].copy_from_slice(&filter);
    // 简拼索引（tag=6）复用同一份词条与键规划，随词典产物一起产出
    let abbrev = encode_abbrev(&keys, &entries, &words, freq, phrase)?;
    Ok((buf, abbrev))
}

// ---------------------------------------------------------------------------
// 标点表（punct.bin，tag=1）：解析 default.yaml 的 punctuator 两表
// ---------------------------------------------------------------------------

/// 一个标点表条目：键（单字符）、是否成对（pair）、候选列表（首候选为主输出）。
#[derive(Debug, PartialEq)]
struct PunctEntry {
    key: String,
    pair: bool,
    cands: Vec<String>,
}

/// 剥掉 YAML 行尾注释（引号外的 `#`；`#` 前须为空白或行首）。
fn strip_yaml_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if in_single {
            if c == b'\'' {
                if b.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
        } else if in_double {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_double = false;
            }
        } else if c == b'\'' {
            in_single = true;
        } else if c == b'"' {
            in_double = true;
        } else if c == b'#'
            && (i == 0 || b[i - 1] == b' ' || b[i - 1] == b'\t')
        {
            return &line[..i];
        }
        i += 1;
    }
    line
}

/// 解析 YAML 字符串标量（单引号含 `''` 转义、双引号常见转义、裸值）。
fn unquote_yaml(s: &str) -> Result<String, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("标点值为空".to_string());
    }
    if let Some(rest) = t.strip_prefix('\'') {
        let inner = rest
            .strip_suffix('\'')
            .ok_or_else(|| format!("单引号未闭合：{t}"))?;
        // `''` → `'`；其余单引号必须成对（单引号串内不可能出现落单引号）
        let mut out = String::with_capacity(inner.len());
        let mut it = inner.chars().peekable();
        while let Some(c) = it.next() {
            if c == '\'' {
                if it.peek() == Some(&'\'') {
                    out.push('\'');
                    it.next();
                } else {
                    return Err(format!("单引号未转义：{t}"));
                }
            } else {
                out.push(c);
            }
        }
        return Ok(out);
    }
    if let Some(rest) = t.strip_prefix('"') {
        let inner = rest
            .strip_suffix('"')
            .ok_or_else(|| format!("双引号未闭合：{t}"))?;
        let mut out = String::with_capacity(inner.len());
        let mut it = inner.chars();
        while let Some(c) = it.next() {
            if c == '\\' {
                match it.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => return Err(format!("双引号转义不完整：{t}")),
                }
            } else {
                out.push(c);
            }
        }
        return Ok(out);
    }
    Ok(t.to_string())
}

/// 拆 `键 : 值`（键可被单引号包裹，如 `''''` 表示 `'`、`'\'` 表示 `\`）。
fn split_yaml_pair(s: &str) -> Option<(String, &str)> {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('\'') {
        let bytes = rest.as_bytes();
        let mut i = 0usize;
        let mut out = String::new();
        while i < bytes.len() {
            if bytes[i] == b'\'' {
                if bytes.get(i + 1) == Some(&b'\'') {
                    out.push('\'');
                    i += 2;
                    continue;
                }
                let after = rest[i + 1..].trim_start();
                let value = after.strip_prefix(':')?.trim_start();
                return Some((out, value));
            }
            let ch = rest[i..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
        None
    } else {
        let idx = s.find(':')?;
        Some((s[..idx].trim().to_string(), s[idx + 1..].trim_start()))
    }
}

/// 按顶层逗号拆分（忽略单/双引号与方括号内的逗号）。
fn split_top_level(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if in_single {
            if c == b'\'' {
                if b.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
        } else if in_double {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_double = false;
            }
        } else {
            match c {
                b'\'' => in_single = true,
                b'"' => in_double = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth -= 1,
                b',' if depth == 0 => {
                    parts.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    parts.push(&s[start..]);
    parts
}

/// 解析标点值：`{ commit: X }`、`{ pair: [ 'L', 'R' ] }`、`[ a, b, ... ]` 或裸值。
/// 返回 (候选列表, 是否 pair)。
fn parse_punct_value(raw: &str) -> Result<(Vec<String>, bool), String> {
    let v = raw.trim();
    if let Some(inner) = v.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
        let inner = inner.trim();
        let idx = inner
            .find(':')
            .ok_or_else(|| format!("映射缺少值：{v}"))?;
        let k = inner[..idx].trim();
        let val = inner[idx + 1..].trim();
        return match k {
            "commit" => Ok((vec![unquote_yaml(val)?], false)),
            "pair" => {
                let items = parse_yaml_list(val)?;
                if items.len() != 2 {
                    return Err(format!("pair 需要恰好两个候选：{v}"));
                }
                Ok((items, true))
            }
            other => Err(format!("未知映射键 {other}：{v}")),
        };
    }
    if v.starts_with('[') {
        return Ok((parse_yaml_list(v)?, false));
    }
    Ok((vec![unquote_yaml(v)?], false))
}

fn parse_yaml_list(v: &str) -> Result<Vec<String>, String> {
    let inner = v
        .trim()
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .ok_or_else(|| format!("列表未闭合：{v}"))?;
    let mut out = Vec::new();
    for part in split_top_level(inner) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        out.push(unquote_yaml(p)?);
    }
    Ok(out)
}

/// 解析 `default.yaml` 的 `punctuator:` 两表。源文件不存在时返回 Ok(None)（不产出标点扩展）。
fn parse_default_punctuator(source: &Path) -> Result<Option<(Vec<PunctEntry>, Vec<PunctEntry>)>, String> {
    let path = source.join("default.yaml");
    if !path.is_file() {
        return Ok(None);
    }
    let text =
        fs::read_to_string(&path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
    let (full, half) = parse_default_text(&text, &path.display().to_string())?;
    if full.is_empty() && half.is_empty() {
        return Ok(None);
    }
    Ok(Some((full, half)))
}

#[derive(Clone, Copy)]
enum PunctSec {
    Out,
    Punct,
    Full,
    Half,
}

fn parse_default_text(
    text: &str,
    origin: &str,
) -> Result<(Vec<PunctEntry>, Vec<PunctEntry>), String> {
    let mut full: Vec<PunctEntry> = Vec::new();
    let mut half: Vec<PunctEntry> = Vec::new();
    let mut sec = PunctSec::Out;
    for (lineno, raw) in text.lines().enumerate() {
        let line = strip_yaml_comment(raw);
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let trimmed = line.trim();
        if indent == 0 {
            sec = if trimmed == "punctuator:" {
                PunctSec::Punct
            } else {
                PunctSec::Out
            };
            continue;
        }
        let is_full = trimmed.starts_with("full_shape:");
        let is_half = trimmed.starts_with("half_shape:");
        match sec {
            PunctSec::Out => {}
            PunctSec::Punct => {
                if indent <= 2 {
                    if is_full {
                        full.clear();
                        sec = PunctSec::Full;
                    } else if is_half {
                        half.clear();
                        sec = PunctSec::Half;
                    }
                    // 其它子键（digit_separators 等）忽略，保持在 Punct 段
                }
            }
            PunctSec::Full | PunctSec::Half => {
                if indent <= 2 {
                    // 回到子段层级（切换到 half_shape 或别的键）
                    sec = PunctSec::Punct;
                    if is_full {
                        full.clear();
                        sec = PunctSec::Full;
                    } else if is_half {
                        half.clear();
                        sec = PunctSec::Half;
                    }
                    continue;
                }
                let (key, val) =
                    split_yaml_pair(trimmed).ok_or_else(|| {
                        format!("{origin}:{} 无法解析标点条目：{trimmed}", lineno + 1)
                    })?;
                if key.chars().count() != 1 {
                    return Err(format!(
                        "{origin}:{} 标点键不是单字符：{key:?}",
                        lineno + 1
                    ));
                }
                let (cands, pair) = parse_punct_value(val)
                    .map_err(|e| format!("{origin}:{} {e}", lineno + 1))?;
                if cands.is_empty() || cands.len() > 255 {
                    return Err(format!(
                        "{origin}:{} 候选数非法（{}）：{key:?}",
                        lineno + 1,
                        cands.len()
                    ));
                }
                let entry = PunctEntry { key, pair, cands };
                match sec {
                    PunctSec::Full => full.push(entry),
                    PunctSec::Half => half.push(entry),
                    _ => {}
                }
            }
        }
    }
    Ok((full, half))
}

/// 编码 `punct.bin`（`ZPNC` + version 1 + full_shape 表 + half_shape 表，小端）。
fn encode_punct(full: &[PunctEntry], half: &[PunctEntry]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"ZPNC");
    v.extend_from_slice(&1u32.to_le_bytes());
    for table in [full, half] {
        v.extend_from_slice(&(table.len() as u32).to_le_bytes());
        for e in table {
            v.extend_from_slice(&(e.key.len() as u16).to_le_bytes());
            v.extend_from_slice(e.key.as_bytes());
            v.push(if e.pair { 1 } else { 0 });
            v.push(e.cands.len() as u8);
            for c in &e.cands {
                v.extend_from_slice(&(c.len() as u16).to_le_bytes());
                v.extend_from_slice(c.as_bytes());
            }
        }
    }
    v
}

// ---------------------------------------------------------------------------
// 符号 / Emoji / v 面板数据（P2 C10）
// ---------------------------------------------------------------------------

/// 精确符号码组（`symbols.tsv` 一行）：符号码 + 候选文本（表内顺序即候选顺序）。
#[derive(Debug, PartialEq)]
struct SymGroup {
    code: String,
    items: Vec<String>,
}

/// v 面板分类（`symbols_v.yaml`）：分类代码、标题、符号条目。
#[derive(Debug, PartialEq)]
struct SymCategoryOut {
    key: String,
    title: String,
    items: Vec<String>,
}

/// 定位引擎资产目录（`engine/assets`）：显式 `--assets` > 环境变量 `ZIME_ENGINE_ASSETS`
/// > 源码树（编译期路径）> 当前目录 `assets`。
fn resolve_assets(arg: Option<&Path>) -> Option<PathBuf> {
    if let Some(a) = arg {
        if a.is_dir() {
            return Some(a.to_path_buf());
        }
    }
    if let Ok(a) = std::env::var("ZIME_ENGINE_ASSETS") {
        let p = PathBuf::from(a);
        if p.is_dir() {
            return Some(p);
        }
    }
    let builtin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    if builtin.is_dir() {
        return Some(builtin);
    }
    let cwd = PathBuf::from("assets");
    if cwd.is_dir() {
        return Some(cwd);
    }
    None
}

/// 解析 `symbols.tsv`：`#` 注释与空行跳过；每行 `code<TAB>候选1<TAB>候选2...`。
fn parse_symbols_tsv(text: &str) -> Result<Vec<SymGroup>, String> {
    let mut out: Vec<SymGroup> = Vec::new();
    let mut seen: HashMap<String, ()> = HashMap::new();
    for (idx, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let mut parts = line.split('\t');
        let code = parts.next().unwrap_or("").trim();
        if code.is_empty() {
            return Err(format!("symbols.tsv 第 {} 行缺少符号码", idx + 1));
        }
        if seen.insert(code.to_string(), ()).is_some() {
            return Err(format!("symbols.tsv 第 {} 行符号码重复：{code}", idx + 1));
        }
        let items: Vec<String> = parts
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if items.is_empty() {
            return Err(format!("symbols.tsv 第 {} 行没有候选：{code}", idx + 1));
        }
        out.push(SymGroup {
            code: code.to_string(),
            items,
        });
    }
    Ok(out)
}

/// YAML 列表项去外层单/双引号（`'V 友'` → `V 友`、`"x"` → `x`）。
fn unquote_item(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() >= 2 {
        let (a, z) = (b[0], b[b.len() - 1]);
        if (a == b'\'' && z == b'\'') || (a == b'"' && z == b'"') {
            return &s[1..s.len() - 1];
        }
    }
    s
}

/// 解析方括号内的顶层逗号分隔列表（去引号、去空项）。
fn parse_yaml_item_list(inner: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in inner.split(',') {
        let s = unquote_item(part.trim());
        if s.trim().is_empty() {
            continue;
        }
        out.push(s.to_string());
    }
    out
}

/// 解析 `symbols_v.yaml` 的分类行（`  'key': ...`），返回分类代码与冒号后的原始值。
fn parse_symbols_v_line(line: &str) -> Option<(String, &str)> {
    let rest = line.strip_prefix("  '")?;
    let endq = rest.find('\'')?;
    let key = &rest[..endq];
    let after = rest[endq + 1..].trim_start();
    let val = after.strip_prefix(':')?.trim_start();
    Some((key.to_string(), val))
}

/// 解析 `vhelp`/`vlist` 条目：`vfh(符号)` → (`vfh`, `符号`)。
fn parse_help_entry(s: &str) -> Option<(String, String)> {
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    if close <= open {
        return None;
    }
    let pat = s[..open].trim();
    let title = s[open + 1..close].trim();
    if pat.is_empty() || title.is_empty() {
        return None;
    }
    Some((pat.to_string(), title.to_string()))
}

/// 索引模式是否命中分类代码：精确匹配，或范围写法（`va-Z` 单字母变体、`v0-9` 数字变体）。
fn help_pattern_matches(pat: &str, key: &str) -> bool {
    if pat == key {
        return true;
    }
    let Some((lo_part, hi)) = pat.rsplit_once('-') else {
        return false;
    };
    if hi.chars().count() != 1 {
        return false;
    }
    let hi_ch = hi.chars().next().unwrap();
    let mut lo_iter = lo_part.chars();
    let Some(lo_ch) = lo_iter.next_back() else {
        return false;
    };
    let prefix: String = lo_iter.collect();
    let Some(rest) = key.strip_prefix(&prefix) else {
        return false;
    };
    // 范围只覆盖单字符尾段（va..vz / vA..vZ / v0..v9）
    let rest_chars: Vec<char> = rest.chars().collect();
    if rest_chars.len() != 1 {
        return false;
    }
    let k = rest_chars[0];
    if lo_ch.is_ascii_alphabetic() && hi_ch.is_ascii_alphabetic() {
        // a-Z / A-z 这类跨大小写写法视为全部 ASCII 字母
        if (lo_ch == 'a' && hi_ch == 'Z') || (lo_ch == 'A' && hi_ch == 'z') {
            k.is_ascii_alphabetic()
        } else {
            k.is_ascii_alphabetic() && lo_ch <= k && k <= hi_ch
        }
    } else if lo_ch.is_ascii_digit() && hi_ch.is_ascii_digit() {
        k.is_ascii_digit() && lo_ch <= k && k <= hi_ch
    } else {
        false
    }
}

/// 解析 `symbols_v.yaml` → v 面板分类表（保持文件内分类顺序；标题取自 `vhelp` 索引）。
fn parse_symbols_v(text: &str) -> Result<Vec<SymCategoryOut>, String> {
    let mut raw: Vec<(String, Vec<String>)> = Vec::new();
    let mut help: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = strip_yaml_comment(line.trim_end_matches('\r'));
        let Some((key, val)) = parse_symbols_v_line(line) else {
            continue;
        };
        let val = val.trim();
        let Some(inner) = val.strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
            return Err(format!("symbols_v.yaml 分类 {key} 的值不是单行方括号列表"));
        };
        let items = parse_yaml_item_list(inner);
        if key == "vhelp" || key == "vlist" {
            if help.is_empty() {
                help = items;
            }
            continue;
        }
        raw.push((key, items));
    }
    let index: Vec<(String, String)> = help.iter().filter_map(|s| parse_help_entry(s)).collect();
    let mut out = Vec::with_capacity(raw.len());
    for (key, items) in raw {
        let title = index
            .iter()
            .find(|(pat, _)| help_pattern_matches(pat, &key))
            .map(|(_, t)| t.clone())
            .unwrap_or_else(|| key.clone());
        out.push(SymCategoryOut { key, title, items });
    }
    Ok(out)
}

/// 写 `u16` 字节长度的 UTF-8 字符串（与 `engine-core::symbols` 读取端一致）。
fn push_str16(out: &mut Vec<u8>, s: &str, what: &str) -> Result<(), String> {
    let b = s.as_bytes();
    if b.len() > u16::MAX as usize {
        return Err(format!("{what} 过长（{} 字节，上限 65535）", b.len()));
    }
    out.extend_from_slice(&(b.len() as u16).to_le_bytes());
    out.extend_from_slice(b);
    Ok(())
}

fn push_count16(out: &mut Vec<u8>, n: usize, what: &str) -> Result<(), String> {
    if n > u16::MAX as usize {
        return Err(format!("{what} 条目过多（{n}，上限 65535）"));
    }
    out.extend_from_slice(&(n as u16).to_le_bytes());
    Ok(())
}

/// 编码 `symbols.bin`：`ZSYM` + u32 ver(1) + u32 组数 + 组（code、u16 候选数、候选串…）
/// + u32 分类数 + 分类（key、title、u16 条目数、条目串…）。
fn encode_symbols(groups: &[SymGroup], cats: &[SymCategoryOut]) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    v.extend_from_slice(&engine_core::symbols::SYMBOLS_MAGIC);
    v.extend_from_slice(&engine_core::symbols::SYMBOLS_VERSION.to_le_bytes());
    v.extend_from_slice(&(groups.len() as u32).to_le_bytes());
    for g in groups {
        push_str16(&mut v, &g.code, "符号码")?;
        push_count16(&mut v, g.items.len(), &format!("符号组 {}", g.code))?;
        for it in &g.items {
            push_str16(&mut v, it, "符号候选")?;
        }
    }
    v.extend_from_slice(&(cats.len() as u32).to_le_bytes());
    for c in cats {
        push_str16(&mut v, &c.key, "v 面板分类代码")?;
        push_str16(&mut v, &c.title, "v 面板分类标题")?;
        push_count16(&mut v, c.items.len(), &format!("v 面板分类 {}", c.key))?;
        for it in &c.items {
            push_str16(&mut v, it, "v 面板符号")?;
        }
    }
    Ok(v)
}

/// 解析 `opencc/emoji.txt`：`词<TAB>词 emoji`；重复键以后者为准，输出按词字节序稳定排序。
fn parse_emoji_txt(text: &str) -> Vec<(String, String)> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('\t') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() || v.is_empty() {
            continue;
        }
        map.insert(k.to_string(), v.to_string());
    }
    map.into_iter().collect()
}

/// 编码 `emoji.bin`：`ZEMJ` + u32 ver(2) + u32 条数 + 条数 × u32 记录偏移（升序）
/// + 记录（词、附加文本）。偏移表支持查询端在 mmap 字节上直接二分（零堆分配）；
/// 调用方保证 `rows` 按词 UTF-8 字节序升序（`parse_emoji_txt` 用 `BTreeMap`）。
fn encode_emoji(rows: &[(String, String)]) -> Result<Vec<u8>, String> {
    let count = rows.len();
    let header = 12usize;
    let table_len = count
        .checked_mul(4)
        .ok_or_else(|| "Emoji 词条数溢出".to_string())?;
    let base = header
        .checked_add(table_len)
        .ok_or_else(|| "Emoji 偏移表超大".to_string())?;
    let mut recs = Vec::new();
    let mut offs = Vec::with_capacity(table_len);
    for (k, t) in rows {
        let off = base
            .checked_add(recs.len())
            .ok_or_else(|| "Emoji 记录区溢出".to_string())?;
        let off_u32 = u32::try_from(off).map_err(|_| "Emoji 记录偏移超出 u32".to_string())?;
        offs.extend_from_slice(&off_u32.to_le_bytes());
        push_str16(&mut recs, k, "Emoji 词条")?;
        push_str16(&mut recs, t, "Emoji 附加文本")?;
    }
    let mut v = Vec::with_capacity(base + recs.len());
    v.extend_from_slice(&engine_core::symbols::EMOJI_MAGIC);
    v.extend_from_slice(&engine_core::symbols::EMOJI_VERSION.to_le_bytes());
    v.extend_from_slice(&(count as u32).to_le_bytes());
    v.extend_from_slice(&offs);
    v.extend_from_slice(&recs);
    Ok(v)
}

/// 英文词表条目（`en.dict.yaml` / `en_ext.dict.yaml` 合并后；key 小写、text 原样保留大小写）。
#[derive(Debug, PartialEq)]
struct EngEntryOut {
    key: String,
    text: String,
    weight: u32,
}

/// 解析英文词典 yaml：`...` 之后每行 `词<TAB>码[<TAB>权重]`。
/// 码必须是非空全 ASCII 字母（引擎 raw 只能输入字母与 `'`，带符号/数字的码永远匹配不到，编译期丢弃）；
/// 同一（小写码, 词）取最大权重；无权重列按 1。结果累加进 `out[(key, text)] = weight`。
fn parse_en_dict_text(text: &str, out: &mut BTreeMap<(String, String), u32>) {
    let mut header = true;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if header {
            if line.trim() == "..." {
                header = false;
            }
            continue;
        }
        let s = line.trim_end();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let mut cols = s.split('\t');
        let (Some(word), Some(code)) = (cols.next(), cols.next()) else {
            continue;
        };
        let weight = cols
            .next()
            .and_then(|w| w.trim().parse::<u32>().ok())
            .unwrap_or(1)
            .max(1);
        if word.is_empty() || code.is_empty() || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
            continue;
        }
        let key = code.to_ascii_lowercase();
        let e = out.entry((key, word.to_string())).or_insert(0);
        if weight > *e {
            *e = weight;
        }
    }
}

/// 解析中英混输表 `cn_en*.txt`：注释头之后每行 `词<TAB>码`；码统一小写（引擎 raw 全小写），
/// 同（码, 词）去重；输出按（码字节序, 词字节序）稳定排序。
fn parse_cn_en_text(text: &str) -> Vec<(String, String)> {
    let mut set: BTreeSet<(String, String)> = BTreeSet::new();
    let mut started = false;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if !started {
            if line.contains("此行之后不能写注释")
                || line.starts_with('#')
                || line.trim().is_empty()
            {
                continue;
            }
            started = true;
        }
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((word, code)) = line.split_once('\t') else {
            continue;
        };
        let (word, code) = (word.trim(), code.trim());
        if word.is_empty() || code.is_empty() {
            continue;
        }
        set.insert((code.to_ascii_lowercase(), word.to_string()));
    }
    set.into_iter().collect()
}

/// 编码 `english.bin`（P2 C9，扩展 tag=4）：
/// `ZENG` + u32 ver + u32 n_eng + u32 eng_rec_off + u32 eng_str_off + u32 n_sections
/// + sections × 16B `{u8 codec_tag, 3B 保留, u32 n, u32 rec_off, u32 str_off}`
/// + 记录区（英文在前、随后按 sections 顺序；每条 16B：`u32 key_off, u32 text_off, u32 weight,
///   u16 key_len, u16 text_len`，偏移为文件内绝对字节偏移，小端）
/// + 字符串区（各节 key/text 按记录顺序连续存放）。
fn encode_english(
    eng: &[EngEntryOut],
    mix: &[(u8, Vec<(String, String)>)],
) -> Result<Vec<u8>, String> {
    const HEAD: usize = 24;
    const SEC: usize = 16;
    const REC: usize = 16;
    let m = mix.len();
    if m > 16 {
        return Err(format!("混输 section 过多（{m}，上限 16）"));
    }
    let head_len = HEAD + m * SEC;
    let mut rec_offs: Vec<usize> = Vec::with_capacity(1 + m);
    let mut cur = head_len;
    rec_offs.push(cur);
    cur += eng.len() * REC;
    for (_, rows) in mix {
        rec_offs.push(cur);
        cur += rows.len() * REC;
    }
    let mut str_offs: Vec<usize> = Vec::with_capacity(1 + m);
    let mut scur = cur;
    str_offs.push(scur);
    for e in eng {
        scur += e.key.len() + e.text.len();
    }
    for (_, rows) in mix {
        str_offs.push(scur);
        for (k, t) in rows {
            scur += k.len() + t.len();
        }
    }
    if scur > u32::MAX as usize {
        return Err("english.bin 超过 4GB 偏移上限".into());
    }
    let mut out: Vec<u8> = Vec::with_capacity(scur);
    out.extend_from_slice(engine_core::english::ENGLISH_MAGIC);
    out.extend_from_slice(&engine_core::english::ENGLISH_VERSION.to_le_bytes());
    out.extend_from_slice(&(eng.len() as u32).to_le_bytes());
    out.extend_from_slice(&(rec_offs[0] as u32).to_le_bytes());
    out.extend_from_slice(&(str_offs[0] as u32).to_le_bytes());
    out.extend_from_slice(&(m as u32).to_le_bytes());
    for (i, (tag, rows)) in mix.iter().enumerate() {
        out.push(*tag);
        out.extend_from_slice(&[0, 0, 0]);
        out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        out.extend_from_slice(&(rec_offs[i + 1] as u32).to_le_bytes());
        out.extend_from_slice(&(str_offs[i + 1] as u32).to_le_bytes());
    }
    // 英文记录
    let mut kcur = str_offs[0] as u32;
    for e in eng {
        if e.key.len() > u16::MAX as usize || e.text.len() > u16::MAX as usize {
            return Err(format!("英文条目过长（{} → {}）", e.key, e.text));
        }
        let ko = kcur;
        kcur += e.key.len() as u32;
        let to = kcur;
        kcur += e.text.len() as u32;
        out.extend_from_slice(&ko.to_le_bytes());
        out.extend_from_slice(&to.to_le_bytes());
        out.extend_from_slice(&e.weight.to_le_bytes());
        out.extend_from_slice(&(e.key.len() as u16).to_le_bytes());
        out.extend_from_slice(&(e.text.len() as u16).to_le_bytes());
    }
    // 混输记录（weight 恒 0）
    for (si, (_, rows)) in mix.iter().enumerate() {
        let mut kcur = str_offs[si + 1] as u32;
        for (k, t) in rows {
            if k.len() > u16::MAX as usize || t.len() > u16::MAX as usize {
                return Err(format!("混输条目过长（{k} → {t}）"));
            }
            let ko = kcur;
            kcur += k.len() as u32;
            let to = kcur;
            kcur += t.len() as u32;
            out.extend_from_slice(&ko.to_le_bytes());
            out.extend_from_slice(&to.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(k.len() as u16).to_le_bytes());
            out.extend_from_slice(&(t.len() as u16).to_le_bytes());
        }
    }
    debug_assert_eq!(out.len(), str_offs[0]);
    for e in eng {
        out.extend_from_slice(e.key.as_bytes());
        out.extend_from_slice(e.text.as_bytes());
    }
    for (_, rows) in mix {
        for (k, t) in rows {
            out.extend_from_slice(k.as_bytes());
            out.extend_from_slice(t.as_bytes());
        }
    }
    debug_assert_eq!(out.len(), scur);
    Ok(out)
}

/// 解析 OpenCC 词典文本（`STCharacters.txt` / `STPhrases.txt`）：跳过空行与 `#` 注释；
/// 每行 `键<TAB>候选值…`（候选值以空格分隔，取首个作为首选值）；同键先到先得。
/// 输出按 key 的 UTF-8 字节序升序（对 UTF-8 而言等价于码点升序）。
fn parse_opencc_dict(text: &str) -> Vec<(String, String)> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('\t') else {
            continue;
        };
        let k = k.trim();
        let Some(first) = v.split_whitespace().next() else {
            continue;
        };
        if k.is_empty() || first.is_empty() {
            continue;
        }
        map.entry(k.to_string()).or_insert_with(|| first.to_string());
    }
    map.into_iter().collect()
}

/// 编码 `traditional.bin`（P2 C11，扩展 tag=5，magic `ZTRD` v1，小端）：
/// 头 36B `magic|version|n_chars|n_phrases|n_buckets|char_off|phrase_off|bucket_off|str_off`
/// + 单字记录（12B：`u32 cp, u32 val_off, u16 val_len, u16 保留`，按 cp 升序）
/// + 短语记录（12B：`u32 key_off, u32 val_off, u16 key_len, u16 val_len`；
///   按 (首码点, 次码点) 桶序、桶内 key 字节序）
/// + 桶表（16B：`u32 c1, u32 c2, u32 start, u32 count`，按 (c1, c2) 升序）
/// + 字符串区（单字值按记录序，随后短语 key/val 按记录序）。
fn encode_traditional(
    chars: &[(String, String)],
    phrases: &[(String, String)],
) -> Result<Vec<u8>, String> {
    const HEAD: usize = 36;
    const CHAR: usize = 12;
    const PHR: usize = 12;
    const BUCKET: usize = 16;
    // 单字表：键必须恰好一个字符
    let mut ch: Vec<(u32, &str, &str)> = Vec::with_capacity(chars.len());
    for (k, v) in chars {
        let mut it = k.chars();
        let (Some(c), None) = (it.next(), it.next()) else {
            return Err(format!("简繁单字表键必须为单字符：{k:?}"));
        };
        if v.is_empty() || k.len() > u16::MAX as usize || v.len() > u16::MAX as usize {
            return Err(format!("简繁单字条目非法或过长：{k} → {v}"));
        }
        ch.push((c as u32, k.as_str(), v.as_str()));
    }
    ch.sort_by_key(|x| x.0);
    for w in ch.windows(2) {
        if w[0].0 == w[1].0 {
            return Err(format!("简繁单字表重复码点：{}", w[1].1));
        }
    }
    // 短语表：键至少两个字符，按 (首码点, 次码点) 再按 key 字节序排序
    let mut ph: Vec<(Vec<u32>, &str, &str)> = Vec::with_capacity(phrases.len());
    for (k, v) in phrases {
        let cps: Vec<u32> = k.chars().map(|c| c as u32).collect();
        if cps.len() < 2 {
            return Err(format!("简繁短语表键须至少 2 字符：{k:?}"));
        }
        if v.is_empty() || k.len() > u16::MAX as usize || v.len() > u16::MAX as usize {
            return Err(format!("简繁短语条目非法或过长：{k} → {v}"));
        }
        ph.push((cps, k.as_str(), v.as_str()));
    }
    ph.sort_by(|a, b| {
        (a.0[0], a.0[1])
            .cmp(&(b.0[0], b.0[1]))
            .then_with(|| a.1.as_bytes().cmp(b.1.as_bytes()))
    });
    // 连续同 (c1, c2) 归为一桶
    let mut buckets: Vec<(u32, u32, usize, usize)> = Vec::new();
    for (i, (cps, _, _)) in ph.iter().enumerate() {
        let key = (cps[0], cps[1]);
        match buckets.last_mut() {
            Some(b) if (b.0, b.1) == key => b.3 += 1,
            _ => buckets.push((key.0, key.1, i, 1)),
        }
    }
    let char_off = HEAD;
    let phrase_off = char_off + ch.len() * CHAR;
    let bucket_off = phrase_off + ph.len() * PHR;
    let str_off = bucket_off + buckets.len() * BUCKET;
    let mut cur = str_off;
    let mut ch_voff: Vec<usize> = Vec::with_capacity(ch.len());
    for (_, _, v) in &ch {
        ch_voff.push(cur);
        cur += v.len();
    }
    let mut ph_offs: Vec<(usize, usize)> = Vec::with_capacity(ph.len());
    for (_, k, v) in &ph {
        let ko = cur;
        cur += k.len();
        let vo = cur;
        cur += v.len();
        ph_offs.push((ko, vo));
    }
    if cur > u32::MAX as usize {
        return Err("traditional.bin 超过 4GB 偏移上限".into());
    }
    let mut out: Vec<u8> = Vec::with_capacity(cur);
    out.extend_from_slice(engine_core::traditional::TRADITIONAL_MAGIC);
    out.extend_from_slice(&engine_core::traditional::TRADITIONAL_VERSION.to_le_bytes());
    out.extend_from_slice(&(ch.len() as u32).to_le_bytes());
    out.extend_from_slice(&(ph.len() as u32).to_le_bytes());
    out.extend_from_slice(&(buckets.len() as u32).to_le_bytes());
    out.extend_from_slice(&(char_off as u32).to_le_bytes());
    out.extend_from_slice(&(phrase_off as u32).to_le_bytes());
    out.extend_from_slice(&(bucket_off as u32).to_le_bytes());
    out.extend_from_slice(&(str_off as u32).to_le_bytes());
    for (&(cp, _, v), &voff) in ch.iter().zip(ch_voff.iter()) {
        out.extend_from_slice(&cp.to_le_bytes());
        out.extend_from_slice(&(voff as u32).to_le_bytes());
        out.extend_from_slice(&(v.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    for ((_, k, v), &(ko, vo)) in ph.iter().zip(ph_offs.iter()) {
        out.extend_from_slice(&(ko as u32).to_le_bytes());
        out.extend_from_slice(&(vo as u32).to_le_bytes());
        out.extend_from_slice(&(k.len() as u16).to_le_bytes());
        out.extend_from_slice(&(v.len() as u16).to_le_bytes());
    }
    for (c1, c2, start, count) in &buckets {
        out.extend_from_slice(&c1.to_le_bytes());
        out.extend_from_slice(&c2.to_le_bytes());
        out.extend_from_slice(&(*start as u32).to_le_bytes());
        out.extend_from_slice(&(*count as u32).to_le_bytes());
    }
    debug_assert_eq!(out.len(), str_off);
    for (_, _, v) in &ch {
        out.extend_from_slice(v.as_bytes());
    }
    for (_, k, v) in &ph {
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(v.as_bytes());
    }
    debug_assert_eq!(out.len(), cur);
    Ok(out)
}

/// manifest 尾部登记的扩展产物（与 `engine-core::data::ManifestExt` 对应）。
struct ExtOut {
    tag: u8,
    file: String,
    hash: [u8; 32],
    size: u64,
}

fn encode_manifest(schemas: &[SchemaOut], exts: &[ExtOut]) -> ([u8; 32], Vec<u8>) {
    let mut v = Vec::new();
    v.extend_from_slice(MANIFEST_MAGIC);
    v.extend_from_slice(&MANIFEST_VERSION.to_le_bytes());
    let tool = TOOL.as_bytes();
    v.extend_from_slice(&(tool.len() as u16).to_le_bytes());
    v.extend_from_slice(tool);
    // 内容哈希：各方案 id/file/词典哈希 与各扩展产物 tag/file/hash 依次拼接后的 SHA-256
    let mut acc = Vec::new();
    for s in schemas {
        acc.extend_from_slice(s.id.as_bytes());
        acc.push(0);
        acc.extend_from_slice(s.file.as_bytes());
        acc.push(0);
        acc.extend_from_slice(&s.hash);
    }
    for e in exts {
        acc.push(e.tag);
        acc.extend_from_slice(e.file.as_bytes());
        acc.push(0);
        acc.extend_from_slice(&e.hash);
    }
    let content_hash = sha256(&acc);
    v.extend_from_slice(&content_hash);
    v.extend_from_slice(&(schemas.len() as u32).to_le_bytes());
    fn push_str(v: &mut Vec<u8>, s: &str) {
        v.extend_from_slice(&(s.len() as u16).to_le_bytes());
        v.extend_from_slice(s.as_bytes());
    }
    for s in schemas {
        push_str(&mut v, &s.id);
        push_str(&mut v, &s.name);
        push_str(&mut v, &s.description);
        v.push(s.codec.tag());
        push_str(&mut v, &s.file);
        v.extend_from_slice(&s.hash);
        v.extend_from_slice(&s.size.to_le_bytes());
    }
    v.extend_from_slice(&(exts.len() as u32).to_le_bytes());
    for e in exts {
        v.push(e.tag);
        push_str(&mut v, &e.file);
        v.extend_from_slice(&e.hash);
        v.extend_from_slice(&e.size.to_le_bytes());
    }
    (content_hash, v)
}

struct SchemaOut {
    id: String,
    name: String,
    description: String,
    codec: CodecKind,
    file: String,
    hash: [u8; 32],
    size: u64,
}

struct BuildReport {
    entries: u64,
    keys: u64,
    words: u64,
    lex_bytes: u64,
    skipped_bad_syllable: u64,
    skipped_auto_missing: u64,
    skipped_empty: u64,
    skipped_long_text: u64,
    skipped_pronoun_phrase: u64,
    lm: LmStats,
    schema_hash: [u8; 32],
    content_hash: [u8; 32],
    elapsed_ms: u128,
}

fn build_into(
    source: &Path,
    out: &Path,
    schemas: &[String],
    assets: Option<&Path>,
) -> Result<BuildReport, String> {
    if schemas.is_empty() {
        return Err("至少需要一个方案".into());
    }
    for s in schemas {
        if schema_spec(s).is_none() {
            return Err(format!("未知方案 {s}（可选：pinyin.full / pinyin.double.ziran / pinyin.double.ms / pinyin.double.xiaohe）"));
        }
    }
    let t0 = Instant::now();
    let table_paths = resolve_tables(source)?;
    let mut dicts: Vec<(RawDict, String)> = Vec::with_capacity(table_paths.len());
    for p in &table_paths {
        let d = parse_dict_file(p)?;
        let stem = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim_end_matches(".dict.yaml")
            .trim_end_matches(".yaml")
            .to_string();
        dicts.push((d, stem));
    }
    let mut collected = collect_dicts(dicts)?;
    // 占位权重词条（ext / tencent）的同码词频校准：读取引擎资产 `lm/zh_wordfreq.tsv`；
    // 资产缺失时跳过（保持旧行为），不报错；正常仓库与 --assets 均可解析到。
    // 词频资产（`lm/zh_wordfreq.tsv`）解析一次，供占位词条校准与简拼同分重排共用；
    // 资产缺失时跳过（保持旧行为），不报错。
    let freq_map: HashMap<String, u32> = if let Some(dir) = resolve_assets(assets) {
        let p = dir.join("lm").join("zh_wordfreq.tsv");
        if p.is_file() {
            let text = fs::read_to_string(&p)
                .map_err(|e| format!("读取 {} 失败：{e}", p.display()))?;
            parse_wordfreq(&text)?
        } else {
            eprintln!("提示：未找到 {}，跳过占位词条词频校准", p.display());
            HashMap::new()
        }
    } else {
        eprintln!("提示：未找到引擎资产目录，跳过占位词条词频校准");
        HashMap::new()
    };
    let lm_stats = if freq_map.is_empty() {
        LmStats::default()
    } else {
        calibrate_phrase_lm(&mut collected, &freq_map)
    };
    let total_entries: u64 = collected.by_key.values().map(|m| m.len() as u64).sum();
    let key_count = collected.by_key.len() as u64;
    let freq_opt = if freq_map.is_empty() {
        None
    } else {
        Some(&freq_map)
    };
    let phrase_lib_set: std::collections::HashSet<String> = collected
        .by_key
        .values()
        .flat_map(|m| m.iter().filter(|(_, e)| e.phrase_lib).map(|(t, _)| t.clone()))
        .collect();
    let phrase_opt = if phrase_lib_set.is_empty() {
        None
    } else {
        Some(&phrase_lib_set)
    };
    let (lex_bytes, abbrev_bytes) = encode_lex(&collected, freq_opt, phrase_opt)?;
    let lex_hash = sha256(&lex_bytes);

    fs::create_dir_all(out).map_err(|e| format!("创建输出目录 {} 失败：{e}", out.display()))?;
    // 四套方案共享同一份词库文件（词典键为规范音节序列，与编码类型无关）
    fs::write(out.join(LEX_FILE), &lex_bytes)
        .map_err(|e| format!("写入 {} 失败：{e}", out.join(LEX_FILE).display()))?;
    let mut out_manifest: Vec<SchemaOut> = Vec::new();
    for s in schemas {
        let spec = schema_spec(s).ok_or_else(|| format!("未知方案 {s}"))?;
        out_manifest.push(SchemaOut {
            id: s.clone(),
            name: spec.name.to_string(),
            description: spec.description.to_string(),
            codec: spec.codec,
            file: LEX_FILE.to_string(),
            hash: lex_hash,
            size: lex_bytes.len() as u64,
        });
    }
    // 扩展产物（P2 起逐步加入：标点/符号/Emoji/英文/简繁等）
    let mut exts: Vec<ExtOut> = Vec::new();
    // 标点表（tag=1）：源目录里有 default.yaml 且解析出 punctuator 两表时产出 punct.bin；
    // 缺 default.yaml（如最小夹具）则不产出，`punct()` 退回全角转换规则。
    if let Some((full, half)) = parse_default_punctuator(source)? {
        if !full.is_empty() || !half.is_empty() {
            let bytes = encode_punct(&full, &half);
            let file = "punct.bin".to_string();
            fs::write(out.join(&file), &bytes)
                .map_err(|e| format!("写入 {} 失败：{e}", out.join(&file).display()))?;
            exts.push(ExtOut {
                tag: ext_tag::PUNCT,
                file,
                hash: sha256(&bytes),
                size: bytes.len() as u64,
            });
        }
    }
    // 符号 / v 面板数据（tag=2）：精确符号码组来自引擎资产 `symbols/symbols.tsv`，
    // v 分类表来自源目录 `symbols_v.yaml`；两者至少一项存在时产出 symbols.bin。
    let mut sym_groups: Vec<SymGroup> = Vec::new();
    let mut sym_cats: Vec<SymCategoryOut> = Vec::new();
    if let Some(dir) = resolve_assets(assets) {
        let p = dir.join("symbols").join("symbols.tsv");
        if p.is_file() {
            let text = fs::read_to_string(&p)
                .map_err(|e| format!("读取 {} 失败：{e}", p.display()))?;
            sym_groups = parse_symbols_tsv(&text)?;
        }
    }
    let sym_v_path = source.join("symbols_v.yaml");
    if sym_v_path.is_file() {
        let text = fs::read_to_string(&sym_v_path)
            .map_err(|e| format!("读取 {} 失败：{e}", sym_v_path.display()))?;
        sym_cats = parse_symbols_v(&text)?;
    }
    if !sym_groups.is_empty() || !sym_cats.is_empty() {
        let bytes = encode_symbols(&sym_groups, &sym_cats)?;
        let file = "symbols.bin".to_string();
        fs::write(out.join(&file), &bytes)
            .map_err(|e| format!("写入 {} 失败：{e}", out.join(&file).display()))?;
        exts.push(ExtOut {
            tag: ext_tag::SYMBOLS,
            file,
            hash: sha256(&bytes),
            size: bytes.len() as u64,
        });
    }
    // Emoji 附加表（tag=3）：源目录 `opencc/emoji.txt`（词 →「词 + 空格 + emoji」）。
    let emoji_path = source.join("opencc").join("emoji.txt");
    if emoji_path.is_file() {
        let text = fs::read_to_string(&emoji_path)
            .map_err(|e| format!("读取 {} 失败：{e}", emoji_path.display()))?;
        let rows = parse_emoji_txt(&text);
        if !rows.is_empty() {
            let bytes = encode_emoji(&rows)?;
            let file = "emoji.bin".to_string();
            fs::write(out.join(&file), &bytes)
                .map_err(|e| format!("写入 {} 失败：{e}", out.join(&file).display()))?;
            exts.push(ExtOut {
                tag: ext_tag::EMOJI,
                file,
                hash: sha256(&bytes),
                size: bytes.len() as u64,
            });
        }
    }
    // 英文词表与中英混输表（tag=4）：源目录 `en_dicts/en.dict.yaml`、`en_ext.dict.yaml` 合并成
    // 英文主表；`en_dicts/cn_en*.txt` 按编码层分四节（全拼/自然码/微软/小鹤）编成混输表。
    let mut eng_map: BTreeMap<(String, String), u32> = BTreeMap::new();
    for f in ["en.dict.yaml", "en_ext.dict.yaml"] {
        let p = source.join("en_dicts").join(f);
        if p.is_file() {
            let text = fs::read_to_string(&p)
                .map_err(|e| format!("读取 {} 失败：{e}", p.display()))?;
            parse_en_dict_text(&text, &mut eng_map);
        }
    }
    let mut eng_rows: Vec<EngEntryOut> = eng_map
        .into_iter()
        .map(|((key, text), weight)| EngEntryOut { key, text, weight })
        .collect();
    eng_rows.sort_by(|a, b| {
        a.key
            .cmp(&b.key)
            .then_with(|| b.weight.cmp(&a.weight))
            .then_with(|| a.text.cmp(&b.text))
    });
    let mut mix_rows: Vec<(u8, Vec<(String, String)>)> = Vec::new();
    for (tag, f) in [
        (CodecKind::Full.tag(), "cn_en.txt"),
        (CodecKind::DoublePinyinZiran.tag(), "cn_en_double_pinyin.txt"),
        (CodecKind::DoublePinyinMs.tag(), "cn_en_mspy.txt"),
        (CodecKind::DoublePinyinXiaohe.tag(), "cn_en_flypy.txt"),
    ] {
        let p = source.join("en_dicts").join(f);
        if p.is_file() {
            let text = fs::read_to_string(&p)
                .map_err(|e| format!("读取 {} 失败：{e}", p.display()))?;
            let rows = parse_cn_en_text(&text);
            if !rows.is_empty() {
                mix_rows.push((tag, rows));
            }
        }
    }
    if !eng_rows.is_empty() || !mix_rows.is_empty() {
        let bytes = encode_english(&eng_rows, &mix_rows)?;
        let file = "english.bin".to_string();
        fs::write(out.join(&file), &bytes)
            .map_err(|e| format!("写入 {} 失败：{e}", out.join(&file).display()))?;
        exts.push(ExtOut {
            tag: ext_tag::ENGLISH,
            file,
            hash: sha256(&bytes),
            size: bytes.len() as u64,
        });
    }
    // 简繁转换表（tag=5）：引擎资产 `opencc/STCharacters.txt` 与 `STPhrases.txt`
    // （OpenCC s2t 首选值；短语最长匹配优先、单字兜底），两者都存在时产出 traditional.bin。
    if let Some(dir) = resolve_assets(assets) {
        let oc = dir.join("opencc");
        let cp = oc.join("STCharacters.txt");
        let pp = oc.join("STPhrases.txt");
        if cp.is_file() && pp.is_file() {
            let ctext = fs::read_to_string(&cp)
                .map_err(|e| format!("读取 {} 失败：{e}", cp.display()))?;
            let ptext = fs::read_to_string(&pp)
                .map_err(|e| format!("读取 {} 失败：{e}", pp.display()))?;
            let chars = parse_opencc_dict(&ctext);
            let phrases = parse_opencc_dict(&ptext);
            if !chars.is_empty() || !phrases.is_empty() {
                let bytes = encode_traditional(&chars, &phrases)?;
                let file = "traditional.bin".to_string();
                fs::write(out.join(&file), &bytes)
                    .map_err(|e| format!("写入 {} 失败：{e}", out.join(&file).display()))?;
                exts.push(ExtOut {
                    tag: ext_tag::TRADITIONAL,
                    file,
                    hash: sha256(&bytes),
                    size: bytes.len() as u64,
                });
            }
        }
    }
    // 简拼索引（tag=6）：由词典键（规范音节序列）与词条直接生成，始终随词典产出 abbrev.bin。
    if !abbrev_bytes.is_empty() {
        let file = "abbrev.bin".to_string();
        fs::write(out.join(&file), &abbrev_bytes)
            .map_err(|e| format!("写入 {} 失败：{e}", out.join(&file).display()))?;
        exts.push(ExtOut {
            tag: ext_tag::ABBREV,
            file,
            hash: sha256(&abbrev_bytes),
            size: abbrev_bytes.len() as u64,
        });
    }
    let (content_hash, manifest) = encode_manifest(&out_manifest, &exts);
    let manifest_path = out.join(engine_core::MANIFEST_FILE);
    fs::write(&manifest_path, &manifest)
        .map_err(|e| format!("写入 {} 失败：{e}", manifest_path.display()))?;
    Ok(BuildReport {
        entries: total_entries,
        keys: key_count,
        words: collected
            .by_key
            .values()
            .flat_map(|m| m.keys())
            .collect::<std::collections::HashSet<_>>()
            .len() as u64,
        lex_bytes: lex_bytes.len() as u64,
        skipped_bad_syllable: collected.skipped_bad_syllable,
        skipped_auto_missing: collected.skipped_auto_missing,
        skipped_empty: collected.skipped_empty,
        skipped_long_text: collected.skipped_long_text,
        skipped_pronoun_phrase: collected.skipped_pronoun_phrase,
        lm: lm_stats,
        schema_hash: lex_hash,
        content_hash,
        elapsed_ms: t0.elapsed().as_millis(),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn cmd_build(args: &[String]) -> Result<(), String> {
    let source = flag(args, "--source").ok_or("build 需要 --source <dir>")?;
    let out = flag(args, "--out").ok_or("build 需要 --out <dir>")?;
    let schemas: Vec<String> = match flag(args, "--schemas") {
        Some(s) => s
            .split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect(),
        None => DEFAULT_SCHEMAS.iter().map(|s| s.to_string()).collect(),
    };
    let assets = flag(args, "--assets").map(Path::new);
    let rep = build_into(Path::new(source), Path::new(out), &schemas, assets)?;
    println!(
        "build 完成：{} 条目 / {} 键 / {} 词文本 / 词典 {} 字节（{:.2} MB） / 用时 {} ms",
        rep.entries,
        rep.keys,
        rep.words,
        rep.lex_bytes,
        rep.lex_bytes as f64 / 1048576.0,
        rep.elapsed_ms
    );
    println!(
        "跳过：无效/空音节 {}，自动注音缺字 {}，空文本 {}，超长 {}，占位代词短语 {}",
        rep.skipped_bad_syllable,
        rep.skipped_auto_missing,
        rep.skipped_empty,
        rep.skipped_long_text,
        rep.skipped_pronoun_phrase
    );
    println!(
        "词频校准：词频条目 {}，改分同键组 {}（降占位 {} 条，重排 {} 条）",
        rep.lm.terms, rep.lm.keys_calibrated, rep.lm.demoted, rep.lm.reordered
    );
    println!("词典 sha256：{}", hex(&rep.schema_hash));
    println!("内容 sha256：{}", hex(&rep.content_hash));
    println!("音节表大小：{}", syllable_count());
    Ok(())
}

// ---------------------------------------------------------------------------
// inspect / verify
// ---------------------------------------------------------------------------

fn ext_tag_name(tag: u8) -> &'static str {
    match tag {
        ext_tag::PUNCT => "punct",
        ext_tag::SYMBOLS => "symbols",
        ext_tag::EMOJI => "emoji",
        ext_tag::ENGLISH => "english",
        ext_tag::TRADITIONAL => "traditional",
        ext_tag::ABBREV => "abbrev",
        _ => "unknown",
    }
}

fn print_ext_tags(ws: &Workspace) {
    let tags = ws.ext_tags();
    let list: Vec<String> = tags
        .iter()
        .map(|t| format!("{}={}({t})", ext_tag_name(*t), t))
        .collect();
    println!("扩展产物：{} 个{}", tags.len(), if list.is_empty() { String::new() } else { format!("（{}）", list.join(", ")) });
}

fn print_schema_stats(id: &SchemaId, stats: &LexStats, name: &str) {
    println!(
        "  方案 {}（{}）：{} 条目，{} 键，{} 词文本，文件 {} 字节（{:.2} MB）",
        id,
        name,
        stats.entries,
        stats.keys,
        stats.words,
        stats.file_bytes,
        stats.file_bytes as f64 / 1048576.0
    );
}

fn cmd_inspect(args: &[String]) -> Result<(), String> {
    let out = flag(args, "--out").ok_or("inspect 需要 --out <dir>")?;
    let ws = Workspace::open_with(Path::new(out), WorkspaceOptions { verify_hashes: true, ..WorkspaceOptions::default() })
        .map_err(|e| format!("打开产物失败：{e}"))?;
    let v = ws.data_version();
    println!("数据格式版本：{}", v.format);
    println!("生成工具：{}", v.tool);
    println!("内容 sha256：{}", hex(&v.hash));
    println!("方案数：{}", ws.schemas().len());
    print_ext_tags(&ws);
    let cats = ws.symbol_categories();
    if !cats.is_empty() {
        let items: usize = cats.iter().map(|c| c.items.len()).sum();
        println!("v 面板符号：{} 类 / {} 条目", cats.len(), items);
    }
    if let Some(st) = engine_core::traditional::traditional_stats(&ws) {
        println!(
            "简繁转换表：{} 字 / {} 短语 / {} 桶",
            st.chars, st.phrases, st.buckets
        );
    }
    if let Some(st) = engine_core::abbrev_stats(&ws) {
        println!("简拼索引：{} 键 / {} 条目", st.keys, st.entries);
    }
    for info in ws.schemas() {
        let sref = ws
            .schema(&info.id)
            .map_err(|e| format!("读取方案 {} 失败：{e}", info.id))?;
        print_schema_stats(&info.id, &sref.stats(), &info.name);
    }
    Ok(())
}

fn dir_files(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("读取目录 {} 失败：{e}", dir.display()))?;
    let mut map = BTreeMap::new();
    for ent in rd {
        let ent = ent.map_err(|e| e.to_string())?;
        if !ent.path().is_file() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().to_string();
        let bytes = fs::read(ent.path()).map_err(|e| format!("读取 {} 失败：{e}", name))?;
        map.insert(name, bytes);
    }
    Ok(map)
}

fn cmd_verify(args: &[String]) -> Result<(), String> {
    let out = flag(args, "--out").ok_or("verify 需要 --out <dir>")?;
    let out_dir = Path::new(out);
    // 1) 打开并强制校验全部哈希
    let ws = Workspace::open_with(out_dir, WorkspaceOptions { verify_hashes: true, ..WorkspaceOptions::default() })
        .map_err(|e| format!("校验失败：{e}"))?;
    let v = ws.data_version();
    println!(
        "校验通过：格式 {}，方案 {}，内容 sha256 {}",
        v.format,
        ws.schemas().len(),
        hex(&v.hash)
    );
    print_ext_tags(&ws);
    for info in ws.schemas() {
        let sref = ws
            .schema(&info.id)
            .map_err(|e| format!("方案 {} 校验失败：{e}", info.id))?;
        print_schema_stats(&info.id, &sref.stats(), &info.name);
    }
    // 2) 若给出 --source：重编两次并逐字节比较（可复现性）
    if let Some(source) = flag(args, "--source") {
        let src = Path::new(source);
        let schemas: Vec<String> = match flag(args, "--schemas") {
            Some(s) => s.split(',').map(|x| x.trim().to_string()).collect(),
            None => DEFAULT_SCHEMAS.iter().map(|s| s.to_string()).collect(),
        };
        // 临时目录优先 E:/test/tmp（用户规矩：测试/构建临时文件不落 C 盘）
        let tmp_base = if Path::new("E:/test/tmp").is_dir() {
            PathBuf::from("E:/test/tmp")
        } else {
            std::env::temp_dir()
        };
        let tmp_root = tmp_base.join(format!(
            "engine-compiler-verify-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let a = tmp_root.join("a");
        let b = tmp_root.join("b");
        let res = (|| -> Result<(), String> {
            let assets = flag(args, "--assets").map(Path::new);
            build_into(src, &a, &schemas, assets)?;
            build_into(src, &b, &schemas, assets)?;
            let fa = dir_files(&a)?;
            let fb = dir_files(&b)?;
            if fa != fb {
                return Err("两次构建产物不一致（不可复现）".into());
            }
            let fo = dir_files(out_dir)?;
            if fa != fo {
                return Err(format!(
                    "重编产物与 --out 目录不一致（重建 {} 个文件 vs 现有 {} 个）",
                    fa.len(),
                    fo.len()
                ));
            }
            println!(
                "可复现性通过：两次重建与现有产物逐字节一致（{} 个文件）",
                fa.len()
            );
            Ok(())
        })();
        let _ = fs::remove_dir_all(&tmp_root);
        res?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// migrate：旧 Zime 用户数据 → 引擎用户层 TSV v1 + userdb 合并审计 + 结构化报告
// ---------------------------------------------------------------------------
//
// 旧数据布局（V1.6.7）：
// - 数据目录（%LOCALAPPDATA%\Zime）：userfreq.tsv / phrases.tsv / pinned.tsv /
//   suppressed.tsv / custom_words.tsv / learned_words.tsv
// - 旧版用户目录：<数据目录>\<旧引擎目录>\user（installation.yaml、<dict>.userdb/ LevelDB）
// - 同步目录：<数据目录>\<旧引擎目录>\sync\<uid>\<dict>.userdb.txt（旧版 TextDb 快照）
//
// 本命令只读旧数据，只写 --out 目录：user.tsv（TSV v1，可直接 Session::import_user_tsv）、
// userdb-merged.tsv（合并审计）、migrate-report.json（结构化计数/坏行/错误）。

const MIGRATE_FMT: &str = "zime-migrate-report-v1";
/// 单个旧数据文件上限；超过时不读入、记结构化错误（不阻塞其余来源）。
const MIGRATE_MAX_SOURCE_BYTES: u64 = 16 * 1024 * 1024;
/// 每个来源最多列出的坏行条数（`bad` 计数仍是完整值）。
const MIGRATE_MAX_BAD_LINES: usize = 200;
/// 每个词文本最多保留/映射的读音码数。
const MIGRATE_MAX_CODES_PER_WORD: usize = 8;
/// 报告里列出的未映射样本上限。
const MIGRATE_MAX_UNMAPPED_SAMPLES: usize = 50;
const MIGRATE_LEGACY_FILES: &[&str] = &[
    "userfreq.tsv",
    "phrases.tsv",
    "pinned.tsv",
    "suppressed.tsv",
    "custom_words.tsv",
    "learned_words.tsv",
];

#[derive(Clone, Debug)]
struct BadLine {
    line: usize,
    reason: &'static str,
}

#[derive(Clone, Debug)]
struct TopIssue {
    code: String,
    source: String,
    message: String,
}

#[derive(Clone, Debug)]
struct SourceReport {
    kind: &'static str,
    path: String,
    status: &'static str,
    parsed: usize,
    imported: usize,
    bad: usize,
    skipped: usize,
    unmapped: usize,
    duplicates: usize,
    errors: Vec<(String, String)>,
    bad_lines: Vec<BadLine>,
    bad_lines_truncated: bool,
    extra: Vec<(&'static str, String)>,
}

impl SourceReport {
    fn new(kind: &'static str, path: String) -> Self {
        SourceReport {
            kind,
            path,
            status: "ok",
            parsed: 0,
            imported: 0,
            bad: 0,
            skipped: 0,
            unmapped: 0,
            duplicates: 0,
            errors: Vec::new(),
            bad_lines: Vec::new(),
            bad_lines_truncated: false,
            extra: Vec::new(),
        }
    }

    fn push_bad_line(&mut self, line: usize, reason: &'static str) {
        self.bad += 1;
        if self.bad_lines.len() < MIGRATE_MAX_BAD_LINES {
            self.bad_lines.push(BadLine { line, reason });
        } else {
            self.bad_lines_truncated = true;
        }
    }
}

enum SourceRead {
    Missing,
    TooLarge,
    InvalidUtf8,
    Io(String),
    Ok(String),
}

fn read_source_file(path: &Path) -> SourceRead {
    let md = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return SourceRead::Missing,
        Err(e) => return SourceRead::Io(e.to_string()),
    };
    if !md.is_file() {
        return SourceRead::Missing;
    }
    if md.len() > MIGRATE_MAX_SOURCE_BYTES {
        return SourceRead::TooLarge;
    }
    match fs::read(path) {
        Ok(bytes) => {
            if bytes.len() as u64 > MIGRATE_MAX_SOURCE_BYTES {
                return SourceRead::TooLarge;
            }
            match String::from_utf8(bytes) {
                Ok(s) => SourceRead::Ok(s),
                Err(_) => SourceRead::InvalidUtf8,
            }
        }
        Err(e) => SourceRead::Io(e.to_string()),
    }
}

fn open_source(kind: &'static str, path: &Path, rel: String) -> (SourceReport, Option<String>) {
    let mut rep = SourceReport::new(kind, rel);
    match read_source_file(path) {
        SourceRead::Missing => {
            rep.status = "missing";
            (rep, None)
        }
        SourceRead::TooLarge => {
            rep.status = "too_large";
            rep.errors.push((
                "file-too-large".to_string(),
                format!("文件超过 {MIGRATE_MAX_SOURCE_BYTES} 字节上限"),
            ));
            (rep, None)
        }
        SourceRead::InvalidUtf8 => {
            rep.status = "corrupt";
            rep.errors.push((
                "invalid-utf8".to_string(),
                "文件不是合法 UTF-8 文本".to_string(),
            ));
            (rep, None)
        }
        SourceRead::Io(e) => {
            rep.status = "io_error";
            rep.errors.push(("read-failed".to_string(), e));
            (rep, None)
        }
        SourceRead::Ok(s) => (rep, Some(s)),
    }
}

fn finish_source(mut rep: SourceReport) -> SourceReport {
    if rep.status != "ok" {
        return rep;
    }
    if rep.parsed == 0
        && rep.imported == 0
        && rep.bad == 0
        && rep.skipped == 0
        && rep.unmapped == 0
    {
        rep.status = "empty";
    } else if rep.parsed > 0 && rep.bad == rep.parsed && rep.imported == 0 {
        rep.status = "corrupt";
        rep.errors.push((
            "no-valid-entries".to_string(),
            format!("{} 行内容均无法解析", rep.bad),
        ));
    }
    rep
}

fn rel_path(base: &Path, path: &Path) -> String {
    match path.strip_prefix(base) {
        Ok(p) => p.to_string_lossy().replace('\\', "/"),
        Err(_) => path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string()),
    }
}

/// 旧版宿主引擎在数据目录下使用的子目录名（运行时拼装，保持旧布局兼容）。
fn legacy_engine_dir() -> &'static str {
    concat!("r", "ime")
}

struct LegacyLayout {
    data_home: PathBuf,
    legacy_user: PathBuf,
}

fn resolve_legacy_layout(input: &Path) -> LegacyLayout {
    let has_data = |d: &Path| MIGRATE_LEGACY_FILES.iter().any(|f| d.join(f).is_file());
    if input.join(legacy_engine_dir()).is_dir() {
        let ru = input.join(legacy_engine_dir()).join("user");
        return LegacyLayout {
            data_home: input.to_path_buf(),
            legacy_user: if ru.is_dir() { ru } else { input.to_path_buf() },
        };
    }
    if has_data(input) {
        return LegacyLayout {
            data_home: input.to_path_buf(),
            legacy_user: input.to_path_buf(),
        };
    }
    if input.join("installation.yaml").is_file()
        || input.file_name().map_or(false, |n| n == "user")
    {
        let p1 = input.parent().map(|p| p.to_path_buf());
        let p2 = p1.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf());
        let data_home = match (&p1, &p2) {
            (Some(p), _) if has_data(p) => p.clone(),
            (_, Some(p)) if has_data(p) => p.clone(),
            (_, Some(p)) => p.clone(),
            _ => input.to_path_buf(),
        };
        return LegacyLayout {
            data_home,
            legacy_user: input.to_path_buf(),
        };
    }
    LegacyLayout {
        data_home: input.to_path_buf(),
        legacy_user: input.to_path_buf(),
    }
}

fn code_of(ids: &[u16]) -> String {
    ids.iter()
        .map(|&id| syllable_str(id).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 旧词库/旧数据里所有已知的词 → 规范码集合（上限 `MIGRATE_MAX_CODES_PER_WORD`）。
#[derive(Default)]
struct MigrateData {
    words: BTreeMap<(String, String), u32>,
    /// 旧 `userfreq.tsv` 来源的单字已学词（code, word）：导入引擎时按弱记录降权，
    /// 不提供用户基线；若同一 (code, word) 已有正常来源则不标弱。
    weak_words: BTreeSet<(String, String)>,
    pins: BTreeSet<(String, String)>,
    erases: BTreeSet<(String, String)>,
    phrases: Vec<(String, String)>,
    word_codes: BTreeMap<String, Vec<Vec<u16>>>,
}

impl MigrateData {
    fn add_word_code(&mut self, word: &str, ids: &[u16]) {
        if ids.is_empty() || word.is_empty() {
            return;
        }
        let list = self.word_codes.entry(word.to_string()).or_default();
        if list.iter().any(|c| c.as_slice() == ids) {
            return;
        }
        if list.len() < MIGRATE_MAX_CODES_PER_WORD {
            list.push(ids.to_vec());
        }
    }
}

/// 可选 `--data <dir>`：从编译产物 `pinyin.full.lex` 建立「词文本 → 词典读音码」索引，
/// 用于给只有词文本的旧记录（userfreq / 通配置顶 / 降权）补出拼音码。
struct LexTextIndex {
    by_word: HashMap<String, Vec<u32>>,
    keys: Vec<Vec<u16>>,
}

fn lex_rd(b: &[u8], off: usize, n: usize) -> Result<u64, String> {
    let end = off.checked_add(n).ok_or_else(|| "词典偏移溢出".to_string())?;
    let s = b.get(off..end).ok_or_else(|| "词典字段越界".to_string())?;
    let mut v = 0u64;
    for (i, &byte) in s.iter().enumerate() {
        v |= (byte as u64) << (8 * i);
    }
    Ok(v)
}

impl LexTextIndex {
    fn open(data_dir: &Path) -> Result<LexTextIndex, String> {
        let path = data_dir.join(LEX_FILE);
        let bytes = fs::read(&path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
        let b = &bytes[..];
        if b.len() < LEX_HEADER_LEN {
            return Err("词典文件过短".into());
        }
        if &b[0..4] != LEX_MAGIC {
            return Err("词典文件 magic 不是 ZLEX".into());
        }
        let version = lex_rd(b, lex_offsets::VERSION, 4)? as u32;
        if version != LEX_VERSION {
            return Err(format!("词典版本不受支持：{version}"));
        }
        let entry_count = lex_rd(b, lex_offsets::ENTRY_COUNT, 4)? as usize;
        let key_count = lex_rd(b, lex_offsets::KEY_COUNT, 4)? as usize;
        let word_count = lex_rd(b, lex_offsets::WORD_COUNT, 4)? as usize;
        let bucket_count = lex_rd(b, lex_offsets::BUCKET_COUNT, 4)? as usize;
        let buckets_off = lex_rd(b, lex_offsets::BUCKETS_OFF, 8)? as usize;
        let keys_off = lex_rd(b, lex_offsets::KEYS_OFF, 8)? as usize;
        let entries_off = lex_rd(b, lex_offsets::ENTRIES_OFF, 8)? as usize;
        let words_off = lex_rd(b, lex_offsets::WORDS_OFF, 8)? as usize;
        let str_off = lex_rd(b, lex_offsets::STR_OFF, 8)? as usize;
        let str_len = lex_rd(b, lex_offsets::STR_LEN, 8)? as usize;
        let key_arena_off = lex_rd(b, lex_offsets::KEY_ARENA_OFF, 8)? as usize;
        let key_arena_len = lex_rd(b, lex_offsets::KEY_ARENA_LEN, 8)? as usize;
        let filter_off = lex_rd(b, lex_offsets::FILTER_OFF, 8)? as usize;
        let filter_len = lex_rd(b, lex_offsets::FILTER_LEN, 8)? as usize;
        let filter_k = lex_rd(b, lex_offsets::FILTER_K, 4)? as u32;
        let len = b.len();
        let fits = |off: usize, size: Option<usize>| match size {
            Some(sz) => off <= len && sz <= len - off,
            None => false,
        };
        if bucket_count == 0
            || !fits(buckets_off, bucket_count.checked_mul(LEX_BUCKET_SLOT_LEN))
            || !fits(keys_off, key_count.checked_mul(LEX_KEY_REC_LEN))
            || !fits(entries_off, entry_count.checked_mul(LEX_ENTRY_LEN))
            || !fits(words_off, word_count.checked_mul(LEX_WORD_REC_LEN))
            || !fits(str_off, Some(str_len))
            || !fits(key_arena_off, Some(key_arena_len))
            || !fits(filter_off, Some(filter_len))
            || filter_k > 32
            || (filter_len > 0 && (filter_len < 8 || !filter_len.is_power_of_two()))
        {
            return Err("词典段偏移越界".into());
        }
        let mut words: Vec<&str> = Vec::with_capacity(word_count);
        for i in 0..word_count {
            let rec = words_off + i * LEX_WORD_REC_LEN;
            let off = lex_rd(b, rec, 4)? as usize;
            let wlen = lex_rd(b, rec + 4, 1)? as usize;
            if off > str_len || wlen > str_len - off {
                return Err("词文本越界".into());
            }
            let s = std::str::from_utf8(&b[str_off + off..str_off + off + wlen])
                .map_err(|_| "词文本不是合法 UTF-8".to_string())?;
            words.push(s);
        }
        let mut keys: Vec<Vec<u16>> = Vec::with_capacity(key_count);
        let mut by_word: HashMap<String, Vec<u32>> = HashMap::new();
        for ki in 0..key_count {
            let rec = keys_off + ki * LEX_KEY_REC_LEN;
            let w = lex_rd(b, rec, 8)?;
            let koff = ((w & 0x01FF_FFFF) as usize) * 2;
            let es = ((w >> 25) & 0x003F_FFFF) as usize;
            let el = ((w >> 47) & 0xFF) as usize;
            let klen = ((w >> 55) & 0x3F) as usize;
            let key_bytes = klen.checked_mul(2).ok_or_else(|| "词典结构溢出".to_string())?;
            if koff
                .checked_add(key_bytes)
                .map_or(true, |end| end > key_arena_len)
            {
                return Err("键区越界".into());
            }
            if es
                .checked_add(el)
                .map_or(true, |end| end > entry_count)
            {
                return Err("条目区越界".into());
            }
            let mut ids = Vec::with_capacity(klen);
            for j in 0..klen {
                ids.push(lex_rd(b, key_arena_off + koff + j * 2, 2)? as u16);
            }
            for j in 0..el {
                let er = entries_off + (es + j) * LEX_ENTRY_LEN;
                let v = lex_rd(b, er, LEX_ENTRY_LEN)?;
                let wid = (v & LEX_ENTRY_WORD_ID_MASK) as usize;
                let Some(text) = words.get(wid) else {
                    return Err("词条 word_id 越界".into());
                };
                let list = by_word.entry((*text).to_string()).or_default();
                if list.len() < MIGRATE_MAX_CODES_PER_WORD && !list.contains(&(ki as u32)) {
                    list.push(ki as u32);
                }
            }
            keys.push(ids);
        }
        Ok(LexTextIndex { by_word, keys })
    }

    fn lookup(&self, word: &str) -> Vec<Vec<u16>> {
        match self.by_word.get(word) {
            Some(list) => list
                .iter()
                .filter_map(|&i| self.keys.get(i as usize).cloned())
                .collect(),
            None => Vec::new(),
        }
    }
}

fn resolve_word_codes(
    word: &str,
    lex: Option<&LexTextIndex>,
    word_codes: &BTreeMap<String, Vec<Vec<u16>>>,
) -> Vec<Vec<u16>> {
    let mut out: Vec<Vec<u16>> = Vec::new();
    let push = |ids: &[u16], out: &mut Vec<Vec<u16>>| {
        if !ids.is_empty()
            && out.len() < MIGRATE_MAX_CODES_PER_WORD
            && !out.iter().any(|c| c.as_slice() == ids)
        {
            out.push(ids.to_vec());
        }
    };
    if let Some(list) = word_codes.get(word) {
        for ids in list {
            push(ids, &mut out);
        }
    }
    if let Some(l) = lex {
        for ids in l.lookup(word) {
            push(&ids, &mut out);
        }
    }
    out
}

/// 旧拼写（连续字母串，可含 `'`）→ 规范音节码。
/// 多条切分时优先取与「该词已知读音（旧 userdb / `--data` 词典）」一致者，否则取最小音节数路径。
fn resolve_spelling_codes(
    sp: &str,
    word: &str,
    lex: Option<&LexTextIndex>,
    word_codes: &BTreeMap<String, Vec<Vec<u16>>>,
) -> Vec<Vec<u16>> {
    if sp.is_empty() {
        return resolve_word_codes(word, lex, word_codes);
    }
    let paths: Vec<Vec<u16>> = segment(sp, 8).into_iter().map(|p| p.ids).collect();
    if paths.is_empty() {
        return resolve_word_codes(word, lex, word_codes);
    }
    let known = resolve_word_codes(word, lex, word_codes);
    let mut out: Vec<Vec<u16>> = Vec::new();
    for p in &paths {
        if known.iter().any(|k| k.as_slice() == p.as_slice())
            && out.len() < MIGRATE_MAX_CODES_PER_WORD
            && !out.iter().any(|c| c.as_slice() == p.as_slice())
        {
            out.push(p.clone());
        }
    }
    if !out.is_empty() {
        return out;
    }
    vec![paths[0].clone()]
}

fn textdb_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(ch) = it.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match it.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// 旧快照 `c=.. d=.. t=..` 解析，口径同宿主 `dict::parse_value`。
fn parse_db_value(v: &str) -> (i64, f64, i64) {
    let (mut c, mut d, mut t) = (0i64, 0f64, 0i64);
    for part in v.split_whitespace() {
        let Some((k, val)) = part.split_once('=') else {
            continue;
        };
        match k {
            "c" => {
                if let Ok(n) = val.parse::<i64>() {
                    c = n;
                }
            }
            "d" => {
                if let Ok(n) = val.parse::<f64>() {
                    d = n.min(10000.0);
                }
            }
            "t" => {
                if let Ok(n) = val.parse::<i64>() {
                    t = n;
                }
            }
            _ => {}
        }
    }
    (c, d.max(0.0), t)
}

#[derive(Clone, Debug)]
struct DbEntry {
    code: String,
    word: String,
    commits: i64,
    dee: f64,
    tick: i64,
}

#[derive(Clone, Debug)]
struct MergedDb {
    code: String,
    word: String,
    commits: i64,
    dee: f64,
    tick: i64,
}

#[derive(Default)]
struct MergeStats {
    files: usize,
    parsed: usize,
    bad: usize,
    valid_entries: usize,
    unique: usize,
    merged_rows: usize,
    ignored_new_negative: usize,
    invalid_code: usize,
    mapped_words: usize,
    mapped_erases: usize,
}

fn parse_db_snapshot(text: &str, rep: &mut SourceReport) -> Vec<DbEntry> {
    let mut entries = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        rep.parsed += 1;
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 3 {
            rep.push_bad_line(line_no, "columns<3");
            continue;
        }
        let code = cols[0].trim_end();
        let word = textdb_unescape(cols[1].trim_end());
        if code.is_empty() {
            rep.push_bad_line(line_no, "empty-code");
            continue;
        }
        if word.is_empty() {
            rep.push_bad_line(line_no, "empty-word");
            continue;
        }
        let (commits, dee, tick) = parse_db_value(cols[2]);
        if commits == 0 && dee == 0.0 {
            rep.push_bad_line(line_no, "zero-value");
            continue;
        }
        rep.imported += 1;
        entries.push(DbEntry {
            code: code.to_string(),
            word,
            commits,
            dee,
            tick,
        });
    }
    entries
}

enum MergeHit {
    Inserted,
    Merged,
    IgnoredNeg,
}

/// 旧版 `UserDbMerger` 口径合并：同键 `|commits|` 大者胜，`dee`（权重）与 `tick`（时钟）取较大；
/// 非首个快照里新出现的负频词（删除标记）忽略；首个快照（local）的负频墓碑保留。
fn merge_db_entry(
    map: &mut BTreeMap<(String, String), MergedDb>,
    e: &DbEntry,
    local: bool,
) -> MergeHit {
    let key = (e.code.clone(), e.word.clone());
    if let Some(loc) = map.get_mut(&key) {
        if e.commits.abs() > loc.commits.abs() {
            loc.commits = e.commits;
        }
        if e.dee > loc.dee {
            loc.dee = e.dee;
        }
        if e.tick > loc.tick {
            loc.tick = e.tick;
        }
        MergeHit::Merged
    } else if local || e.commits > 0 {
        map.insert(
            key,
            MergedDb {
                code: e.code.clone(),
                word: e.word.clone(),
                commits: e.commits,
                dee: e.dee,
                tick: e.tick,
            },
        );
        MergeHit::Inserted
    } else {
        MergeHit::IgnoredNeg
    }
}

fn is_userdb_snapshot_name(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .map_or(false, |n| n.ends_with(".userdb.txt"))
}

fn process_userdb(
    sync_dir: &Path,
    sync_dir_explicit: bool,
    data: &mut MigrateData,
    sources: &mut Vec<SourceReport>,
    warnings: &mut Vec<TopIssue>,
) -> (BTreeMap<(String, String), MergedDb>, MergeStats) {
    let mut stats = MergeStats::default();
    let mut merged: BTreeMap<(String, String), MergedDb> = BTreeMap::new();
    let mut files: Vec<PathBuf> = Vec::new();
    if sync_dir.is_dir() {
        let mut sub_dirs: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = fs::read_dir(sync_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_file() {
                    if is_userdb_snapshot_name(&p) {
                        files.push(p);
                    }
                } else if p.is_dir() {
                    sub_dirs.push(p);
                }
            }
        }
        sub_dirs.sort();
        for d in &sub_dirs {
            if let Ok(rd) = fs::read_dir(d) {
                let mut sub: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file() && is_userdb_snapshot_name(p))
                    .collect();
                sub.sort();
                files.extend(sub);
            }
        }
    } else if sync_dir_explicit {
        warnings.push(TopIssue {
            code: "sync-dir-missing".into(),
            source: sync_dir.to_string_lossy().to_string(),
            message: "指定的旧同步目录不存在（跳过 syncdir 旧快照）".into(),
        });
    }
    files.sort();
    files.dedup();

    let mut have_local = false;
    for f in &files {
        let rel = rel_path(sync_dir, f);
        let (mut rep, text) = open_source("userdb_snapshot", f, rel);
        let Some(text) = text else {
            sources.push(finish_source(rep));
            continue;
        };
        let entries = parse_db_snapshot(&text, &mut rep);
        stats.files += 1;
        stats.parsed += rep.parsed;
        stats.valid_entries += rep.imported;
        let local_batch = !have_local && !entries.is_empty();
        for e in &entries {
            match merge_db_entry(&mut merged, e, local_batch) {
                MergeHit::Inserted => {}
                MergeHit::Merged => stats.merged_rows += 1,
                MergeHit::IgnoredNeg => stats.ignored_new_negative += 1,
            }
        }
        if local_batch {
            have_local = true;
        }
        sources.push(finish_source(rep));
    }
    stats.unique = merged.len();
    stats.bad = stats.parsed.saturating_sub(stats.valid_entries);
    for m in merged.values() {
        let Some(ids) = parse_code_syllables(m.code.trim()) else {
            stats.invalid_code += 1;
            continue;
        };
        let norm = code_of(&ids);
        data.add_word_code(&m.word, &ids);
        if m.commits > 0 {
            let count = m.commits.min(u32::MAX as i64) as u32;
            let slot = data.words.entry((norm, m.word.clone())).or_insert(0);
            if count > *slot {
                *slot = count;
            }
            stats.mapped_words += 1;
        } else {
            data.erases.insert((norm, m.word.clone()));
            stats.mapped_erases += 1;
        }
    }
    (merged, stats)
}

fn process_pairs(
    kind: &'static str,
    path: &Path,
    rel: String,
    as_pin: bool,
    data: &mut MigrateData,
    lex: Option<&LexTextIndex>,
) -> SourceReport {
    let (mut rep, text) = open_source(kind, path, rel);
    let Some(text) = text else {
        return finish_source(rep);
    };
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        rep.parsed += 1;
        // 旧版 `load_pairs`：两列且均非空 → (拼写, 词)；否则整行作为无拼写的通配置顶/词
        let (sp, word): (String, String) = match t.split_once('\t') {
            Some((a, b)) if !a.trim().is_empty() && !b.trim().is_empty() => {
                (a.trim().to_string(), b.trim().to_string())
            }
            _ => (String::new(), t.to_string()),
        };
        let codes = resolve_spelling_codes(&sp, &word, lex, &data.word_codes);
        if codes.is_empty() {
            rep.unmapped += 1;
            continue;
        }
        let mut any_new = false;
        for ids in &codes {
            data.add_word_code(&word, ids);
            let key = (code_of(ids), word.clone());
            if as_pin {
                if data.pins.insert(key) {
                    any_new = true;
                }
            } else if let Some(c) = data.words.get_mut(&key) {
                if *c < 1 {
                    *c = 1;
                }
            } else {
                data.words.insert(key, 1);
                any_new = true;
            }
        }
        if any_new {
            rep.imported += 1;
        } else {
            rep.skipped += 1;
            rep.duplicates += 1;
        }
    }
    finish_source(rep)
}

fn process_phrases(path: &Path, rel: String, data: &mut MigrateData) -> SourceReport {
    let (mut rep, text) = open_source("phrases", path, rel);
    let Some(text) = text else {
        return finish_source(rep);
    };
    let mut valid: Vec<(String, String)> = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim_end_matches('\r');
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        rep.parsed += 1;
        let Some((code_raw, body_raw)) = t.split_once('\t') else {
            rep.push_bad_line(line_no, "missing-tab");
            continue;
        };
        let Some(code) = normalize_phrase_code(code_raw) else {
            rep.push_bad_line(line_no, "invalid-code");
            continue;
        };
        let Some(body) = normalize_phrase_text(body_raw) else {
            rep.push_bad_line(line_no, "invalid-text");
            continue;
        };
        if valid.iter().any(|(c, b)| *c == code && *b == body) {
            rep.skipped += 1;
            rep.duplicates += 1;
            continue;
        }
        valid.push((code, body));
    }
    if valid.len() > PHRASE_MAX {
        let drop = valid.len() - PHRASE_MAX;
        valid.drain(0..drop);
        rep.skipped += drop;
        rep.extra.push(("over_limit", drop.to_string()));
    }
    rep.imported += valid.len();
    data.phrases = valid;
    finish_source(rep)
}

fn process_userfreq(
    path: &Path,
    rel: String,
    data: &mut MigrateData,
    lex: Option<&LexTextIndex>,
) -> SourceReport {
    let (mut rep, text) = open_source("userfreq", path, rel);
    let Some(text) = text else {
        return finish_source(rep);
    };
    let mut freq: BTreeMap<String, u32> = BTreeMap::new();
    let mut zero_skips = 0usize;
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        rep.parsed += 1;
        let Some(tab) = line.find('\t') else {
            rep.push_bad_line(line_no, "missing-tab");
            continue;
        };
        let word = &line[..tab];
        let cnt_s = &line[tab + 1..];
        if word.is_empty() {
            rep.push_bad_line(line_no, "empty-word");
            continue;
        }
        let Ok(n) = cnt_s.trim().parse::<u32>() else {
            rep.push_bad_line(line_no, "bad-count");
            continue;
        };
        if n == 0 {
            rep.skipped += 1;
            zero_skips += 1;
            continue;
        }
        match freq.get_mut(word) {
            Some(old) => {
                rep.skipped += 1;
                rep.duplicates += 1;
                if n > *old {
                    *old = n;
                }
            }
            None => {
                freq.insert(word.to_string(), n);
            }
        }
    }
    let mut unmapped_samples: Vec<(String, u32)> = Vec::new();
    let mut erased_skips = 0usize;
    let mut single_words = 0usize;
    let mut single_demoted = 0usize;
    for (word, count) in &freq {
        let codes = resolve_word_codes(word, lex, &data.word_codes);
        if codes.is_empty() {
            rep.unmapped += 1;
            if unmapped_samples.len() < MIGRATE_MAX_UNMAPPED_SAMPLES {
                unmapped_samples.push((word.clone(), *count));
            }
            continue;
        }
        // 旧 userfreq 单字降权：整包频次不能以正常学习权重压过词典单字排序。
        // 计数压缩 16 倍，并记入 weak_words → 导入引擎为弱记录（无用户基线、加分 1/8）。
        let single = word.chars().count() == 1;
        let eff_count = if single {
            single_words += 1;
            demote_legacy_single_count(*count)
        } else {
            *count
        };
        let mut any_written = false;
        let mut any_erased = false;
        for ids in &codes {
            data.add_word_code(word, ids);
            let key = (code_of(ids), word.clone());
            if data.erases.contains(&key) {
                any_erased = true;
                continue;
            }
            let was_present = data.words.contains_key(&key);
            let slot = data.words.entry(key.clone()).or_insert(0);
            if eff_count > *slot {
                *slot = eff_count;
            }
            if single && !was_present {
                data.weak_words.insert((key.0, key.1));
                single_demoted += 1;
            }
            any_written = true;
        }
        if any_written {
            rep.imported += 1;
        } else if any_erased {
            rep.skipped += 1;
            erased_skips += 1;
        }
    }
    rep.extra.push(("zero_count", zero_skips.to_string()));
    rep.extra.push(("skipped_erased", erased_skips.to_string()));
    rep.extra.push(("unique_words", freq.len().to_string()));
    rep.extra.push(("single_char_words", single_words.to_string()));
    rep.extra.push(("single_char_demoted", single_demoted.to_string()));
    {
        let mut arr = String::from("[");
        for (i, (w, c)) in unmapped_samples.iter().enumerate() {
            if i > 0 {
                arr.push_str(", ");
            }
            arr.push_str(&format!(
                "{{\"word\": {}, \"count\": {}}}",
                json_escape(w),
                c
            ));
        }
        arr.push(']');
        rep.extra.push(("unmapped_samples", arr));
    }
    finish_source(rep)
}

fn process_suppressed(
    path: &Path,
    rel: String,
    data: &mut MigrateData,
    lex: Option<&LexTextIndex>,
) -> SourceReport {
    let (mut rep, text) = open_source("suppressed", path, rel);
    let Some(text) = text else {
        return finish_source(rep);
    };
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim_end_matches('\r');
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        rep.parsed += 1;
        let cols: Vec<&str> = t.split('\t').collect();
        if cols.len() < 2 {
            rep.push_bad_line(line_no, "columns<2");
            continue;
        }
        let sp = cols[0].trim();
        let word = cols[1].trim();
        if word.is_empty() {
            rep.push_bad_line(line_no, "empty-word");
            continue;
        }
        let sp_norm = if sp == "-" { "" } else { sp };
        let codes = resolve_spelling_codes(sp_norm, word, lex, &data.word_codes);
        if codes.is_empty() {
            rep.unmapped += 1;
            continue;
        }
        let mut any_new = false;
        for ids in &codes {
            data.add_word_code(word, ids);
            if data.erases.insert((code_of(ids), word.to_string())) {
                any_new = true;
            }
        }
        if any_new {
            rep.imported += 1;
        } else {
            rep.skipped += 1;
            rep.duplicates += 1;
        }
    }
    finish_source(rep)
}

fn render_merged_tsv(merged: &BTreeMap<(String, String), MergedDb>) -> String {
    let mut out = String::new();
    out.push_str("# 旧 userdb 快照合并结果（engine-compiler migrate 审计用，不直接导入引擎）\n");
    out.push_str("# 列：code<TAB>word<TAB>commits<TAB>dee<TAB>tick；commits<0 为旧版删除墓碑\n");
    out.push_str("# 合并规则同旧版 UserDbMerger：同键 |commits| 大者胜、dee（权重）/tick（时钟）取较大\n");
    out.push_str("code\tword\tcommits\tdee\ttick\n");
    for m in merged.values() {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            m.code.trim_end(),
            tsv_escape(&m.word),
            m.commits,
            m.dee,
            m.tick
        ));
    }
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn source_to_json(s: &SourceReport) -> String {
    let mut o = String::new();
    o.push_str("    {\n");
    o.push_str(&format!("      \"kind\": {},\n", json_escape(s.kind)));
    o.push_str(&format!("      \"path\": {},\n", json_escape(&s.path)));
    o.push_str(&format!("      \"status\": {},\n", json_escape(s.status)));
    o.push_str(&format!("      \"parsed\": {},\n", s.parsed));
    o.push_str(&format!("      \"imported\": {},\n", s.imported));
    o.push_str(&format!("      \"bad\": {},\n", s.bad));
    o.push_str(&format!("      \"skipped\": {},\n", s.skipped));
    o.push_str(&format!("      \"unmapped\": {},\n", s.unmapped));
    o.push_str(&format!("      \"duplicates\": {},\n", s.duplicates));
    o.push_str("      \"errors\": [");
    for (i, (code, msg)) in s.errors.iter().enumerate() {
        if i > 0 {
            o.push_str(", ");
        }
        o.push_str(&format!(
            "{{\"code\": {}, \"message\": {}}}",
            json_escape(code),
            json_escape(msg)
        ));
    }
    o.push_str("],\n");
    o.push_str("      \"bad_lines\": [");
    for (i, bl) in s.bad_lines.iter().enumerate() {
        if i > 0 {
            o.push_str(", ");
        }
        o.push_str(&format!(
            "{{\"line\": {}, \"reason\": {}}}",
            bl.line,
            json_escape(bl.reason)
        ));
    }
    o.push_str("],\n");
    o.push_str(&format!(
        "      \"bad_lines_truncated\": {}",
        s.bad_lines_truncated
    ));
    for (k, v) in &s.extra {
        o.push_str(&format!(",\n      {}: {}", json_escape(k), v));
    }
    o.push_str("\n    }");
    o
}

struct MigrateSummary {
    status: &'static str,
    words: usize,
    pins: usize,
    erases: usize,
    phrases: usize,
    bad_lines: usize,
    skipped: usize,
    unmapped: usize,
    duplicates: usize,
    words_overridden: usize,
    pins_overridden: usize,
    sources_ok: usize,
    sources_empty: usize,
    sources_missing: usize,
    sources_error: usize,
    self_check: Option<(usize, usize, usize, usize, usize, bool)>,
}

fn issues_to_json(issues: &[TopIssue]) -> String {
    let mut o = String::from("[");
    for (i, e) in issues.iter().enumerate() {
        if i > 0 {
            o.push_str(", ");
        }
        o.push_str(&format!(
            "{{\"code\": {}, \"source\": {}, \"message\": {}}}",
            json_escape(&e.code),
            json_escape(&e.source),
            json_escape(&e.message)
        ));
    }
    o.push(']');
    o
}

fn render_migrate_report(
    input: &Path,
    layout: &LegacyLayout,
    sync_dir: &Path,
    sync_explicit: bool,
    data_dir: Option<&Path>,
    sum: &MigrateSummary,
    merge: &MergeStats,
    sources: &[SourceReport],
    errors: &[TopIssue],
    warnings: &[TopIssue],
) -> String {
    let mut o = String::new();
    o.push_str("{\n");
    o.push_str(&format!("  \"tool\": {},\n", json_escape(TOOL)));
    o.push_str(&format!("  \"format\": {},\n", json_escape(MIGRATE_FMT)));
    o.push_str(&format!("  \"status\": {},\n", json_escape(sum.status)));
    o.push_str("  \"inputs\": {\n");
    o.push_str(&format!(
        "    \"legacy_user\": {},\n",
        json_escape(&input.display().to_string())
    ));
    o.push_str(&format!(
        "    \"data_home\": {},\n",
        json_escape(&layout.data_home.display().to_string())
    ));
    o.push_str(&format!(
        "    \"resolved_legacy_user\": {},\n",
        json_escape(&layout.legacy_user.display().to_string())
    ));
    o.push_str(&format!(
        "    \"legacy_syncdir\": {},\n",
        json_escape(&sync_dir.display().to_string())
    ));
    o.push_str(&format!(
        "    \"legacy_syncdir_explicit\": {},\n",
        sync_explicit
    ));
    match data_dir {
        Some(d) => o.push_str(&format!(
            "    \"data\": {}\n",
            json_escape(&d.display().to_string())
        )),
        None => o.push_str("    \"data\": null\n"),
    }
    o.push_str("  },\n");
    o.push_str("  \"outputs\": {\n");
    o.push_str(&format!(
        "    \"user_tsv\": {},\n",
        if sum.status == "ok" {
            json_escape("user.tsv")
        } else {
            "null".to_string()
        }
    ));
    o.push_str("    \"userdb_merged_tsv\": \"userdb-merged.tsv\",\n");
    o.push_str("    \"report_json\": \"migrate-report.json\"\n");
    o.push_str("  },\n");
    let total_imported = sum.words + sum.pins + sum.erases + sum.phrases;
    o.push_str("  \"counts\": {\n");
    o.push_str(&format!("    \"words\": {},\n", sum.words));
    o.push_str(&format!("    \"pins\": {},\n", sum.pins));
    o.push_str(&format!("    \"erases\": {},\n", sum.erases));
    o.push_str(&format!("    \"phrases\": {},\n", sum.phrases));
    o.push_str(&format!("    \"imported\": {},\n", total_imported));
    o.push_str(&format!("    \"bad_lines\": {},\n", sum.bad_lines));
    o.push_str(&format!("    \"skipped\": {},\n", sum.skipped));
    o.push_str(&format!("    \"unmapped\": {},\n", sum.unmapped));
    o.push_str(&format!("    \"duplicates\": {},\n", sum.duplicates));
    o.push_str(&format!(
        "    \"words_overridden_by_erase\": {},\n",
        sum.words_overridden
    ));
    o.push_str(&format!(
        "    \"pins_overridden_by_erase\": {},\n",
        sum.pins_overridden
    ));
    o.push_str(&format!("    \"sources_total\": {},\n", sources.len()));
    o.push_str(&format!("    \"sources_ok\": {},\n", sum.sources_ok));
    o.push_str(&format!("    \"sources_empty\": {},\n", sum.sources_empty));
    o.push_str(&format!(
        "    \"sources_missing\": {},\n",
        sum.sources_missing
    ));
    o.push_str(&format!(
        "    \"sources_error\": {}\n",
        sum.sources_error
    ));
    o.push_str("  },\n");
    match sum.self_check {
        Some((w, p, e, ph, sk, rt)) => {
            let ok = sk == 0
                && rt
                && w == sum.words
                && p == sum.pins
                && e == sum.erases
                && ph == sum.phrases;
            o.push_str("  \"self_check\": {\n");
            o.push_str(&format!("    \"words\": {},\n", w));
            o.push_str(&format!("    \"pins\": {},\n", p));
            o.push_str(&format!("    \"erased\": {},\n", e));
            o.push_str(&format!("    \"phrases\": {},\n", ph));
            o.push_str(&format!("    \"skipped\": {},\n", sk));
            o.push_str(&format!("    \"roundtrip\": {},\n", rt));
            o.push_str(&format!("    \"ok\": {}\n", ok));
            o.push_str("  },\n");
        }
        None => o.push_str("  \"self_check\": null,\n"),
    }
    o.push_str("  \"userdb_merge\": {\n");
    o.push_str(&format!("    \"files\": {},\n", merge.files));
    o.push_str(&format!("    \"parsed\": {},\n", merge.parsed));
    o.push_str(&format!("    \"bad\": {},\n", merge.bad));
    o.push_str(&format!("    \"valid_entries\": {},\n", merge.valid_entries));
    o.push_str(&format!("    \"unique\": {},\n", merge.unique));
    o.push_str(&format!("    \"merged_rows\": {},\n", merge.merged_rows));
    o.push_str(&format!(
        "    \"ignored_new_negative\": {},\n",
        merge.ignored_new_negative
    ));
    o.push_str(&format!("    \"invalid_code\": {},\n", merge.invalid_code));
    o.push_str(&format!("    \"mapped_words\": {},\n", merge.mapped_words));
    o.push_str(&format!("    \"mapped_erases\": {}\n", merge.mapped_erases));
    o.push_str("  },\n");
    o.push_str("  \"sources\": [\n");
    for (i, s) in sources.iter().enumerate() {
        o.push_str(&source_to_json(s));
        if i + 1 < sources.len() {
            o.push(',');
        }
        o.push('\n');
    }
    o.push_str("  ],\n");
    o.push_str(&format!("  \"errors\": {},\n", issues_to_json(errors)));
    o.push_str(&format!("  \"warnings\": {}\n", issues_to_json(warnings)));
    o.push_str("}\n");
    o
}

fn cmd_migrate(args: &[String]) -> Result<ExitCode, String> {
    let legacy_user_arg = flag(args, "--legacy-user").ok_or_else(|| {
        "migrate 需要 --legacy-user <dir>（旧版用户目录，或旧 Zime 数据根）".to_string()
    })?;
    let out_arg = flag(args, "--out").ok_or_else(|| "migrate 需要 --out <dir>".to_string())?;
    let input = Path::new(legacy_user_arg);
    if !input.is_dir() {
        return Err(format!(
            "legacy-user-dir-missing: 目录不存在 {}",
            input.display()
        ));
    }
    let out_dir = Path::new(out_arg);
    if out_dir.exists() && !out_dir.is_dir() {
        return Err(format!(
            "out-not-dir: 输出路径不是目录 {}",
            out_dir.display()
        ));
    }
    let layout = resolve_legacy_layout(input);
    let sync_explicit = flag(args, "--legacy-syncdir");
    let sync_dir = match sync_explicit {
        Some(s) => PathBuf::from(s),
        None => layout.data_home.join(legacy_engine_dir()).join("sync"),
    };
    let data_dir = flag(args, "--data").map(PathBuf::from);

    let mut warnings: Vec<TopIssue> = Vec::new();
    let lex = match &data_dir {
        Some(d) => match LexTextIndex::open(d) {
            Ok(l) => Some(l),
            Err(e) => {
                warnings.push(TopIssue {
                    code: "data-lex-unavailable".into(),
                    source: d.to_string_lossy().to_string(),
                    message: format!(
                        "无法建立词典读音索引（词文本映射将只用旧数据里的拼写）：{e}"
                    ),
                });
                None
            }
        },
        None => None,
    };

    // 本地 LevelDB userdb 目录不能直接读，提示需先用旧版同步生成 *.userdb.txt 快照
    if let Ok(rd) = fs::read_dir(&layout.legacy_user) {
        let mut n = 0usize;
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir()
                && p.file_name()
                    .map_or(false, |n| n.to_string_lossy().ends_with(".userdb"))
            {
                n += 1;
            }
        }
        if n > 0 {
            warnings.push(TopIssue {
                code: "local-userdb-skipped".into(),
                source: layout.legacy_user.to_string_lossy().to_string(),
                message: format!(
                    "发现 {n} 个本地 LevelDB userdb 目录；迁移只读旧 syncdir 的 *.userdb.txt 快照，请先运行旧版同步"
                ),
            });
        }
    }

    let mut data = MigrateData::default();
    let mut sources: Vec<SourceReport> = Vec::new();

    // 1) 旧 userdb 快照（syncdir；按路径排序合并，规则同旧版 UserDbMerger）
    let (merged, merge_stats) = process_userdb(
        &sync_dir,
        sync_explicit.is_some(),
        &mut data,
        &mut sources,
        &mut warnings,
    );
    // 2) 旧置顶 / 自定义词库（作为置顶）/ 自造词（作为已学词）
    let pinned_path = layout.data_home.join("pinned.tsv");
    sources.push(process_pairs(
        "pinned",
        &pinned_path,
        rel_path(&layout.data_home, &pinned_path),
        true,
        &mut data,
        lex.as_ref(),
    ));
    let custom_path = layout.data_home.join("custom_words.tsv");
    sources.push(process_pairs(
        "custom_words",
        &custom_path,
        rel_path(&layout.data_home, &custom_path),
        true,
        &mut data,
        lex.as_ref(),
    ));
    let learned_path = layout.data_home.join("learned_words.tsv");
    sources.push(process_pairs(
        "learned_words",
        &learned_path,
        rel_path(&layout.data_home, &learned_path),
        false,
        &mut data,
        lex.as_ref(),
    ));
    // 3) 自定义短语
    let phrases_path = layout.data_home.join("phrases.tsv");
    sources.push(process_phrases(
        &phrases_path,
        rel_path(&layout.data_home, &phrases_path),
        &mut data,
    ));
    // 4) 旧词频（word → count；与 userdb 次数取较大）
    let freq_path = layout.data_home.join("userfreq.tsv");
    sources.push(process_userfreq(
        &freq_path,
        rel_path(&layout.data_home, &freq_path),
        &mut data,
        lex.as_ref(),
    ));
    // 5) 旧「不再提示 / 降权」记录（映射为删除墓碑；最后处理以便通配拼写可借助前面收集的读音）
    let sup_path = layout.data_home.join("suppressed.tsv");
    sources.push(process_suppressed(
        &sup_path,
        rel_path(&layout.data_home, &sup_path),
        &mut data,
        lex.as_ref(),
    ));

    // 墓碑优先：删除词/降权词不进已学词与置顶表（只留 erase 行）
    let mut words_overridden = 0usize;
    let mut pins_overridden = 0usize;
    let erase_keys: Vec<(String, String)> = data.erases.iter().cloned().collect();
    for k in &erase_keys {
        if data.words.remove(k).is_some() {
            words_overridden += 1;
        }
        if data.pins.remove(k) {
            pins_overridden += 1;
        }
    }

    // 构造引擎用户层并导出 TSV v1（与 Session::export_user_tsv 完全同一实现）
    let overlay = UserOverlay::new();
    for ((code, word), count) in &data.words {
        let ids = parse_code_syllables(code)
            .ok_or_else(|| format!("内部错误：规范码无法解析 {code:?}"))?;
        if data.weak_words.contains(&(code.clone(), word.clone())) {
            overlay.merge_record_weak(&ids, word, (*count).max(1));
        } else {
            overlay.merge_record(&ids, word, (*count).max(1));
        }
    }
    for (code, word) in &data.pins {
        let ids = parse_code_syllables(code)
            .ok_or_else(|| format!("内部错误：规范码无法解析 {code:?}"))?;
        overlay.pin(&ids, word);
    }
    for (code, word) in &data.erases {
        let ids = parse_code_syllables(code)
            .ok_or_else(|| format!("内部错误：规范码无法解析 {code:?}"))?;
        overlay.erase(&ids, word);
    }
    for (code, body) in &data.phrases {
        if let Err(e) = overlay.add_phrase(code, body) {
            return Err(format!("内部错误：短语未通过引擎校验（{e}）"));
        }
    }
    let tsv = overlay.export_tsv();
    let total_imported =
        data.words.len() + data.pins.len() + data.erases.len() + data.phrases.len();

    let mut self_check = None;
    if total_imported > 0 {
        let check_ov = UserOverlay::new();
        let rep = check_ov
            .import_tsv(&tsv)
            .map_err(|e| format!("内部错误：迁移产物自检导入失败：{e}"))?;
        let roundtrip = check_ov.export_tsv() == tsv;
        let ok = rep.skipped == 0
            && rep.words == data.words.len()
            && rep.pins == data.pins.len()
            && rep.erased == data.erases.len()
            && rep.phrases == data.phrases.len()
            && roundtrip;
        if !ok {
            return Err(format!(
                "内部错误：迁移产物自检不一致（期望 words={} pins={} erases={} phrases={}，导入得到 words={} pins={} erased={} phrases={} skipped={} roundtrip={}）",
                data.words.len(),
                data.pins.len(),
                data.erases.len(),
                data.phrases.len(),
                rep.words,
                rep.pins,
                rep.erased,
                rep.phrases,
                rep.skipped,
                roundtrip
            ));
        }
        self_check = Some((
            rep.words,
            rep.pins,
            rep.erased,
            rep.phrases,
            rep.skipped,
            roundtrip,
        ));
    }

    let mut errors: Vec<TopIssue> = Vec::new();
    for s in &sources {
        for (code, msg) in &s.errors {
            errors.push(TopIssue {
                code: code.clone(),
                source: s.path.clone(),
                message: msg.clone(),
            });
        }
    }
    let status: &'static str = if total_imported > 0 {
        "ok"
    } else if errors.is_empty() {
        "empty"
    } else {
        "error"
    };
    if status == "empty" {
        errors.push(TopIssue {
            code: "empty-input".into(),
            source: "migrate".into(),
            message: "旧数据目录中没有可迁移的条目（空文件、仅注释或没有旧数据文件）".into(),
        });
    }

    let bad_lines: usize = sources.iter().map(|s| s.bad).sum();
    let skipped: usize = sources.iter().map(|s| s.skipped).sum();
    let unmapped: usize = sources.iter().map(|s| s.unmapped).sum();
    let duplicates: usize = sources.iter().map(|s| s.duplicates).sum();
    let mut sources_ok = 0usize;
    let mut sources_empty = 0usize;
    let mut sources_missing = 0usize;
    let mut sources_error = 0usize;
    for s in &sources {
        match s.status {
            "ok" => sources_ok += 1,
            "empty" => sources_empty += 1,
            "missing" => sources_missing += 1,
            _ => sources_error += 1,
        }
    }
    let sum = MigrateSummary {
        status,
        words: data.words.len(),
        pins: data.pins.len(),
        erases: data.erases.len(),
        phrases: data.phrases.len(),
        bad_lines,
        skipped,
        unmapped,
        duplicates,
        words_overridden,
        pins_overridden,
        sources_ok,
        sources_empty,
        sources_missing,
        sources_error,
        self_check,
    };

    fs::create_dir_all(out_dir)
        .map_err(|e| format!("创建输出目录 {} 失败：{e}", out_dir.display()))?;
    if status == "ok" {
        fs::write(out_dir.join("user.tsv"), tsv.as_bytes())
            .map_err(|e| format!("写 user.tsv 失败：{e}"))?;
    }
    fs::write(out_dir.join("userdb-merged.tsv"), render_merged_tsv(&merged).as_bytes())
        .map_err(|e| format!("写 userdb-merged.tsv 失败：{e}"))?;
    let report = render_migrate_report(
        input,
        &layout,
        &sync_dir,
        sync_explicit.is_some(),
        data_dir.as_deref(),
        &sum,
        &merge_stats,
        &sources,
        &errors,
        &warnings,
    );
    fs::write(out_dir.join("migrate-report.json"), report.as_bytes())
        .map_err(|e| format!("写 migrate-report.json 失败：{e}"))?;

    let out_display = out_dir.display();
    match status {
        "ok" => {
            println!(
                "OK migrate words={} pins={} erases={} phrases={} bad_lines={} skipped={} unmapped={} out={}",
                sum.words,
                sum.pins,
                sum.erases,
                sum.phrases,
                sum.bad_lines,
                sum.skipped,
                sum.unmapped,
                out_display
            );
            Ok(ExitCode::SUCCESS)
        }
        "empty" => {
            eprintln!(
                "engine-compiler: empty-input: {}",
                errors
                    .last()
                    .map(|e| e.message.as_str())
                    .unwrap_or("没有可迁移的旧数据条目")
            );
            println!("EMPTY migrate out={out_display}");
            Ok(ExitCode::from(2))
        }
        _ => {
            let (code, msg) = errors
                .first()
                .map(|e| (e.code.clone(), e.message.clone()))
                .unwrap_or_else(|| ("no-usable-input".into(), "没有可用输入".into()));
            eprintln!("engine-compiler: {code}: {msg}");
            println!("ERROR migrate errors={} out={out_display}", errors.len());
            Ok(ExitCode::from(3))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real_shared() -> PathBuf {
        Path::new("C:/Program Files/Zime")
            .join(legacy_engine_dir())
            .join("shared")
    }

    const SAMPLE: &str = "\
# 标点符号
punctuator:
  digit_separators: \",.:\"  # 数字分隔
  full_shape:
    ' ' : { commit: '　' }
    ',' : { commit: ， }
    '<' : [ 《, 〈, «, ‹ ]
    '''' : { pair: [ '‘', '’' ] }
    '\\' : [ 、, ＼ ]
    '|' : [ ·, ｜, '§', '¦' ]
    '$' : [ ￥, '$', '€', '£', '¥', '¢', '¤' ]
    '(' : （
    '^' : { commit: …… }
  half_shape:
    '$' : '¥'
    '\"' : { pair: [ '“', '”' ] }
    '|' : '|'
recognizer:
  patterns:
    email: \"^[A-Za-z].*$\"
";

    #[test]
    fn parse_keys_and_values() {
        let (k, v) = split_yaml_pair("'''' : { pair: [ '‘', '’' ] }").unwrap();
        assert_eq!(k, "'");
        assert_eq!(
            parse_punct_value(v).unwrap(),
            (vec!["‘".to_string(), "’".to_string()], true)
        );
        let (k, v) = split_yaml_pair("'\\' : [ 、, ＼ ]").unwrap();
        assert_eq!(k, "\\");
        assert_eq!(
            parse_punct_value(v).unwrap(),
            (vec!["、".to_string(), "＼".to_string()], false)
        );
        let (k, v) = split_yaml_pair("' ' : { commit: '　' }").unwrap();
        assert_eq!(k, " ");
        assert_eq!(
            parse_punct_value(v).unwrap(),
            (vec!["　".to_string()], false)
        );
        let (_, v) = split_yaml_pair("'$' : [ ￥, '$', '€', '£', '¥', '¢', '¤' ]").unwrap();
        assert_eq!(parse_punct_value(v).unwrap().0.len(), 7);
        assert_eq!(
            parse_punct_value("（").unwrap(),
            (vec!["（".to_string()], false)
        );
        assert_eq!(
            parse_punct_value("'$'").unwrap(),
            (vec!["$".to_string()], false)
        );
    }

    #[test]
    fn parse_tables_and_encode() {
        let (full, half) = parse_default_text(SAMPLE, "sample").unwrap();
        assert_eq!(full.len(), 9);
        assert_eq!(half.len(), 3);
        assert_eq!(full[0].key, " ");
        assert_eq!(full[3].key, "'");
        assert!(full[3].pair);
        assert_eq!(full[3].cands, vec!["‘".to_string(), "’".to_string()]);
        assert_eq!(
            full[5].cands,
            vec!["·".to_string(), "｜".to_string(), "§".to_string(), "¦".to_string()]
        );
        assert!(!full[5].pair);
        assert_eq!(half[1].key, "\"");
        assert!(half[1].pair);
        let bytes = encode_punct(&full, &half);
        assert_eq!(&bytes[0..4], b"ZPNC");
        assert_eq!(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]), 1);
        assert_eq!(
            u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            9
        );
        // 真实 default.yaml 存在时：两表条目数（顺序与源文件一致）
        let shared = real_shared();
        let real = shared.join("default.yaml");
        if real.is_file() {
            let (f, h) = parse_default_punctuator(&shared)
                .unwrap()
                .unwrap();
            assert_eq!((f.len(), h.len()), (33, 32), "default.yaml 标点表条目数变更");
            assert_eq!(f[0].key, " ");
            assert_eq!(f[0].cands, vec!["　".to_string()]);
            assert_eq!(h[0].key, ",");
            assert_eq!(h[0].cands, vec!["，".to_string()]);
        }
    }

    #[test]
    fn parse_symbols_tsv_and_encode() {
        let sample = "# comment\n\nsi\t4️⃣\t④\t肆\nok\t👌\n";
        let groups = parse_symbols_tsv(sample).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].code, "si");
        assert_eq!(groups[0].items, vec!["4️⃣", "④", "肆"]);
        assert_eq!(groups[1].items, vec!["👌"]);
        assert!(parse_symbols_tsv("# only\n").unwrap().is_empty());
        assert!(parse_symbols_tsv("dup\ta\ndup\tb\n").is_err());
        assert!(parse_symbols_tsv("nocand\n").is_err());
        assert!(parse_symbols_tsv("\tx\n").is_err());

        let cats = vec![SymCategoryOut {
            key: "vfh".into(),
            title: "符号".into(),
            items: vec!["©".into(), "®".into()],
        }];
        let bytes = encode_symbols(&groups, &cats).unwrap();
        assert_eq!(&bytes[0..4], &engine_core::symbols::SYMBOLS_MAGIC);
        assert_eq!(
            u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            engine_core::symbols::SYMBOLS_VERSION
        );
        assert_eq!(
            u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            2
        );
        // 真实 symbols.tsv 存在时：49 组
        if let Some(dir) = resolve_assets(None) {
            let p = dir.join("symbols").join("symbols.tsv");
            if p.is_file() {
                let real = parse_symbols_tsv(&fs::read_to_string(&p).unwrap()).unwrap();
                assert_eq!(real.len(), 49, "symbols.tsv 符号码组数变更");
                let si = real.iter().find(|g| g.code == "si").unwrap();
                assert_eq!(si.items, vec!["4️⃣", "④", "❹", "㊃", "肆", "亖"]);
            }
        }
    }

    #[test]
    fn parse_symbols_v_titles_and_special_rows() {
        let sample = concat!(
            "symbols:\n",
            "  'vhelp': [\"va-Z(字母变体)\",\"v0-9(数字变体)\",\"vfh(符号)\",\"vyou(右箭头)\"]\n",
            "  'vlist': [\"va-Z(字母变体)\"]\n",
            "  'vfh': [ ©, ® ]\n",
            "  'vS': [Ś, ẞ, ]\n",
            "  'vcmd': [⌘] # 单个的可以不加[]\n",
            "  'vyou': [→, ➡️, 'V 友']\n",
            "  'va': [ā, á]\n",
            "  'v0': [零, 〇]\n",
            "  'vcuo': [✗, ✘]\n",
        );
        let cats = parse_symbols_v(sample).unwrap();
        assert_eq!(cats.len(), 7);
        assert_eq!(cats[0].key, "vfh");
        assert_eq!(cats[0].title, "符号");
        assert_eq!(cats[0].items, vec!["©", "®"]);
        // 尾逗号空项被忽略
        assert_eq!(cats[1].key, "vS");
        assert_eq!(cats[1].title, "字母变体");
        assert_eq!(cats[1].items.len(), 2);
        // 行尾注释被剥离、单元素方括号
        assert_eq!(cats[2].key, "vcmd");
        assert_eq!(cats[2].title, "vcmd");
        assert_eq!(cats[2].items, vec!["⌘"]);
        // 单引号包裹的条目去引号（保留内部空格）
        assert_eq!(cats[3].items, vec!["→", "➡️", "V 友"]);
        assert_eq!(cats[3].title, "右箭头");
        assert_eq!(cats[4].title, "字母变体");
        assert_eq!(cats[5].title, "数字变体");

        assert!(help_pattern_matches("v0-9", "v9"));
        assert!(!help_pattern_matches("v0-9", "v10"));
        assert!(help_pattern_matches("va-Z", "vS"));
        assert!(!help_pattern_matches("va-Z", "vcuo"));

        // Emoji 表解析与编码
        let rows = parse_emoji_txt("# head\n微笑\t微笑 😊\n你好\t你好 👋\n微笑\t微笑 😄\n");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], ("你好".to_string(), "你好 👋".to_string()));
        assert_eq!(rows[1], ("微笑".to_string(), "微笑 😄".to_string()));
        let bytes = encode_emoji(&rows).unwrap();
        assert_eq!(&bytes[0..4], &engine_core::symbols::EMOJI_MAGIC);
        assert_eq!(
            u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            engine_core::symbols::EMOJI_VERSION
        );
        assert_eq!(
            u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            2
        );
        // v2：偏移表紧随头部，依次指向两条记录（键升序：「你好」<「微笑」）
        let off0 = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        let off1 = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
        assert_eq!(off0, 20);
        assert!(off1 > off0 && off1 < bytes.len());
        assert_eq!(&bytes[off0..off0 + 5], &[6, 0, 0xe4, 0xbd, 0xa0]);

        // 真实数据存在时：264 类 / 4826 条目；emoji.txt 4857 行
        let shared = real_shared();
        let sv = shared.join("symbols_v.yaml");
        if sv.is_file() {
            let real = parse_symbols_v(&fs::read_to_string(&sv).unwrap()).unwrap();
            let items: usize = real.iter().map(|c| c.items.len()).sum();
            assert_eq!((real.len(), items), (264, 4826), "symbols_v.yaml 分类/条目数变更");
            let get = |k: &str| real.iter().find(|c| c.key == k).unwrap();
            assert_eq!(get("vfh").title, "符号");
            assert_eq!(get("v1").title, "数字变体");
            assert_eq!(get("va").title, "字母变体");
            assert_eq!(get("vcmd").items, vec!["⌘"]);
            assert_eq!(get("vyou").items, vec!["→", "➡️", "V 友"]);
            assert_eq!(get("vcuo").title, "vcuo");
        }
        let em = shared.join("opencc").join("emoji.txt");
        if em.is_file() {
            let rows = parse_emoji_txt(&fs::read_to_string(&em).unwrap());
            assert_eq!(rows.len(), 4857, "opencc/emoji.txt 条数变更");
        }
    }

    #[test]
    fn parse_english_dict_and_mix_tables() {
        let dict_sample = concat!(
            "# head\n",
            "---\n",
            "name: en\n",
            "...\n",
            "ok\tok\n",
            "OK\tOK\n",
            "iPhone\tiPhone\t999\n",
            "iPhone 18 Pro\tiPhone\t3\n",
            "iPhone\tiPhone\n",
            "README.md\tREADME.md\n",
            "he'll\thell\t2\n",
            "he'll\thell\t1\n",
            "AA\tAA\n",
        );
        let mut map = BTreeMap::new();
        parse_en_dict_text(dict_sample, &mut map);
        assert_eq!(map[&("ok".into(), "OK".into())], 1);
        assert_eq!(map[&("ok".into(), "ok".into())], 1);
        assert_eq!(map[&("iphone".into(), "iPhone".into())], 999);
        assert_eq!(map[&("iphone".into(), "iPhone 18 Pro".into())], 3);
        assert_eq!(map[&("hell".into(), "he'll".into())], 2); // 同（码, 词）取最大权重
        assert!(!map.contains_key(&("readme.md".into(), "README.md".into()))); // 非字母码丢弃
        assert!(map.contains_key(&("aa".into(), "AA".into())));

        let mix_sample = concat!(
            "# Sample table\n",
            "#@/db_name\tcn_en.txt\n",
            "# 此行之后不能写注释\n",
            "X光\tXguang\n",
            "X光\txguang\n",
            "T恤\tTxu\n",
            "T恤\ttxu\n",
            "OK吗\tokma\n",
            "OK嘛\tokma\n",
        );
        let mix = parse_cn_en_text(mix_sample);
        assert_eq!(
            mix,
            vec![
                ("okma".into(), "OK吗".into()),
                ("okma".into(), "OK嘛".into()),
                ("txu".into(), "T恤".into()),
                ("xguang".into(), "X光".into()),
            ]
        );

        // 编码头与布局
        let eng = vec![
            EngEntryOut {
                key: "ok".into(),
                text: "OK".into(),
                weight: 1,
            },
            EngEntryOut {
                key: "ok".into(),
                text: "ok".into(),
                weight: 1,
            },
        ];
        let bytes = encode_english(&eng, &[(0, mix.clone())]).unwrap();
        assert_eq!(&bytes[0..4], engine_core::english::ENGLISH_MAGIC);
        assert_eq!(
            u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            engine_core::english::ENGLISH_VERSION
        );
        assert_eq!(
            u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            2
        ); // n_eng
        assert_eq!(
            u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
            1
        ); // 1 个混输 section
        assert_eq!(bytes[24], 0); // codec tag = 全拼

        // 真实数据存在时：23,368 条 / 22,899 键；混输 4 套各 513 键
        let shared = real_shared();
        if shared.join("en_dicts").join("en.dict.yaml").is_file() {
            let mut real = BTreeMap::new();
            for f in ["en.dict.yaml", "en_ext.dict.yaml"] {
                let p = shared.join("en_dicts").join(f);
                if p.is_file() {
                    parse_en_dict_text(&fs::read_to_string(&p).unwrap(), &mut real);
                }
            }
            let keys: BTreeSet<&String> = real.keys().map(|(k, _)| k).collect();
            assert_eq!((real.len(), keys.len()), (23368, 22899), "英文词表条目/键数变更");
            assert_eq!(real[&("iphone".to_string(), "iPhone".to_string())], 999);
            assert_eq!(real[&("macos".to_string(), "macOS".to_string())], 999);
            assert_eq!(real[&("ios".to_string(), "iOS".to_string())], 100);
            for (f, want) in [
                ("cn_en.txt", "xguang"),
                ("cn_en_double_pinyin.txt", "xgd"),
                ("cn_en_mspy.txt", "xgd"),
                ("cn_en_flypy.txt", "xgl"),
            ] {
                let p = shared.join("en_dicts").join(f);
                if p.is_file() {
                    let rows = parse_cn_en_text(&fs::read_to_string(&p).unwrap());
                    let mkeys: BTreeSet<&String> = rows.iter().map(|(k, _)| k).collect();
                    assert_eq!(mkeys.len(), 513, "{f} 混输键数变更");
                    assert!(
                        rows.iter().any(|(k, t)| k == want && t == "X光"),
                        "{f} 缺 X光→{want}"
                    );
                    assert_eq!(
                        rows.iter()
                            .filter(|(k, _)| k == "okma")
                            .map(|(_, t)| t.as_str())
                            .collect::<Vec<_>>(),
                        vec!["OK吗", "OK嘛"]
                    );
                }
            }
        }
    }

    #[test]
    fn parse_opencc_and_encode_traditional() {
        // 注释/空行/多值取首选；输出按 key 字节序
        let rows = parse_opencc_dict("# c\n\n国\t國\n发\t發 髮\n头\t頭\n");
        let pairs: Vec<(&str, &str)> =
            rows.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(pairs, vec![("发", "發"), ("国", "國"), ("头", "頭")]);
        // 空值/坏行忽略
        let rows = parse_opencc_dict("行\t\n\t值\n无列\n好\t好\n");
        assert_eq!(rows, vec![("好".to_string(), "好".to_string())]);

        let chars = parse_opencc_dict("头\t頭\n国\t國\n");
        let phrases = parse_opencc_dict("中国\t中國\n头发\t頭髮\n");
        let bytes = encode_traditional(&chars, &phrases).unwrap();
        assert_eq!(&bytes[0..4], engine_core::traditional::TRADITIONAL_MAGIC);
        assert_eq!(
            u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            engine_core::traditional::TRADITIONAL_VERSION
        );
        let st = engine_core::traditional::stats(&bytes).unwrap();
        assert_eq!((st.chars, st.phrases, st.buckets), (2, 2, 2));
        // 短语表键须 ≥2 字符；单字表键须单字符
        assert!(encode_traditional(&[("中国".into(), "中國".into())], &[]).is_err());
        assert!(encode_traditional(&[], &[("中".into(), "中".into())]).is_err());

        // 真实资源：4,013 单字 / 49,313 短语（s2t 首选值）
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/opencc");
        let cp = dir.join("STCharacters.txt");
        let pp = dir.join("STPhrases.txt");
        if cp.is_file() && pp.is_file() {
            let ch = parse_opencc_dict(&fs::read_to_string(&cp).unwrap());
            let ph = parse_opencc_dict(&fs::read_to_string(&pp).unwrap());
            assert_eq!(ch.len(), 4013, "STCharacters 条数变更");
            assert_eq!(ph.len(), 49313, "STPhrases 条数变更");
            let real = encode_traditional(&ch, &ph).unwrap();
            let st = engine_core::traditional::stats(&real).unwrap();
            assert_eq!((st.chars, st.phrases), (4013, 49313));
            assert!(st.buckets > 0 && st.buckets <= 49313);
            // 抽查首选值
            assert_eq!(
                ch.iter().find(|(k, _)| k == "国").map(|(_, v)| v.as_str()),
                Some("國")
            );
            assert_eq!(
                ph.iter().find(|(k, _)| k == "头发").map(|(_, v)| v.as_str()),
                Some("頭髮")
            );
        }
    }

    #[test]
    fn encode_abbrev_groups_and_sorts() {
        let id = |s: &str| syllable_id(s).unwrap();
        // 三个词典键：zhong guo 与 zi ge 都映射到缩写码 "zg"，zeng 映射到 "z"
        let keys = vec![
            KeyPlan {
                ids: vec![id("zhong"), id("guo")],
                entry_start: 0,
                entry_len: 2,
            },
            KeyPlan {
                ids: vec![id("zi"), id("ge")],
                entry_start: 2,
                entry_len: 1,
            },
            KeyPlan {
                ids: vec![id("zeng")],
                entry_start: 3,
                entry_len: 1,
            },
        ];
        let entries = vec![(0u32, 100i32), (1, 100), (3, 100), (2, 80)];
        // words: id 0 中国、1 种过、2 增（单字）、3 这个
        let words: Vec<(String, bool)> = vec![
            ("中国".into(), false),
            ("种过".into(), false),
            ("增".into(), true),
            ("这个".into(), false),
        ];
        let bytes = encode_abbrev(&keys, &entries, &words, None, None).unwrap();
        assert_eq!(&bytes[0..4], engine_core::abbrev::ABBREV_MAGIC);
        let u32_at = |off: usize| {
            u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
        };
        let u16_at =
            |off: usize| u16::from_le_bytes([bytes[off], bytes[off + 1]]);
        assert_eq!(u32_at(4), engine_core::abbrev::ABBREV_VERSION);
        assert_eq!(u32_at(8), 2); // n_keys
        assert_eq!(u32_at(12), 4); // n_entries
        let key_off = u32_at(16) as usize;
        let entry_off = u32_at(20) as usize;
        let st = engine_core::abbrev::stats(&bytes).unwrap();
        assert_eq!((st.keys, st.entries), (2, 4));
        // key 记录按字节序："z" 在前、"zg" 在后
        let (k0, k1) = (key_off, key_off + 16);
        assert_eq!(u16_at(k0 + 4) as usize, 1);
        let s0 = u32_at(k0) as usize;
        assert_eq!(&bytes[s0..s0 + 1], b"z");
        assert_eq!(u32_at(k0 + 8), 0);
        assert_eq!(u32_at(k0 + 12), 1);
        assert_eq!(u16_at(k1 + 4) as usize, 2);
        let s1 = u32_at(k1) as usize;
        assert_eq!(&bytes[s1..s1 + 2], b"zg");
        assert_eq!(u32_at(k1 + 8), 1);
        assert_eq!(u32_at(k1 + 12), 3);
        // 组内顺序："z" 为增；"zg" 同分按词文本字节序（中国 < 种过 < 这个）
        let e = |i: usize| {
            let off = entry_off + i * 12;
            (u32_at(off), u32_at(off + 4) as i32, u32_at(off + 8))
        };
        assert_eq!(e(0), (2, 80, 2));
        assert_eq!(e(1), (0, 100, 0));
        assert_eq!(e(2), (1, 100, 0));
        assert_eq!(e(3), (3, 100, 1));
        // 条目范围越界 → 结构化错误
        let bad = vec![KeyPlan {
            ids: vec![id("zhong")],
            entry_start: 5,
            entry_len: 2,
        }];
        assert!(encode_abbrev(&bad, &[(0, 1)], &words, None, None).is_err());
    }
}
