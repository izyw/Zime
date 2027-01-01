//! 候选流水线（全拼切分 — 词图整句 — 前缀词/句 — 用户覆盖层 — 模糊音派生；
//! 简拼/纠错/英文/日期/短语/符号/Emoji/简繁/置顶/过滤已并入本模块）。
//! `SessionOptions` 各开关均已实装：分页在 session 层；`show_raw` 只影响预编辑展示。
//!
//! 排序口径（api-v0 §5）：词图节点分之和，单字为兜底边。
//! - 词条边：`edge_score = ln(权重) - WORD_EDGE_PENALTY`；
//! - 单字边：`edge_score = ln(单字权重) - CHAR_EDGE_PENALTY`（单字只是兜底，远低于词边）；
//! - 纯单字整句（路径中没有任何多字词边）再扣 `PURE_CHAR_SENTENCE_PENALTY`；
//! - 部分提交候选（只覆盖输入前缀）每剩余一个音节扣 `UNCOVERED_SYLLABLE_PENALTY`，
//!   并且只允许落在“最小音节数切分”的音节边界上（避免把 `shijie` 切成 `shi+ji+e`
//!   后把 `实际` 当成合法前缀候选）；
//! - 模糊命中（每条词边最多替换 1 个音节，见 `pinyin::fuzzy`）每替换一个音节扣
//!   `FUZZY_SYLLABLE_PENALTY`，且不享受整词精确命中加成；
//! - 整词精确命中（词典边恰覆盖整串且 `hit.cost == 0`）：2–3 音节加 `EXACT_WORD_BONUS`，
//!   ≥4 音节长词按音节数加 `exact_long_word_bonus`（`EXACT_LONG_WORD_MIN_SYLLABLES`）。

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::data::{Lex, Lookup, Schema, Workspace};
use crate::pinyin;
use crate::pinyin::fuzzy::FuzzyTable;
use crate::rank::{
    cmp_candidates, edge_score, exact_long_word_bonus, ENGLISH_EXACT_BASE, ENGLISH_PREFIX_BASE,
    ASSEMBLED_MAX_SYLLABLES, EXACT_LONG_WORD_MIN_SYLLABLES, EXACT_WORD_BONUS, EXTRA_SYLLABLE_PENALTY,
    FUZZY_SYLLABLE_PENALTY, INCOMPLETE_PREFIX_PENALTY, INCOMPLETE_TAIL_PENALTY,
    INCOMPLETE_TAIL_PENALTY_HARD, MIXED_BASE_SCORE, PHRASE_BASE_SCORE, PIN_BOOST,
    PURE_CHAR_SENTENCE_PENALTY, SINGLE_LETTER_BOOST,
    TAIL_COMPLETE_FRONT_LIMIT, TAIL_COMPLETE_MIN_BASE, TAIL_COMPLETE_OVERFLOW_PENALTY,
    UNCOVERED_SYLLABLE_PENALTY,
};
use crate::types::{
    Candidate, CandidateKind, CandidateSource, CodecKind, ExternalContext, Score, SessionOptions,
    Span,
};
use crate::user::{user_base_score, UserOverlay, UserRecord};

/// 候选流上限（超过后流截断，分页自然表现为 has_next=false）。
/// 384 = 单音节中文词典（最多 141）+ 短输入英文前缀补全 320 + 符号/其他余量，
/// 保证短输入候选池宽于旧引擎基线（旧版 30 页扫描 217、完整扫描 322）且中文完整在前。
pub const MAX_STREAM: usize = 384;
/// 单条词边允许的最大音节数（长词覆盖足够；避免长输入下 O(k*L) 查询太宽）。
pub const MAX_WORD_SYLLABLES: usize = 12;
/// 每条切分路径在每个位置保留的路径数。
const SYLLABLE_PATHS: usize = 8;
/// 单音节输入直接列出的词典条目上限（P2 C8：覆盖 8105 字表同音字数最多的音节，
/// 最大为 `yi` 141 字，留余量 160；单音节输入因此可翻页选到该音节全部单字）。
/// 多音节输入的首音节（`j == 1` 单字前缀）同样按此上限全量列出
/// （P2 C8 逐字选：任意 ≥2 音节输入都能先选首音节的任意单字，消耗首音节后递归下一音节）；
/// 多音节输入前缀（`j > 1`）直接在输入流里列出的词典条目数（含整词与前缀多字词：
/// 整词直出可带出模糊命中的词典侧规范读音，前缀直出保证首段多字词候选进入流）。
const DIRECT_PREFIX: usize = 8;
const DIRECT_SINGLE_SYLLABLE: usize = 160;
/// 完整覆盖输入（`j == k`）的多音节整词直出上限：把该读音下的词典整词全部列出
/// （源词典同音整词通常 ≤ 20 条），不再只取前 8 条；部分前缀仍用 `DIRECT_PREFIX`。
const DIRECT_FULL_WORD: usize = 64;
/// 部分覆盖（前缀）时，每个切分路径列出的候选束数量。
const PARTIAL_BEAM_EMIT: usize = 2;
/// 英文前缀补全（无拼音切分路径时启用）最多列出的条数。
const ENGLISH_PREFIX_LIMIT: usize = 16;
/// 全拼单音节完整输入（同时可能是英文词前缀，如 a/de/ni/wo/e/o/yi/shi）附带英文前缀补全的上限：
/// 320 与 384 流上限配合，使短输入总候选数（中文 + 英文前缀）超过旧引擎的 322。
const PINYIN_ENGLISH_PREFIX_LIMIT: usize = 320;
/// 简拼（P2 C4）每个缩写码最多取出的词条数（按索引内已排好的词典顺序）。
const ABBREV_PER_KEY: usize = 16;
/// 单字母输入最多列出的常用汉字数（按词典权重降序）。
const SINGLE_LETTER_LIMIT: usize = 40;
/// 单字母键扫描上限（正常情况下单字母键下全部是单字，留余量防混入非单字词）。
const SINGLE_LETTER_SCAN: usize = SINGLE_LETTER_LIMIT * 2;
/// 不完整拼音前缀（P3 真机修复）：完整部分键 `S` 最多列出的候选数。
const PREFIX_COMPLETE_LIMIT: usize = 32;
/// 不完整拼音前缀：尾串补全键 `S+[c]` 每键最多列出的候选数。
const PREFIX_NEXT_LIMIT: usize = 6;
/// 不完整拼音前缀：每个键最多补入的用户已学词条数。
const PREFIX_USER_LIMIT: usize = 8;
/// 不完整拼音前缀：最多枚举的切分解释数（含歧义路径；控制长输入开销）。
const PREFIX_MAX_SPLITS: usize = 8;
/// 不完整拼音前缀：完整部分每条歧义边界取的最多路径数（如 `guojiaoweih` 需同时取到
/// `guo+jiao+wei` 与 `guo+ji+ao+wei` 才能补出「国际奥委会」；取满 8 条与全拼切分上限一致）。
const PREFIX_MAX_PATHS: usize = 8;
/// 末尾未完成全部字母（`zh`/`ch`/`sh`/`zhon`/`sho` 等）但尚未构成完整音节时，
/// 每补全音节取出的常用单字上限（按权重降序）。
const PARTIAL_SYLLABLE_LIMIT: usize = 6;
/// 末尾未完成音节候选的加成：与单字母常用字（`SINGLE_LETTER_BOOST`）同一量级，
/// 让 `zh`/`ch`/`sh` 等声母开头给出常用汉字并排在英文前缀/简拼词之前。
const PARTIAL_SYLLABLE_BOOST: i64 = 8 * Score::SCALE;
/// 会话级跨度边表缓存条目上限：超过时整体清空，避免长会话内存无界增长。
const SPAN_CACHE_MAX: usize = 2048;

#[derive(Clone, Debug)]
pub(crate) struct ScoredCandidate {
    pub cand: Candidate,
    /// 该候选消耗的原始输入结束字节偏移（仅本 crate 用于部分提交）。
    pub raw_end: u32,
    /// 模糊命中的规范音节 id（词典侧读音）；精确命中为 None（学习时按输入切分取码）。
    pub canonical: Option<Vec<u16>>,
    /// Emoji 附加上屏时的原词（学习记录用；无变换为 None，学习时回退到 `cand.text`）。
    pub learn_text: Option<String>,
    /// 上屏文本（与展示文本不同的候选使用，如自定义短语展示标题、上屏展开后的完整正文）；
    /// 为 None 时上屏文本等于 `cand.text`。
    pub commit_text: Option<String>,
}

/// 精确命中的词典条目用 `NO_VARIANT` 标记；其余为 `FuzzyHits.variants` 的下标。
const NO_VARIANT: u16 = u16::MAX;

#[derive(Clone, Copy)]
struct FuzzyHit {
    word_id: u32,
    base: i32,
    cost: u8,
    variant: u16,
}

struct FuzzyHits {
    hits: Vec<FuzzyHit>,
    variants: Vec<Vec<u16>>,
}

/// 词典查询命中的统一视图（精确命中 `canonical = None`）。
struct HitView<'a> {
    word_id: u32,
    base: i32,
    cost: u8,
    canonical: Option<&'a [u16]>,
}

enum Hits<'a> {
    Exact(Lookup<'a>),
    Fuzzy(FuzzyHits),
}

impl<'a> Hits<'a> {
    fn len(&self) -> usize {
        match self {
            Hits::Exact(l) => l.len() as usize,
            Hits::Fuzzy(f) => f.hits.len(),
        }
    }

    fn get(&self, idx: usize) -> Option<HitView<'_>> {
        match self {
            Hits::Exact(l) => l.get(idx as u32).map(|(word_id, base)| HitView {
                word_id,
                base,
                cost: 0,
                canonical: None,
            }),
            Hits::Fuzzy(f) => f.hits.get(idx).map(|h| HitView {
                word_id: h.word_id,
                base: h.base,
                cost: h.cost,
                canonical: if h.variant == NO_VARIANT {
                    None
                } else {
                    f.variants
                        .get(h.variant as usize)
                        .map(|v| v.as_slice())
                },
            }),
        }
    }
}

/// 用户层命中的一条记录（模糊开启时可来自等价码）。
struct UserHit {
    rec: UserRecord,
    cost: u8,
    variant: u16,
}

/// 每个跨度生成的模糊变体上限（防长词 + 全组模糊时组合爆炸）。
const MAX_FUZZY_VARIANTS: usize = 96;
/// 允许两处音节同时模糊替换的最大跨度音节数（长词只做单音节替换，控制变体数）。
const MAX_FUZZY_DOUBLE_SYLLABLES: usize = 6;

/// 生成 `span` 的模糊变体（含替换音节成本）：先单音节替换（`cost = 1`），
/// 短跨度再补双音节替换（`cost = 2`），不含原样。每个位置至少替换一个音节。
fn fuzzy_variants(span_ids: &[u16], table: &FuzzyTable) -> Vec<(Vec<u16>, u8)> {
    let mut out: Vec<(Vec<u16>, u8)> = Vec::new();
    let k = span_ids.len();
    if k > MAX_WORD_SYLLABLES {
        return out;
    }
    for pos in 0..k {
        let class = table.class(span_ids[pos]);
        if class.len() <= 1 {
            continue;
        }
        for &alt in class {
            if alt == span_ids[pos] {
                continue;
            }
            let mut v = span_ids.to_vec();
            v[pos] = alt;
            out.push((v, 1));
            if out.len() >= MAX_FUZZY_VARIANTS {
                return out;
            }
        }
    }
    if k >= 2 && k <= MAX_FUZZY_DOUBLE_SYLLABLES {
        for p1 in 0..k {
            let c1 = table.class(span_ids[p1]);
            if c1.len() <= 1 {
                continue;
            }
            for p2 in (p1 + 1)..k {
                let c2 = table.class(span_ids[p2]);
                if c2.len() <= 1 {
                    continue;
                }
                for &a1 in c1 {
                    if a1 == span_ids[p1] {
                        continue;
                    }
                    for &a2 in c2 {
                        if a2 == span_ids[p2] {
                            continue;
                        }
                        let mut v = span_ids.to_vec();
                        v[p1] = a1;
                        v[p2] = a2;
                        out.push((v, 2));
                        if out.len() >= MAX_FUZZY_VARIANTS {
                            return out;
                        }
                    }
                }
            }
        }
    }
    out
}

/// 合并精确查询与模糊变体查询的结果，按“基础分 − 模糊惩罚×成本”降序取前 `want` 条。
fn build_fuzzy_hits(
    lex: &Lex,
    span_ids: &[u16],
    variants: Vec<(Vec<u16>, u8)>,
    want: usize,
) -> FuzzyHits {
    let mut hits: Vec<FuzzyHit> = Vec::with_capacity(want.saturating_mul(1 + variants.len()).min(256));
    let collect = |l: Lookup<'_>, cost: u8, variant: u16, hits: &mut Vec<FuzzyHit>| {
        let n = (l.len() as usize).min(want);
        for idx in 0..n {
            if let Some((word_id, base)) = l.get(idx as u32) {
                hits.push(FuzzyHit {
                    word_id,
                    base,
                    cost,
                    variant,
                });
            }
        }
    };
    collect(lex.lookup_exact(span_ids), 0, NO_VARIANT, &mut hits);
    for (vi, (v, cost)) in variants.iter().enumerate() {
        // 变体下标受 u16 限制：每码变体数 ≤ MAX_FUZZY_VARIANTS，远小于 u16::MAX
        collect(lex.lookup_exact(v), *cost, vi as u16, &mut hits);
    }
    hits.sort_by(|a, b| {
        let ea = a.base as i64 - FUZZY_SYLLABLE_PENALTY * a.cost as i64;
        let eb = b.base as i64 - FUZZY_SYLLABLE_PENALTY * b.cost as i64;
        eb.cmp(&ea)
            .then_with(|| a.cost.cmp(&b.cost))
            .then_with(|| a.word_id.cmp(&b.word_id))
    });
    hits.truncate(want);
    let variants = variants.into_iter().map(|(v, _)| v).collect();
    FuzzyHits { hits, variants }
}

fn user_canonical<'a>(hits: &'a Hits<'_>, uh: &UserHit) -> Option<&'a [u16]> {
    if uh.variant == NO_VARIANT {
        return None;
    }
    match hits {
        Hits::Fuzzy(f) => f.variants.get(uh.variant as usize).map(|v| v.as_slice()),
        Hits::Exact(_) => None,
    }
}

struct PathCtx<'a> {
    /// 该输入所有合法切分里最少的音节数。
    min_syl: usize,
    /// 允许作为“部分提交”落点的字节偏移（最小音节数切分的音节边界）。
    aligned: &'a [u32],
}

/// 会话级复用工作区：跨 `refresh` 保留容量，避免每步重建候选表、束表、arena 与跨度缓存。
/// 内容在每次 `generate` 入口清空（`span_cache` 例外：键仅为音节序列且词典只读，
/// 会话内可安全跨步复用，按上限整体清空防止无界增长）。
#[derive(Default)]
pub(crate) struct Scratch {
    /// 候选表（键存文本，值内 `cand.text` 留空），跨刷新清空复用容量。
    map: HashMap<String, ScoredCandidate>,
    direct_first_done: HashSet<u32>,
    aligned: Vec<u32>,
    /// 束文本字节区（每切分路径入口清空，容量跨路径/刷新保留）。
    beam_arena: Vec<u8>,
    /// 非首位置跨度的词典边表缓存（`i > 0 && user.is_none() && !fuzzy.enabled()` 时启用）。
    span_cache: HashMap<SpanKey, CachedEdges>,
    /// 每切分路径的 DP 束表（外层按需扩到 `k+1`，内层容量保留）。
    beams: Vec<Vec<BeamState>>,
    /// 按文本去重时的待删下标表（跨刷新清空复用容量）。
    dups: Vec<usize>,
    /// 当前跨度的 DP 边缓冲（跨刷新/跨路径清空复用容量，不带生命周期，见 `EdgeWord`）。
    edges_buf: Vec<EdgeWord>,
    /// 非词典边的自有文本池：`EdgeWord.own_idx` 指向这里（避免把词文本的借用塞进 `Scratch`）。
    edge_texts: Vec<String>,
    /// `uuid` 工具候选的会话级缓存（`(raw, uuid)`）：同一输入停留期间保证 UUID 稳定。
    uuid_cache: Option<(String, String)>,
}

/// 内置小工具候选（`CandidateSource::ToolRule`）：同一输入下按产出顺序递减 1 分。
fn tool_candidate(t: crate::tools::ToolCandidate, index: usize, raw: &str) -> Candidate {
    Candidate {
        text: t.text,
        comment: t.comment,
        source: CandidateSource::ToolRule,
        kind: t.kind,
        span: Span::new(0, raw.len() as u32),
        score: Score(crate::rank::TOOL_BASE_SCORE - index as i64),
    }
}

/// 整串工具候选：受 `raw` 与会话级 `uuid_cache` 驱动，不依赖词典数据。
fn tool_candidates(
    raw: &str,
    context: &ExternalContext,
    uuid_cache: &mut Option<(String, String)>,
) -> Vec<Candidate> {
    crate::tools::candidates(raw, context.now.as_ref(), uuid_cache)
        .into_iter()
        .enumerate()
        .map(|(i, t)| tool_candidate(t, i, raw))
        .collect()
}

/// 日期/时间候选：同一触发词下按产出顺序递减 1 分（保持 lua 格式顺序）。
fn date_candidate(text: &str, index: usize, raw: &str) -> Candidate {
    Candidate {
        text: text.to_string(),
        comment: None,
        source: CandidateSource::DateRule,
        kind: CandidateKind::Date,
        span: Span::new(0, raw.len() as u32),
        score: Score(crate::rank::DATE_BASE_SCORE - index as i64),
    }
}

/// 精确符号码候选（api-v0 §5/§7）：`symbols.bin` 中整串精确命中 `raw` 的那一组按表内顺序产出。
/// 表情类文本（`is_emoji_text`）仅在 `SessionOptions.emoji` 打开时加入；关闭时过滤掉。
/// 每项分数 `SYMBOL_BASE_SCORE - 表内过滤后序号`，作为流内正常项参与排序与分页。
fn symbol_candidates(ws: &Workspace, raw: &str, emoji: bool) -> Vec<Candidate> {
    let Some(data) = ws.symbols_data() else {
        return Vec::new();
    };
    let Some(texts) = crate::symbols::lookup_group(data, raw) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(texts.len());
    for text in texts {
        let is_emoji = crate::symbols::is_emoji_text(text);
        if is_emoji && !emoji {
            continue;
        }
        let idx = out.len();
        out.push(Candidate {
            text: text.to_string(),
            comment: None,
            source: if is_emoji {
                CandidateSource::EmojiTable
            } else {
                CandidateSource::SymbolTable
            },
            kind: if is_emoji {
                CandidateKind::Emoji
            } else {
                CandidateKind::Symbol
            },
            span: Span::new(0, raw.len() as u32),
            score: Score(crate::rank::SYMBOL_BASE_SCORE - idx as i64),
        });
    }
    out
}

/// 英文词与中英混输候选（api-v0 §7，P2 C9）：
/// - 混输表（按方案编码层分节）与英文主表都只做 `raw` 整串精确匹配（raw 已小写）；
/// - 英文前缀补全由 `prefix: Option<(上限, 基准分)>` 启用：无拼音切分路径时最多
///   `ENGLISH_PREFIX_LIMIT` 条（基准 `ENGLISH_PREFIX_BASE`）；全拼单音节完整输入时最多
///   `PINYIN_ENGLISH_PREFIX_LIMIT` 条（基准 `SHORT_ENGLISH_PREFIX_BASE`，低于单字最低分，
///   中文候选与生僻字全部排在英文补全之前）；
/// - 混输基准 `MIXED_BASE_SCORE`、英文精确 `ENGLISH_EXACT_BASE`、前缀基准各自按枚举序号递减 1；
///   源 `EnglishLexicon`、类 `English`，选择不学习、不写用户层。
fn english_candidates(
    ws: &Workspace,
    codec_tag: u8,
    raw: &str,
    prefix: Option<(usize, i64)>,
) -> Vec<Candidate> {
    let Some(data) = ws.english_data() else {
        return Vec::new();
    };
    let end = raw.len() as u32;
    let mut out: Vec<Candidate> = Vec::new();
    let push = |out: &mut Vec<Candidate>, text: &str, score: i64| {
        out.push(Candidate {
            text: text.to_string(),
            comment: None,
            source: CandidateSource::EnglishLexicon,
            kind: CandidateKind::English,
            span: Span::new(0, end),
            score: Score(score),
        });
    };
    for (i, text) in crate::english::lookup_mix(data, codec_tag, raw).into_iter().enumerate() {
        push(&mut out, text, MIXED_BASE_SCORE - i as i64);
    }
    for (i, text) in crate::english::lookup_exact(data, raw).into_iter().enumerate() {
        push(&mut out, text, ENGLISH_EXACT_BASE - i as i64);
    }
    if let Some((limit, base)) = prefix {
        for (i, (_key, text, _w)) in
            crate::english::lookup_prefix(data, raw, limit).into_iter().enumerate()
        {
            push(&mut out, text, base - i as i64);
        }
    }
    out
}

/// 简拼候选（P2 C4）：`abbrev.bin` 按每音节首字母缩写码查词典词条。
/// - 输入先经 `expand_keys` 枚举 `zh/ch/sh` 合并/拆分两种解释；
/// - 每个命中词条的分数沿用词典词边口径（`edge_score`：多字词扣词边惩罚、单字扣单字惩罚），
///   同输入内按词典权重自然排序；若用户层已有同读音同词记录则加用户加成并改源为 `UserLearned`；
/// - `span = (0, raw.len())`（无音节切分整串候选）、`canonical = 词典键的规范音节 id 序列`
///   （学习时按规范读音记码）、可学习/可 Emoji 附加/可简繁转换（均走词条收尾）。
fn abbrev_candidates(
    ws: &Workspace,
    lex: &Lex,
    raw: &str,
    user: Option<&UserOverlay>,
) -> Vec<ScoredCandidate> {
    let Some(data) = ws.abbrev_data() else {
        return Vec::new();
    };
    let mut keys = crate::abbrev::expand_keys(raw);
    if keys.is_empty() {
        return Vec::new();
    }
    // `v` 常被用户用来补写 ü（如 cnbcnv 想打「传男不传女」的 nǚ）；简拼只取声母，
    // 去掉 v 再查一次（cnbcnv → cnbcn；nv → n），不改变其它输入的行为。
    if raw.as_bytes().contains(&b'v') {
        let stripped: String = raw.chars().filter(|&c| c != 'v').collect();
        for k in crate::abbrev::expand_keys(&stripped) {
            if !keys.iter().any(|x| x == &k) {
                keys.push(k);
            }
        }
    }
    let end = raw.len() as u32;
    let mut map: HashMap<String, ScoredCandidate> = HashMap::new();
    for k in &keys {
        for hit in crate::abbrev::lookup(data, k, ABBREV_PER_KEY) {
            let text = lex.word_text(hit.word_id);
            if text.is_empty() {
                continue;
            }
            if crate::rank::is_fragment_word(text, hit.score) {
                continue;
            }
            let single = lex.word_is_single(hit.word_id);
            let ids = lex.key_ids(hit.lex_key_idx as usize);
            let mut score = edge_score(hit.score, single);
            let mut used_user = false;
            if let (Some(u), Some(ids_slice)) = (user, ids.as_deref()) {
                // 删除墓碑：词典同键同词不再出现（重学或导入 word 清墓碑后恢复）。
                if u.is_erased(ids_slice, text) {
                    continue;
                }
                if let Some(rec) = u.lookup(ids_slice).into_iter().find(|r| r.text == text) {
                    score += rec.score_bonus();
                    used_user = true;
                }
                // 置顶：最高优先级分组（组内仍按原分）。
                if u.is_pinned(ids_slice, text) {
                    score += PIN_BOOST;
                }
            }
            add_candidate(
                &mut map,
                Candidate {
                    text: text.to_string(),
                    comment: None,
                    source: if used_user {
                        CandidateSource::UserLearned
                    } else {
                        CandidateSource::Dictionary
                    },
                    kind: if single {
                        CandidateKind::SingleChar
                    } else {
                        CandidateKind::Word
                    },
                    span: Span::new(0, end),
                    score: Score(score),
                },
                end,
                ids,
            );
        }
    }
    drain_scored(map)
}

/// 单字母输入（无完整音节切分，如 `b`/`z`/`v`）的常用汉字候选：
/// 每个字母（`a`–`z` 中能构成音节首字母者）都在 `abbrev.bin` 有单字母键；
/// 该键下全是单音节词（键长 = 音节数 = 1），按词典权重降序，直接取前
/// `SINGLE_LETTER_LIMIT` 个单字即为「该字母下的常用汉字」。
/// - 分数：`edge_score(词典分, 单字) + SINGLE_LETTER_BOOST`，保持词典词频次序，
///   并稳定高于英文前缀补全（−10×SCALE）、不压过精确符号/日期/短语/置顶；
/// - 用户层：已学加成、删除墓碑过滤、置顶同 `emit_prefix_key` 口径；
/// - `canonical = 词典键规范音节 id 序列`（如选「吧」记 `ba`），`span = (0, raw.len())`。
fn single_letter_candidates(
    ws: &Workspace,
    lex: &Lex,
    raw: &str,
    user: Option<&UserOverlay>,
) -> Vec<ScoredCandidate> {
    let Some(data) = ws.abbrev_data() else {
        return Vec::new();
    };
    let end = raw.len() as u32;
    let mut out: Vec<ScoredCandidate> = Vec::with_capacity(SINGLE_LETTER_LIMIT);
    for hit in crate::abbrev::lookup(data, raw, SINGLE_LETTER_SCAN) {
        if out.len() >= SINGLE_LETTER_LIMIT {
            break;
        }
        if !lex.word_is_single(hit.word_id) {
            continue;
        }
        let text = lex.word_text(hit.word_id);
        if text.is_empty() {
            continue;
        }
        let ids = lex.key_ids(hit.lex_key_idx as usize);
        let mut score = edge_score(hit.score, true) + SINGLE_LETTER_BOOST;
        let mut used_user = false;
        if let (Some(u), Some(ids_slice)) = (user, ids.as_deref()) {
            if u.is_erased(ids_slice, text) {
                continue;
            }
            if let Some(rec) = u.lookup(ids_slice).into_iter().find(|r| r.text == text) {
                score += rec.score_bonus();
                used_user = true;
            }
            if u.is_pinned(ids_slice, text) {
                score += PIN_BOOST;
            }
        }
        out.push(ScoredCandidate {
            cand: Candidate {
                text: text.to_string(),
                comment: None,
                source: if used_user {
                    CandidateSource::UserLearned
                } else {
                    CandidateSource::Dictionary
                },
                kind: CandidateKind::SingleChar,
                span: Span::new(0, end),
                score: Score(score),
            },
            raw_end: end,
            canonical: ids,
            learn_text: None,
            commit_text: None,
        });
    }
    out
}

/// 不完整拼音前缀候选（P3 真机修复）：整串无法完整切分、但可解释为「至少一个完整音节 +
/// 末尾未完成音节前缀」（如 `buz`、`buzh`、`buzhengc`、`buzhengch`、`shejih`）时启用（仅全拼）：
/// - 完整部分 `S` 的所有歧义切分与尾串可补全的下一音节集合 `C`（`pinyin::incomplete_splits`）；
/// - 查询词典键 `S+[c]`（尾串补全成完整音节，如 `buzhengch`→`bu+zheng+chang`→不正常）与键 `S`
///   （忽略尾串，如 `shejih`→`she+ji`→设计），均按正常词边分；`S` 键候选再按尾串补全键是否
///   有命中下沉 `INCOMPLETE_TAIL_PENALTY` / `INCOMPLETE_TAIL_PENALTY_HARD`；
/// - 并入用户层已学词（`user_bonus`）、删除墓碑过滤与置顶（`PIN_BOOST`）；
/// - 源 `Dictionary`/`UserLearned`、类 `Word`/`SingleChar`，可学习、可 Emoji 附加、可简繁转换；
/// - `span = (0, raw.len())`、`raw_end = raw.len()`（整串兜底流，选后清空整串输入）、
///   `canonical = 命中键的规范音节 id`（学习按完整读音记码，如选中不正常记 `bu+zheng+chang`）。
fn incomplete_prefix_candidates(
    schema: &Schema,
    raw: &str,
    user: Option<&UserOverlay>,
) -> Vec<ScoredCandidate> {
    let splits = pinyin::incomplete_splits(raw, PREFIX_MAX_PATHS, PREFIX_MAX_SPLITS);
    if splits.is_empty() {
        return Vec::new();
    }
    let lex = &schema.lex;
    let end = raw.len() as u32;
    let mut seen: HashSet<Vec<u16>> = HashSet::new();
    // 先产出尾串补全键 S+[c]（正常词边分），据此决定完整部分键 S 的下沉档位。
    let mut next_cands: Vec<ScoredCandidate> = Vec::new();
    for sp in &splits {
        let ids = &sp.path.ids;
        if ids.is_empty() || ids.len() >= MAX_WORD_SYLLABLES {
            continue;
        }
        for &next in &sp.next_ids {
            let mut key = Vec::with_capacity(ids.len() + 1);
            key.extend_from_slice(ids);
            key.push(next);
            if !seen.insert(key.clone()) {
                continue;
            }
            emit_prefix_key(
                &mut next_cands,
                lex,
                &key,
                INCOMPLETE_PREFIX_PENALTY,
                PREFIX_NEXT_LIMIT,
                end,
                end,
                ExactBonus::LongOnly,
                0,
                INCOMPLETE_NEXT_MIN_BASE,
                user,
            );
        }
    }
    let complete_penalty = INCOMPLETE_PREFIX_PENALTY
        + if next_cands.is_empty() {
            INCOMPLETE_TAIL_PENALTY_HARD
        } else {
            INCOMPLETE_TAIL_PENALTY
        };
    let mut out: Vec<ScoredCandidate> = Vec::with_capacity(next_cands.len() + 64);
    for sp in &splits {
        let ids = &sp.path.ids;
        if ids.is_empty() || ids.len() > MAX_WORD_SYLLABLES {
            continue;
        }
        if !seen.insert(ids.clone()) {
            continue;
        }
        emit_prefix_key(
            &mut out,
            lex,
            ids,
            complete_penalty,
            PREFIX_COMPLETE_LIMIT,
            end,
            end,
            ExactBonus::None,
            0,
            0,
            user,
        );
    }
    out.extend(next_cands);
    out
}

/// 整串已能完整切分、但末尾音节「少打了一个字母」时的补全候选（仅全拼）：
/// 如 `shangha` 完整切分是 `shang+ha`，补全最后音节可得到 `shang+hai`→上海；
/// `jintia`→今天、`gongzu`→工作、`dianna`→电脑、`meiyo`→没有、`beijin`→北京、
/// `zhonggu`→中国、`guojiaoweih` 属无完整切分路径分支。
/// 只在最小音节切分的边界上补全（`aligned`），避免把完整音节拆开（`shang` 不得解释为
/// `shan+g`→山谷）；补全键按整词精确命中计分（含长词精确加成），与完整切分候选同流竞争。
/// 直接按 `aligned` 边界枚举尾串（只用 `segment` 取前缀歧义路径），不调用全量
/// `incomplete_splits`，避免长输入退格重建时的多余扫描（B2 退格 P99 预算）。
fn tail_completion_candidates(
    schema: &Schema,
    raw: &str,
    aligned: &[u32],
    user: Option<&UserOverlay>,
) -> Vec<ScoredCandidate> {
    let lex = &schema.lex;
    let end = raw.len() as u32;
    let bytes = raw.as_bytes();
    let mut seen: HashSet<Vec<u16>> = HashSet::new();
    let mut out: Vec<ScoredCandidate> = Vec::new();
    let mut splits_done = 0usize;
    // 按前缀长度降序（与 incomplete_splits 的优先级一致）：先长前缀后短前缀。
    for &be in aligned.iter().rev() {
        if splits_done >= PREFIX_MAX_SPLITS {
            break;
        }
        if be >= end {
            continue;
        }
        // 尾串须为真前缀：纯小写字母（自动排除尾串前/内含 `'` 强制分隔的 `ni'ha`、`shang'ha`）。
        let tail = &bytes[be as usize..];
        if !tail.iter().all(|b| b.is_ascii_lowercase()) {
            continue;
        }
        let next_ids = pinyin::syllables_with_prefix(tail);
        if next_ids.is_empty() {
            continue;
        }
        for path in pinyin::segment(&raw[..be as usize], PREFIX_MAX_PATHS) {
            if splits_done >= PREFIX_MAX_SPLITS {
                break;
            }
            if path.byte_ends.last().copied() != Some(be) {
                continue;
            }
            let ids = &path.ids;
            if ids.is_empty() || ids.len() >= MAX_WORD_SYLLABLES {
                continue;
            }
            splits_done += 1;
            for &next in &next_ids {
                let mut key = Vec::with_capacity(ids.len() + 1);
                key.extend_from_slice(ids);
                key.push(next);
                let span_end = key.len() as u32;
                if !seen.insert(key.clone()) {
                    continue;
                }
                emit_prefix_key(
                    &mut out,
                    lex,
                    &key,
                    0,
                    PREFIX_NEXT_LIMIT,
                    span_end,
                    end,
                    ExactBonus::LongOnly,
                    0,
                    TAIL_COMPLETE_MIN_BASE,
                    user,
                );
            }
        }
    }
    if out.len() > TAIL_COMPLETE_FRONT_LIMIT {
        // 仅短补全词（<4 音节）争夺前列名额；≥4 音节长词保留长词精确加成不降档。
        let mut short: Vec<usize> = out
            .iter()
            .enumerate()
            .filter(|(_, sc)| (sc.cand.span.end as usize) < EXACT_LONG_WORD_MIN_SYLLABLES)
            .map(|(i, _)| i)
            .collect();
        if short.len() > TAIL_COMPLETE_FRONT_LIMIT {
            short.sort_by(|&a, &b| out[b].cand.score.0.cmp(&out[a].cand.score.0));
            for &i in short.iter().skip(TAIL_COMPLETE_FRONT_LIMIT) {
                out[i].cand.score.0 -= TAIL_COMPLETE_OVERFLOW_PENALTY;
            }
        }
    }
    out
}

/// 末尾字母尚未构成完整音节（`zh`/`ch`/`sh`/`zhon`/`gon`/`be`/`me`/`co`/`do` 等）时，
/// 枚举所有以该串为前缀的音节并给出它们的常用单字（带 `PARTIAL_SYLLABLE_BOOST`）：
/// 让声母/半截音节输入先出中文常用字与英文前缀/简拼词竞争，而不是只出英文补全或空页。
fn partial_syllable_candidates(
    schema: &Schema,
    raw: &str,
    user: Option<&UserOverlay>,
) -> Vec<ScoredCandidate> {
    if raw.len() < 2 || !raw.bytes().all(|b| b.is_ascii_lowercase()) {
        return Vec::new();
    }
    let ids = pinyin::syllables_with_prefix(raw.as_bytes());
    if ids.is_empty() {
        return Vec::new();
    }
    let lex = &schema.lex;
    let end = raw.len() as u32;
    let mut out: Vec<ScoredCandidate> =
        Vec::with_capacity(ids.len() * PARTIAL_SYLLABLE_LIMIT);
    for sid in ids {
        let key = [sid];
        emit_prefix_key(
            &mut out,
            lex,
            &key,
            INCOMPLETE_PREFIX_PENALTY,
            PARTIAL_SYLLABLE_LIMIT,
            end,
            end,
            ExactBonus::None,
            PARTIAL_SYLLABLE_BOOST,
            0,
            user,
        );
    }
    out
}

/// 补全键的精确命中加成档位。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExactBonus {
    /// 不加成（忽略尾串的完整部分键、未完成音节的单字）
    None,
    /// 仅 ≥4 音节长词加成 + 三音节强补全词加成（无完整切分的尾串补全 `shejih` 的
    /// `she+ji+hou` 若给短词加成会反超真正完整的 `she+ji`；完整切分后的尾音补全
    /// `shangha`→上海/`dianhu`→电话 与完整整词同分竞争，靠词频自然排序）
    LongOnly,
}

/// 不完整前缀尾串补全键 `S+[c]` 的最低词条基础分：只取权重约 ≥ 1.7 万的词典词
/// （如 `guojiaoweih`→国际奥委会 41866、`fuwuq`→服务器 53743），过滤占位短语库里
/// 的 3 字长尾（服务全/服务券/设计后 等 base ≈ 39386）。
/// 补全场景会把未输入完的键当候选，故单独用更高的最低基础分门槛，
/// 挡住占位短语与低频词。
const INCOMPLETE_NEXT_MIN_BASE: i32 = 40_000;

/// 产出一个拼音键 `key_ids` 对应的不完整前缀候选（词典条目 + 用户已学 + 置顶，过滤删除墓碑）。
///
/// `span_end` 是候选 `span.end`（按全拼语义为音节数；整串无切分路径时为原始字节长）；
/// `exact` 控制整词精确加成的档位（2–3 音节短词 `EXACT_WORD_BONUS`、≥4 音节长词
/// `exact_long_word_bonus`）；`boost` 为额外统一加成；`min_base` 为词典条目最低分
/// （低于它的 2–3 音节短词不产出，≥4 音节长词不受限；用户层与置顶不受限）。
#[allow(clippy::too_many_arguments)]
fn emit_prefix_key(
    out: &mut Vec<ScoredCandidate>,
    lex: &Lex,
    key_ids: &[u16],
    penalty: i64,
    limit: usize,
    span_end: u32,
    raw_end: u32,
    exact: ExactBonus,
    boost: i64,
    min_base: i32,
    user: Option<&UserOverlay>,
) {
    let user_recs: Vec<UserRecord> = match user {
        Some(u) => u.lookup(key_ids),
        None => Vec::new(),
    };
    let pins: Vec<String> = match user {
        Some(u) => u.pins_for(key_ids),
        None => Vec::new(),
    };
    let exact_bonus = |single: bool, base: i32| -> i64 {
        if single || key_ids.len() < 2 || exact == ExactBonus::None {
            return 0;
        }
        if key_ids.len() >= EXACT_LONG_WORD_MIN_SYLLABLES {
            exact_long_word_bonus(key_ids.len())
        } else if key_ids.len() >= 3 && base >= crate::rank::TAIL_COMPLETE_STRONG_MIN_SCORE {
            crate::rank::TAIL_COMPLETE_STRONG_BONUS
        } else {
            0
        }
    };
    let mut push = |text: &str, single: bool, used_user: bool, score: i64| {
        out.push(ScoredCandidate {
            cand: Candidate {
                text: text.to_string(),
                comment: None,
                source: if used_user {
                    CandidateSource::UserLearned
                } else {
                    CandidateSource::Dictionary
                },
                kind: if single {
                    CandidateKind::SingleChar
                } else {
                    CandidateKind::Word
                },
                span: Span::new(0, span_end),
                score: Score(score),
            },
            raw_end,
            canonical: Some(key_ids.to_vec()),
            learn_text: None,
            commit_text: None,
        });
    };
    let lookup = lex.lookup_exact(key_ids);
    let n = (lookup.len() as usize).min(limit);
    let mut emitted: Vec<String> = Vec::with_capacity(n + PREFIX_USER_LIMIT);
    for i in 0..n {
        let Some((word_id, base)) = lookup.get(i as u32) else {
            continue;
        };
        if base < min_base && key_ids.len() < EXACT_LONG_WORD_MIN_SYLLABLES {
            continue;
        }
        let text = lex.word_text(word_id);
        if text.is_empty() {
            continue;
        }
        if crate::rank::is_fragment_word(text, base) {
            continue;
        }
        if let Some(u) = user {
            if u.is_erased(key_ids, text) {
                continue;
            }
        }
        let single = lex.word_is_single(word_id);
        let mut score = edge_score(base, single) - penalty + exact_bonus(single, base) + boost;
        let mut used_user = false;
        if let Some(rec) = user_recs.iter().find(|r| r.text == text) {
            score += rec.score_bonus();
            used_user = true;
        }
        if let Some(u) = user {
            if u.is_pinned(key_ids, text) {
                score += PIN_BOOST;
            }
        }
        emitted.push(text.to_string());
        push(text, single, used_user, score);
    }
    // 用户已学但词典未收（或超出扫描限额）的词条
    for rec in user_recs.iter().take(PREFIX_USER_LIMIT) {
        if emitted.iter().any(|t| t.as_str() == rec.text.as_str()) {
            continue;
        }
        if user.map_or(false, |u| u.is_erased(key_ids, &rec.text)) {
            continue;
        }
        let single = crate::rank::is_one_char(&rec.text);
        let mut score = edge_score(rec.score_base() as i32, single) - penalty
            + exact_bonus(single, rec.score_base() as i32)
            + boost;
        if let Some(u) = user {
            if u.is_pinned(key_ids, &rec.text) {
                score += PIN_BOOST;
            }
        }
        emitted.push(rec.text.clone());
        push(&rec.text, single, true, score);
    }
    // 仅存在于置顶表的词（词典未收/已删/超出扫描限额）
    for ptext in &pins {
        if emitted.iter().any(|t| t == ptext) {
            continue;
        }
        let single = crate::rank::is_one_char(&ptext);
        let score = edge_score(user_base_score(1) as i32, single) + PIN_BOOST - penalty
            + exact_bonus(single, user_base_score(1) as i32)
            + boost;
        emitted.push(ptext.clone());
        push(ptext, single, true, score);
    }
}

/// 纠错候选（P2 C6）：仅全拼方案、原串为全小写字母且不是合法拼音时启用（无切分兜底）。
/// - 先去冗：`dedupe_typo` 命中（`baiidu` → `baidu`）直接采用该纠正拼写；
/// - 否则枚举换位/删字母得到的合法拼音（`shejih` → `sheji`），逐个以关闭纠错的选项走同一
///   流水线取整串覆盖候选的首候选分，取最高且 ≥ `CORRECTION_MIN_SCORE` 的一个；
/// - 输出保留纠正后拼写生成的候选流（`span = (0, raw.len())`、`raw_end = raw.len()`），
///   规范音节 id 按纠正后拼写取（学习记纠正后的读音），预编辑回显原串（`preedit_path = None`）。
/// 纠错提前结束阈值：某个候选纠正拼写的首候选分达到该值即视为已找到常见词。
const CORRECTION_GOOD_SCORE: i64 = 20_000;

fn correction_candidates(
    ws: &Workspace,
    schema: &Schema,
    raw: &str,
    opts: &SessionOptions,
    user: Option<&UserOverlay>,
    fuzzy: &FuzzyTable,
    context: &ExternalContext,
    ctx_text: &str,
    allow_valid: bool,
    selected_alt: Option<&mut Option<String>>,
) -> Vec<ScoredCandidate> {
    if schema.info.codec != CodecKind::Full
        || raw.len() < 3
        || !raw.bytes().all(|b| b.is_ascii_lowercase())
    {
        return Vec::new();
    }
    let alts = if allow_valid {
        crate::correction::neighbor_alternatives(raw)
    } else {
        match crate::correction::dedupe_typo(raw) {
            Some(d) => vec![d],
            None => crate::correction::typo_alternatives(raw),
        }
    };
    if alts.is_empty() {
        return Vec::new();
    }
    let mut sub_opts = *opts;
    sub_opts.correction = false;
    // 纠错内部重走流水线：独立工作区（在同一纠错调用内跨候选拼写复用容量）；
    // 不共享外层 Session 的 scratch，避免对外层工作区的可变借用冲突。
    let mut sub_scratch = Scratch::default();
    let mut sub_out: Vec<ScoredCandidate> = Vec::new();
    let mut best: Option<(i64, String)> = None;
    let mut best_cands: Vec<ScoredCandidate> = Vec::new();
    for alt in alts {
        let alt_len = alt.len() as u32;
        let _ = generate(
            ws,
            schema,
            &alt,
            &sub_opts,
            user,
            fuzzy,
            context,
            ctx_text,
            &mut sub_scratch,
            &mut sub_out,
        );
        let top = sub_out
            .iter()
            .filter(|sc| sc.raw_end == alt_len)
            .map(|sc| sc.cand.score.0)
            .max();
        let Some(top) = top else { continue };
        if top < crate::correction::CORRECTION_MIN_SCORE {
            continue;
        }
        // 远键误替换略降权，键盘相邻错键优先（见 correction::typo_penalty）。
        let adj_top = top - crate::correction::typo_penalty(raw, &alt);
        if best.as_ref().map_or(true, |(b, _)| adj_top > *b) {
            best = Some((adj_top, alt));
            std::mem::swap(&mut best_cands, &mut sub_out);
            // 候选纠正拼写已给出高分常用词（约 2 万 = 权重 ≥ 数十万的常见词）：
            // 后续备选不再可能明显更优，提前结束探测，控制纠错延迟。
            if adj_top >= CORRECTION_GOOD_SCORE {
                break;
            }
        }
    }
    let Some((_, alt)) = best else {
        return Vec::new();
    };
    if let Some(slot_out) = selected_alt { *slot_out = Some(alt.clone()); }
    let candidates = best_cands;
    let alt_len = alt.len() as u32;
    let raw_len = raw.len() as u32;
    let ids = pinyin::codec::segment_for(CodecKind::Full, &alt, 1)
        .into_iter()
        .next()
        .map(|p| p.ids);
    let mut out = Vec::with_capacity(candidates.len());
    for mut sc in candidates {
        if sc.raw_end != alt_len {
            continue;
        }
        sc.cand.span = Span::new(0, raw_len);
        sc.raw_end = raw_len;
        if sc.canonical.is_none() {
            sc.canonical = ids.clone();
        }
        out.push(sc);
    }
    out
}

/// 简繁转换（就地改候选文本）：转换前文本记入 `learn_text`（若尚未记录，Emoji 原词优先），
/// 学习与用户层因此仍记简体原词；`traditional.bin` 未登记时不做任何改动。
fn apply_traditional(ws: &Workspace, list: &mut [ScoredCandidate]) {
    let Some(tdata) = ws.traditional_data() else {
        return;
    };
    let mut buf = String::new();
    for sc in list.iter_mut() {
        // 自定义短语是用户字面文本，不做简繁转换。
        if sc.cand.source == CandidateSource::UserPhrase {
            continue;
        }
        buf.clear();
        if crate::traditional::convert(tdata, &sc.cand.text, &mut buf) {
            let orig = std::mem::replace(&mut sc.cand.text, buf.clone());
            if sc.learn_text.is_none() {
                sc.learn_text = Some(orig);
            }
        }
    }
}

/// 候选排序（分数降序 → tie-break 全序；同文本保留首次出现）。
fn sort_candidates(list: &mut [ScoredCandidate]) {
    list.sort_by(|a, b| {
        cmp_candidates(&a.cand, &b.cand)
            .then_with(|| a.raw_end.cmp(&b.raw_end))
            .then_with(|| a.cand.span.end.cmp(&b.cand.span.end))
    });
}

/// 候选文本互不相同（候选表按文本去重后的集合）时的原地排序：比较器为严格全序，
/// 无序原地排序与稳定排序结果一致，且不申请归并临时缓冲。
fn sort_candidates_unique(list: &mut [ScoredCandidate]) {
    list.sort_unstable_by(|a, b| {
        cmp_candidates(&a.cand, &b.cand)
            .then_with(|| a.raw_end.cmp(&b.raw_end))
            .then_with(|| a.cand.span.end.cmp(&b.cand.span.end))
    });
}

/// 排序后按文本去重：保留排序靠前（分数/序更优）的一条。
/// 整串规则候选（如英文前缀补全的不同键可产出同一文本）与简繁转换（不同简体词可能
/// 转换到同一繁体文本）都可能产生重复文本，按 api-v0 §5.5“去重按 text 精确”。
fn dedup_by_text(list: &mut Vec<ScoredCandidate>, dups: &mut Vec<usize>) {
    if list.len() <= 1 {
        return;
    }
    // 以 &str 借用作去重键：不克隆任何候选文本；重复下标通常极少数，逆序删除。
    // `dups` 由会话级 `Scratch` 复用容量，跨刷新不再分配。
    dups.clear();
    {
        let mut seen: HashSet<&str> = HashSet::with_capacity(list.len());
        for (i, sc) in list.iter().enumerate() {
            if !seen.insert(sc.cand.text.as_str()) {
                dups.push(i);
            }
        }
    }
    for &i in dups.iter().rev() {
        list.remove(i);
    }
}

/// Emoji 选项打开时，对词条类候选做「词 + 空格 + emoji」变换（api-v0 §5.6）。
/// 学习与用户层仍记原词（`learn_text`），关闭 Emoji 后不会带出表情。
fn attach_emoji(ws: &Workspace, opts: &SessionOptions, out: &mut [ScoredCandidate]) {
    if !opts.emoji {
        return;
    }
    for sc in out.iter_mut() {
        if !matches!(
            sc.cand.source,
            CandidateSource::Dictionary
                | CandidateSource::UserLearned
                | CandidateSource::BuiltinPhrase
        ) {
            continue;
        }
        if let Some(v) = ws.emoji_value(&sc.cand.text) {
            let text = v.to_string();
            sc.learn_text = Some(std::mem::replace(&mut sc.cand.text, text));
        }
    }
}

/// 词条类候选的收尾：Emoji 附加 → 简繁转换 → 排序 → 简繁去重 → 截断到 `MAX_STREAM`。
/// 正常切分路径与简拼路径共用（两者都是词典/用户类词条候选）。
fn finalize_word_candidates(
    ws: &Workspace,
    opts: &SessionOptions,
    out: &mut Vec<ScoredCandidate>,
    dups: &mut Vec<usize>,
) {
    attach_emoji(ws, opts, out);
    // 简繁转换（api-v0 §7）：在 Emoji 附加之后作用于候选文本（英文/符号/Emoji 等表外字符不变）。
    if opts.traditional {
        apply_traditional(ws, out);
        // 转换后不同简体词可能落到同一繁体文本：保留稳定排序再按文本去重。
        sort_candidates(out);
        dedup_by_text(out, dups);
    } else {
        // 候选表按文本去重，文本两两不同，比较器无并列：原地无序排序免临时分配。
        sort_candidates_unique(out);
    }
    out.truncate(MAX_STREAM);
}

/// 整串兜底流收尾（无拼音切分的日期/符号/英文/简拼/不完整前缀/短语混合）：
/// Emoji 附加 → 简繁转换 → 排序 → 按文本去重（恒做：英文多键/多表节可能同文本）→ 截断。
fn finalize_mixed_candidates(
    ws: &Workspace,
    opts: &SessionOptions,
    out: &mut Vec<ScoredCandidate>,
    dups: &mut Vec<usize>,
) {
    attach_emoji(ws, opts, out);
    if opts.traditional {
        apply_traditional(ws, out);
    }
    sort_candidates(out);
    dedup_by_text(out, dups);
    out.truncate(MAX_STREAM);
}

/// 自定义短语候选（P2 C13）：`raw` 精确等于短语代码时产出（与拼音切分无关，始终参与）。
/// - 展示文本为 `phrase_title(body)`（首行、≤24 字符），上屏文本为 `commit_text`（展开后的完整正文）；
/// - 源 `UserPhrase`、类 `Phrase`；`span = (0, raw.len())`、`raw_end = raw.len()`（整串消耗）；
/// - 分数 `PHRASE_BASE_SCORE - 同码内序号`（保持表内顺序），高于日期/符号/英文与普通词条、低于置顶；
/// - 不学习、不写用户层（`Session::select` 对 `UserPhrase` 不产生 `Persist`），不做 Emoji/简繁变换。
fn phrase_candidates(
    user: Option<&UserOverlay>,
    raw: &str,
    context: &ExternalContext,
) -> Vec<ScoredCandidate> {
    let Some(u) = user.filter(|u| !u.is_empty()) else {
        return Vec::new();
    };
    let end = raw.len() as u32;
    let mut out: Vec<ScoredCandidate> = Vec::new();
    let mut idx: usize = 0;
    // 逐条回调借用正文（不克隆正文、不建中间 Vec）；同码多条短语通常个位数，
    // 标题去重用对已产出项线性比较，不为每个标题克隆一份去重键。
    u.for_each_phrase(raw, |body| {
        let title = crate::user::phrase_title(body);
        // 同码多条短语标题可能相同：保留表内靠前的一条（分数仍按表内原始序号）。
        if !out.iter().any(|sc| sc.cand.text == title) {
            let commit = crate::user::expand_phrase(body, context.now.as_ref());
            out.push(ScoredCandidate {
                cand: Candidate {
                    text: title,
                    comment: None,
                    source: CandidateSource::UserPhrase,
                    kind: CandidateKind::Phrase,
                    span: Span::new(0, end),
                    score: Score(PHRASE_BASE_SCORE - idx as i64),
                },
                raw_end: end,
                canonical: None,
                learn_text: None,
                commit_text: Some(commit),
            });
        }
        idx += 1;
    });
    out
}

/// 为当前输入生成有序候选流（去重后按 tie-break 全序，截断到 `MAX_STREAM`）。
///
/// 候选流写入调用方提供的 `out`（先清空，保留既有容量以跨刷新复用）；`scratch` 为
/// 会话级复用工作区。返回预编辑展示用的规范切分路径（首条切分；无切分时为 `None`）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn generate(
    ws: &Workspace,
    schema: &Schema,
    raw: &str,
    opts: &SessionOptions,
    user: Option<&UserOverlay>,
    fuzzy: &FuzzyTable,
    context: &ExternalContext,
    ctx_text: &str,
    scratch: &mut Scratch,
    out: &mut Vec<ScoredCandidate>,
) -> Option<pinyin::SyllablePath> {
    out.clear();
    scratch.map.clear();
    scratch.direct_first_done.clear();
    scratch.beam_arena.clear();
    if raw.is_empty() {
        return None;
    }
    // 自定义短语（P2 C13）：代码整串精确命中时产出（置顶词可高于短语，其余候选均低于短语）。
    let mut phrase_cands = crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
        phrase_candidates(user, raw, context)
    });
    // 日期/时间触发词（整串匹配）：由注入的时间算出；未注入时间则不产出。
    let date_cands: Vec<String> = match context.now {
        Some(now) => crate::date::candidates(raw, &now, context.utc_offset_minutes)
            .unwrap_or_default(),
        None => Vec::new(),
    };
    // 内置小工具（整串触发）：数字金额大写 / 计算器 / UUID / Unicode / 农历。
    // `uuid` 离开输入串即清缓存，保证重新输入得到新的随机 UUID、停留期间保持稳定。
    let tool_cands: Vec<Candidate> = crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
        if raw != "uuid" {
            scratch.uuid_cache = None;
        }
        tool_candidates(raw, context, &mut scratch.uuid_cache)
    });
    // 含工具字符（数字/表达式符号）的键串只由工具规则解释：工具未命中（如未完成表达式、
    // 越界日期）时直接空流，不当作拼音或英文输入；普通纯字母键串不受此影响。
    let has_tool_byte = raw.bytes().any(|b| {
        !b.is_ascii_alphabetic()
            && b != b'\''
            && !(schema.info.codec == CodecKind::DoublePinyinMs && b == b';')
    });
    if has_tool_byte && tool_cands.is_empty() {
        return None;
    }
    // 精确符号码（整串匹配）：`symbols.bin` 未登记或未命中时为空；
    // `opts.symbols=false` 时完全跳过（宿主自行注入符号，分页名额留给词典等候选）。
    let sym_cands = if opts.symbols {
        crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
            symbol_candidates(ws, raw, opts.emoji)
        })
    } else {
        Vec::new()
    };
    let paths = crate::prof::timed(crate::prof::STAGE_SEGMENT, || {
        if schema.info.codec == CodecKind::Full && fuzzy.enabled() {
            pinyin::segment_fuzzy(raw, SYLLABLE_PATHS, fuzzy.mask())
        } else {
            pinyin::codec::segment_for(schema.info.codec, raw, SYLLABLE_PATHS)
        }
    });
    // 英文/混输候选（整串精确；前缀补全在无拼音切分或全拼单音节完整输入时启用）。
    // 全拼单音节（a/de/e/o/ni/wo/yi/shi/ma/he/ai …）既是中文单字读音，也常是英文词前缀：
    // 中文候选与生僻字在前，英文前缀补全排在后面填充候选池；双拼键位码不启用（非拼音前缀）。
    let pinyin_short = !paths.is_empty()
        && schema.info.codec == CodecKind::Full
        && paths.iter().any(|p| p.ids.len() == 1);
    let prefix = if paths.is_empty() {
        Some((ENGLISH_PREFIX_LIMIT, ENGLISH_PREFIX_BASE))
    } else if pinyin_short {
        Some((PINYIN_ENGLISH_PREFIX_LIMIT, crate::rank::SHORT_ENGLISH_PREFIX_BASE))
    } else {
        None
    };
    let eng_cands = crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
        english_candidates(ws, schema.info.codec.tag(), raw, prefix)
    });
    if paths.is_empty() {
        // 不完整拼音前缀（P3 真机修复）：整串无法完整切分、但可解释为「完整音节 + 未完成尾音节前缀」
        //（`buz`/`buzh`/`buzhengc`/`buzhengch`/`shejih` 等）时，词典前缀候选进入整串兜底流，
        // 与日期/符号/英文/简拼/短语统一归并排序（避免只出英文前缀补全或空页）。
        let prefix_cands: Vec<ScoredCandidate> = if schema.info.codec == CodecKind::Full {
            crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
                let mut list =
                    incomplete_prefix_candidates(schema, raw, user.filter(|u| !u.is_empty()));
                // 整串只是某个音节的未完成前缀（`zh`/`ch`/`sh`/`zhon`/`gon`/`be`/`me`/`co` 等）：
                // 补出其可能音节的常用单字，排在英文前缀与简拼词之前。
                list.extend(partial_syllable_candidates(
                    schema,
                    raw,
                    user.filter(|u| !u.is_empty()),
                ));
                list
            })
        } else {
            Vec::new()
        };
        // 单字母输入（无完整音节切分，如 `b`/`z`/`v`）：给出该字母下的常用汉字，
        // 排在英文前缀补全之前、精确符号/日期/短语之后（与其余整串候选统一排序）。
        let letter_cands: Vec<ScoredCandidate> = if schema.info.codec == CodecKind::Full
            && raw.len() == 1
            && raw.as_bytes()[0].is_ascii_lowercase()
        {
            crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
                single_letter_candidates(ws, &schema.lex, raw, user.filter(|u| !u.is_empty()))
            })
        } else {
            Vec::new()
        };
        if !letter_cands.is_empty() {
            let mut list: Vec<ScoredCandidate> = letter_cands;
            for (i, text) in date_cands.iter().enumerate() {
                list.push(ScoredCandidate {
                    cand: date_candidate(text, i, raw),
                    raw_end: raw.len() as u32,
                    canonical: None,
                    learn_text: None,
                    commit_text: None,
                });
            }
            for cand in sym_cands {
                list.push(ScoredCandidate {
                    cand,
                    raw_end: raw.len() as u32,
                    canonical: None,
                    learn_text: None,
                    commit_text: None,
                });
            }
            for cand in eng_cands {
                list.push(ScoredCandidate {
                    cand,
                    raw_end: raw.len() as u32,
                    canonical: None,
                    learn_text: None,
                    commit_text: None,
                });
            }
            list.extend(phrase_cands);
            crate::prof::timed(crate::prof::STAGE_SORT, || {
                finalize_mixed_candidates(ws, opts, &mut list, &mut scratch.dups);
            });
            *out = list;
            return None;
        }
        if !prefix_cands.is_empty() {
            let user = user.filter(|u| !u.is_empty());
            let mut list: Vec<ScoredCandidate> = prefix_cands;
            // 简拼沿用原优先级：仅当日期/符号/英文/工具候选皆未命中时并入（`ok` 的 `OK` 不被简拼码
            // `o+k`（偶看/欧卡…）抢走首位；不完整前缀词条本身已是词典候选，无需简拼兜底）。
            if opts.abbrev
                && date_cands.is_empty()
                && sym_cands.is_empty()
                && eng_cands.is_empty()
                && tool_cands.is_empty()
            {
                let abbrev = crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
                    abbrev_candidates(ws, &schema.lex, raw, user)
                });
                list.extend(abbrev);
            }
            for (i, text) in date_cands.iter().enumerate() {
                list.push(ScoredCandidate {
                    cand: date_candidate(text, i, raw),
                    raw_end: raw.len() as u32,
                    canonical: None,
                    learn_text: None,
                    commit_text: None,
                });
            }
            for cand in sym_cands {
                list.push(ScoredCandidate {
                    cand,
                    raw_end: raw.len() as u32,
                    canonical: None,
                    learn_text: None,
                    commit_text: None,
                });
            }
            for cand in eng_cands {
                list.push(ScoredCandidate {
                    cand,
                    raw_end: raw.len() as u32,
                    canonical: None,
                    learn_text: None,
                    commit_text: None,
                });
            }
            for cand in &tool_cands {
                list.push(ScoredCandidate {
                    cand: cand.clone(),
                    raw_end: raw.len() as u32,
                    canonical: None,
                    learn_text: None,
                    commit_text: None,
                });
            }
            list.extend(phrase_cands);
            crate::prof::timed(crate::prof::STAGE_SORT, || {
                finalize_mixed_candidates(ws, opts, &mut list, &mut scratch.dups);
            });
            *out = list;
            return None;
        }
        // 无拼音切分路径（如全拼下的 `rq`、`ok`、`github`）：日期、精确符号、英文与工具候选可直接成流，预编辑回显原键串。
        if date_cands.is_empty()
            && sym_cands.is_empty()
            && eng_cands.is_empty()
            && tool_cands.is_empty()
        {
            // 简拼（P2 C4）：仅当无拼音切分且日期/符号/英文候选均未命中时启用
            // （`rq`/`ts`/`ok`/`xguang` 等规则与英文触发词保持原有优先）。
            if opts.abbrev {
                let user = user.filter(|u| !u.is_empty());
                let abbrev = crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
                    abbrev_candidates(ws, &schema.lex, raw, user)
                });
                if !abbrev.is_empty() {
                    // 自定义短语精确命中始终并入（分数高于简拼词条，仍由统一排序决出顺序；
                    // 同文本保留分数更高者，避免短语标题与简拼词条重复展示）。
                    let mut combined = merge_scored(abbrev, std::mem::take(&mut phrase_cands));
                    crate::prof::timed(crate::prof::STAGE_SORT, || {
                        finalize_word_candidates(ws, opts, &mut combined, &mut scratch.dups);
                    });
                    *out = combined;
                    return None;
                }
            }
            // 纠错（P2 C6）：简拼也未命中的非法拼写兜底纠正手误（仅在 `correction` 开启时）。
            if opts.correction {
                let corrected = crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
                    correction_candidates(ws, schema, raw, opts, user, fuzzy, context, ctx_text, false, None)
                });
                if !corrected.is_empty() {
                    let mut combined = if phrase_cands.is_empty() {
                        corrected
                    } else {
                        merge_scored(phrase_cands, corrected)
                    };
                    combined.truncate(MAX_STREAM);
                    *out = combined;
                    return None;
                }
            }
            *out = phrase_cands;
            return None;
        }
        let mut extra: Vec<ScoredCandidate> = Vec::with_capacity(
            date_cands.len() + sym_cands.len() + eng_cands.len() + tool_cands.len(),
        );
        for (i, text) in date_cands.iter().enumerate() {
            extra.push(ScoredCandidate {
                cand: date_candidate(text, i, raw),
                raw_end: raw.len() as u32,
                canonical: None,
                learn_text: None,
                commit_text: None,
            });
        }
        for cand in sym_cands {
            extra.push(ScoredCandidate {
                cand,
                raw_end: raw.len() as u32,
                canonical: None,
                learn_text: None,
                commit_text: None,
            });
        }
        for cand in eng_cands {
            extra.push(ScoredCandidate {
                cand,
                raw_end: raw.len() as u32,
                canonical: None,
                learn_text: None,
                commit_text: None,
            });
        }
        for cand in tool_cands {
            extra.push(ScoredCandidate {
                cand,
                raw_end: raw.len() as u32,
                canonical: None,
                learn_text: None,
                commit_text: None,
            });
        }
        // 自定义短语并入（分数 40×SCALE 高于日期/符号/英文，排序后置于最前；
        // 同文本保留更高分，短语标题不会与日期/英文候选重复展示）。
        let mut candidates = if phrase_cands.is_empty() {
            extra
        } else {
            merge_scored(phrase_cands, extra)
        };
        sort_candidates(&mut candidates);
        // 英文精确/混输/前缀候选来自不同键与表节，可能产出同一文本；排序后先按文本去重
        // （保留分数/序更优者），简繁转换后再去重一次。见 api-v0 §5.5。
        dedup_by_text(&mut candidates, &mut scratch.dups);
        if opts.traditional {
            apply_traditional(ws, &mut candidates);
            sort_candidates(&mut candidates);
            dedup_by_text(&mut candidates, &mut scratch.dups);
        }
        candidates.truncate(MAX_STREAM);
        *out = candidates;
        return None;
    }
    // 最小音节数切分决定“合法前缀边界”。复用 `scratch.aligned`，容量跨刷新保留。
    let min_syl = paths.iter().map(|p| p.ids.len()).min().unwrap_or(0);
    scratch.aligned.clear();
    for p in &paths {
        if p.ids.len() == min_syl {
            for &be in &p.byte_ends {
                if !scratch.aligned.contains(&be) {
                    scratch.aligned.push(be);
                }
            }
        }
    }
    let ctx = PathCtx {
        min_syl,
        aligned: &scratch.aligned,
    };
    let user = user.filter(|u| !u.is_empty());
    // 候选表 / 首音节去重集合 / 束表 / arena / 跨度缓存均为会话级复用（容量保留）。
    if scratch.map.capacity() < 256 {
        scratch.map.reserve(256);
    }
    if scratch.span_cache.len() > SPAN_CACHE_MAX {
        scratch.span_cache.clear();
    }
    // 边缓冲与自有文本池随 `Scratch` 跨刷新复用（见 `EdgeWord`）。
    let mut nbest_full = opts
        .nbest_full
        .clamp(SessionOptions::MIN_NBEST_FULL, SessionOptions::MAX_NBEST_FULL) as usize;
    let mut beam_width = opts
        .beam_width
        .clamp(SessionOptions::MIN_BEAM_WIDTH, SessionOptions::MAX_BEAM_WIDTH) as usize;
    let long_rerank = ws
        .rerank()
        .filter(|m| min_syl >= m.threshold_syllables as usize);
    if let Some(m) = long_rerank {
        let ext = min_syl >= m.beam_min_syllables.max(m.threshold_syllables) as usize;
        nbest_full = nbest_full.max(if ext { m.nbest_full as usize } else { 32 });
        beam_width = beam_width.max(if ext { m.beam_width as usize } else { 32 });
    }
    crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
        for path in &paths {
            translate_path(
                schema,
                raw,
                path,
                &ctx,
                user,
                fuzzy,
                nbest_full,
                beam_width,
                &mut scratch.map,
                &mut scratch.direct_first_done,
                &mut scratch.beam_arena,
                &mut scratch.span_cache,
                &mut scratch.beams,
                &mut scratch.edges_buf,
                &mut scratch.edge_texts,
            );
        }
        // 完整切分成功但末尾音节少打字母的补全候选（`shangha`→上海、`jintia`→今天、
        // `gongzu`→工作、`dianna`→电脑、`meiyo`→没有、`beijin`→北京、`zhonggu`→中国 等）：
        // 与完整切分候选同表竞争（整词精确分），补全词覆盖整串输入。
        if schema.info.codec == CodecKind::Full {
            let tail_cands = tail_completion_candidates(schema, raw, &scratch.aligned, user);
            for sc in tail_cands {
                add_scored(&mut scratch.map, sc);
            }
        }
        // 日期候选与词典候选叠加（双拼键位下触发词也可能解码成音节，由分数决出前后）。
        for (i, text) in date_cands.iter().enumerate() {
            add_candidate(
                &mut scratch.map,
                date_candidate(text, i, raw),
                raw.len() as u32,
                None,
            );
        }
        // 精确符号码候选：作为流内正常项参与排序（分数高于词典词条，不替换词条）。
        for cand in sym_cands {
            add_candidate(&mut scratch.map, cand, raw.len() as u32, None);
        }
        // 英文精确词与混输词：有拼音切分时没有前缀补全；混输基准 0 分、英文精确沉底（中文优先）。
        for cand in eng_cands {
            add_candidate(&mut scratch.map, cand, raw.len() as u32, None);
        }
        // 内置小工具候选（整串触发：金额大写/计算器/UUID/Unicode/农历）。
        for cand in tool_cands {
            add_candidate(&mut scratch.map, cand, raw.len() as u32, None);
        }
    });
    // 自定义短语精确命中（分数 40×SCALE，高于普通词条；若同文本置顶词更优则由置顶词胜出）。
    for sc in phrase_cands {
        add_scored(&mut scratch.map, sc);
    }
    crate::prof::timed(crate::prof::STAGE_SORT, || {
        // 候选表按键存文本 → 原地回填到 `out`（复用 `out` 与 `scratch.map` 的容量）。
        out.extend(scratch.map.drain().map(|(key, mut sc)| {
            sc.cand.text = key;
            sc
        }));
        finalize_word_candidates(ws, opts, out, &mut scratch.dups);
    });
    if let Some(m) = long_rerank {
        crate::rerank::apply(m, out, min_syl as u32, raw.len() as u32);
    }
    if !ctx_text.is_empty() {
        if let Some(m) = ws.rerank() {
            crate::rerank::apply_context(m, out, min_syl as u32, raw.len() as u32, ctx_text);
        }
    }
    // 体验型纠错候选（保守版）：仅在合法拼音但首候选低分时，生成邻键变体候选，
    // 默认作为候补插在首位之后（不抢原 top1）；仅当原输出没有任何完整候选时才置顶。
    if opts.correction && schema.info.codec == CodecKind::Full
        && raw.len() >= 4 && raw.len() <= 12 && raw.bytes().all(|b| b.is_ascii_lowercase())
    {
        let fulls: Vec<(usize, i64)> = out.iter().enumerate()
            .filter(|(_, sc)| sc.cand.span.start == 0 && sc.raw_end == raw.len() as u32)
            .map(|(i, sc)| (i, sc.cand.score.0))
            .collect();
        let top_now = fulls.iter().map(|x| x.1).max();
        if top_now.map_or(true, |t| t <= 0) {
            let mut sel_alt: Option<String> = None;
            let corrected = crate::prof::timed(crate::prof::STAGE_TRANSLATE, || {
                correction_candidates(ws, schema, raw, opts, user, fuzzy, context, ctx_text, true, Some(&mut sel_alt))
            });
            if !corrected.is_empty() {
                let mut good: Vec<ScoredCandidate> = corrected.into_iter()
                    .filter(|sc| sc.cand.span.start == 0
                        && sc.raw_end == raw.len() as u32 && sc.cand.score.0 >= 4 * crate::types::Score::SCALE)
                    .collect();
                good.sort_by_key(|sc| std::cmp::Reverse(sc.cand.score.0));
                // 上下文匹配 + 键位惩罚：仅当纠正候选明显优于原首位时才允许直接置顶
                let mut promote = false;
                if let (Some(alt), Some(best_c), Some((oi, oscore))) = (
                    sel_alt.as_deref(),
                    good.first(),
                    fulls.iter().max_by_key(|x| x.1).copied(),
                ) {
                    let penalty = crate::correction::typo_penalty(raw, alt) as f64;
                    let margin = best_c.cand.score.0 as f64 - penalty - oscore as f64;
                    if !ctx_text.is_empty() && ctx_text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
                        if let Some(m) = ws.rerank() {
                            let (min_gap, min_gain) = crate::rerank::correction_thresholds(m);
                            let co = crate::rerank::context_logit_one(m, ctx_text, &out[oi].cand.text, oscore as f64, 0, oscore as f64);
                            let cc = crate::rerank::context_logit_one(m, ctx_text, &best_c.cand.text, best_c.cand.score.0 as f64, 0, best_c.cand.score.0 as f64);
                            if cc > co + min_gain && margin >= min_gap { promote = true; }
                        }
                    }
                }
                let mut seen: Vec<String> = out.iter().take(7).map(|sc| sc.cand.text.clone()).collect();
                if promote {
                    for sc in good.into_iter().rev() {
                        if sc.cand.text.is_empty() || seen.iter().any(|x| x == &sc.cand.text) { continue; }
                        seen.push(sc.cand.text.clone());
                        out.insert(0, sc);
                        break;
                    }
                    return paths.into_iter().next();
                }
                if out.is_empty() {
                    let mut ins = 0usize;
                    for sc in good.into_iter() {
                        if sc.cand.text.is_empty() || seen.iter().any(|x| x == &sc.cand.text) { continue; }
                        seen.push(sc.cand.text.clone());
                        out.insert(ins.min(out.len()), sc);
                        ins += 1;
                        if ins >= 2 { break; }
                    }
                } else {
                    let mut pos = 1usize;
                    for sc in good.into_iter() {
                        if sc.cand.text.is_empty() || seen.iter().any(|x| x == &sc.cand.text) { continue; }
                        seen.push(sc.cand.text.clone());
                        out.insert(pos.min(out.len()), sc);
                        pos += 1;
                        if pos >= 3 { break; }
                    }
                }
            }
        }
    }
    // 首条规范切分在循环结束后直接移出，避免每步克隆 ids/byte_ends。
    paths.into_iter().next()
}

fn add_scored(map: &mut HashMap<String, ScoredCandidate>, mut sc: ScoredCandidate) {
    // 候选表以 `String` 键保存文本、值内 `cand.text` 保持空串（取出时由 `drain_scored`
    // 回填），插入与去重都不再克隆/复制文本（长输入每步数百候选，省下大量分配）。
    if let Some(old) = map.get_mut(sc.cand.text.as_str()) {
        let ord = crate::rank::cmp_candidate_with_text(&sc.cand, &old.cand, sc.cand.text.as_str())
            .then_with(|| sc.raw_end.cmp(&old.raw_end))
            .then_with(|| old.cand.span.end.cmp(&sc.cand.span.end));
        if ord == Ordering::Less {
            sc.cand.text.clear();
            *old = sc;
        }
    } else {
        let key = std::mem::take(&mut sc.cand.text);
        map.insert(key, sc);
    }
}

/// 取出候选表并把键上的文本回填到 `cand.text`（配合 `add_scored` 的键存文本约定）。
fn drain_scored(map: HashMap<String, ScoredCandidate>) -> Vec<ScoredCandidate> {
    map.into_iter()
        .map(|(key, mut sc)| {
            sc.cand.text = key;
            sc
        })
        .collect()
}

fn add_candidate(
    map: &mut HashMap<String, ScoredCandidate>,
    cand: Candidate,
    raw_end: u32,
    canonical: Option<Vec<u16>>,
) {
    add_scored(
        map,
        ScoredCandidate {
            cand,
            raw_end,
            canonical,
            learn_text: None,
            commit_text: None,
        },
    );
}

/// 合并两批候选并按文本去重（保留分数/序更优者），返回按 `sort_candidates` 排序的列表。
/// `b` 为空时原样返回 `a`（不改变无短语时的既有路径顺序与开销）。
fn merge_scored(
    mut a: Vec<ScoredCandidate>,
    b: Vec<ScoredCandidate>,
) -> Vec<ScoredCandidate> {
    if b.is_empty() {
        return a;
    }
    let mut map: HashMap<String, ScoredCandidate> = HashMap::with_capacity(a.len() + b.len());
    for sc in a.drain(..) {
        add_scored(&mut map, sc);
    }
    for sc in b {
        add_scored(&mut map, sc);
    }
    let mut out: Vec<ScoredCandidate> = drain_scored(map);
    sort_candidates(&mut out);
    out
}

/// 束候选：文本不单独分配字符串，而是以 UTF-8 字节切片存放在该切分路径的
/// 字节区 `arena` 中（`arena[off..off+len]`）。长输入每步原本有数千次
/// `String` 拼接分配，改为 arena 追加后整步分配次数降一个数量级。
#[derive(Clone, Copy)]
struct BeamState {
    score: i64,
    off: u32,
    len: u32,
    used_user: bool,
    /// 路径里已经用到的多字词边数量（0 表示纯单字串，仅作兜底整句）。
    word_edges: u32,
    /// 路径的边总数（词边 + 单字边）：1 = 单个整词直接覆盖，≥2 = 字词拼接。
    edges: u32,
}

#[inline]
fn beam_bytes<'a>(arena: &'a [u8], st: &BeamState) -> &'a [u8] {
    &arena[st.off as usize..(st.off + st.len) as usize]
}

/// 比较“`arena[poff..poff+plen]` 拼接 `edge`”与 `other` 的字节序（字典序）。
/// 拆成两段切片比较，交给 `memcmp`（中文长词共享前缀时逐字节循环开销明显）。
#[inline]
fn concat_cmp(arena: &[u8], poff: u32, plen: u32, edge: &[u8], other: &[u8]) -> Ordering {
    let plen = plen as usize;
    if plen > 0 {
        let p = &arena[poff as usize..poff as usize + plen];
        let m = plen.min(other.len());
        match p[..m].cmp(&other[..m]) {
            Ordering::Equal => {}
            ord => return ord,
        }
        if plen > other.len() {
            return Ordering::Greater;
        }
    }
    edge.cmp(&other[plen..])
}

/// 把 `arena[prefix_off..prefix_off+prefix_len]` + `edge` 作为新束文本插入有序束表
/// （按 `(score 降序, text 字节序升序)`，同文本去重保留高分/先到者，至多 `beam_width` 条）。
/// 未被接纳（重复且分数不更高，或满且排在末位之后）时不在 arena 中分配任何字节。
fn add_beam(
    list: &mut Vec<BeamState>,
    arena: &mut Vec<u8>,
    prefix_off: u32,
    prefix_len: u32,
    edge: &str,
    score: i64,
    used_user: bool,
    word_edges: u32,
    edges: u32,
    beam_width: usize,
) {
    let edge_b = edge.as_bytes();
    let new_len = prefix_len as usize + edge_b.len();
    // 束已满且分数严格低于末位：连字节比较都不必做。若与末位同分仍需按字典序比较。
    if list.len() >= beam_width && score < list[beam_width - 1].score {
        return;
    }
    let mut dup: Option<usize> = None;
    for (idx, b) in list.iter().enumerate() {
        if b.len as usize == new_len {
            let ob = beam_bytes(arena, b);
            if concat_cmp(arena, prefix_off, prefix_len, edge_b, ob) == Ordering::Equal {
                dup = Some(idx);
                break;
            }
        }
    }
    if let Some(pos) = dup {
        if score <= list[pos].score {
            return;
        }
        list.remove(pos);
    } else if list.len() >= beam_width {
        let last = &list[beam_width - 1];
        if score < last.score {
            return;
        }
        if score == last.score {
            let ob = beam_bytes(arena, last);
            if concat_cmp(arena, prefix_off, prefix_len, edge_b, ob) != Ordering::Less {
                return;
            }
        }
    }
    let mut pos = list.len();
    while pos > 0 {
        let prev = &list[pos - 1];
        let before = prev.score > score || {
            let pb = beam_bytes(arena, prev);
            prev.score == score
                && concat_cmp(arena, prefix_off, prefix_len, edge_b, pb) == Ordering::Greater
        };
        if before {
            break;
        }
        pos -= 1;
    }
    let start = arena.len();
    arena.resize(start + new_len, 0);
    if prefix_len > 0 {
        arena.copy_within(
            prefix_off as usize..(prefix_off + prefix_len) as usize,
            start,
        );
    }
    arena[start + prefix_len as usize..start + new_len].copy_from_slice(edge_b);
    list.insert(
        pos,
        BeamState {
            score,
            off: start as u32,
            len: new_len as u32,
            used_user,
            word_edges,
            edges,
        },
    );
    if list.len() > beam_width {
        list.pop();
    }
}

/// 边文本来源为词典（`own_idx == DICT_EDGE` 时取 `schema.lex.word_text(word_id)`，不分配）
/// 或 `Scratch::edge_texts` 文本池（用户学习/置顶词，按 `own_idx` 索引）。
/// 这样边缓冲不带借用生命周期，可以跨刷新复用容量，不必每次查询新建 `Vec`。
const DICT_EDGE: u32 = u32::MAX;

struct EdgeWord {
    score: i64,
    used_user: bool,
    is_single: bool,
    /// 词典词条 id（跨切分路径缓存边表用）；非词典边为 0。
    word_id: u32,
    /// 非词典边在 `edge_texts` 中的下标；词典边为 `DICT_EDGE`。
    own_idx: u32,
}

#[inline]
fn edge_str<'s>(schema: &'s Schema, own: &'s [String], e: &EdgeWord) -> &'s str {
    if e.own_idx == DICT_EDGE {
        schema.lex.word_text(e.word_id)
    } else {
        own.get(e.own_idx as usize).map(|s| s.as_str()).unwrap_or("")
    }
}

/// 跨切分路径缓存的单个跨度的词典边表（仅 `i > 0`、无用户层、未开模糊时启用：
/// 此时边分只取决于词典命中，与路径其余部分无关；长输入多路径会大量复用相同跨度）。
#[derive(Clone, Copy)]
struct CachedEdge {
    word_id: u32,
    score: i64,
    is_single: bool,
}

impl CachedEdge {
    const EMPTY: CachedEdge = CachedEdge {
        word_id: 0,
        score: 0,
        is_single: false,
    };
}

#[derive(Clone, Copy)]
struct CachedEdges {
    items: [CachedEdge; 2],
    len: u8,
}

impl CachedEdges {
    fn empty() -> Self {
        CachedEdges {
            items: [CachedEdge::EMPTY; 2],
            len: 0,
        }
    }
}

/// 跨度的音节序列键（内联定长，避免每个缓存项一次堆分配；跨度不超过 `MAX_WORD_SYLLABLES`）。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct SpanKey {
    ids: [u16; MAX_WORD_SYLLABLES],
    len: u8,
}

impl SpanKey {
    #[inline]
    fn new(ids: &[u16]) -> Self {
        let mut key = [0u16; MAX_WORD_SYLLABLES];
        key[..ids.len()].copy_from_slice(ids);
        SpanKey {
            ids: key,
            len: ids.len() as u8,
        }
    }
}

/// 计算一个候选的最终排序分并写入候选表。
///
/// `path_syl` 是该切分路径的音节总数，`covered` 是该候选覆盖的音节数；
/// `word_edges` 是组成该候选的路径中多字词边的数量（0 且覆盖 ≥ 2 音节 = 纯单字整句）。
#[allow(clippy::too_many_arguments)]
fn emit_candidate(
    map: &mut HashMap<String, ScoredCandidate>,
    text: &str,
    single: bool,
    used_user: bool,
    base_score: i64,
    span_end: u32,
    raw_end: u32,
    path_syl: usize,
    covered: usize,
    word_edges: u32,
    min_syl: usize,
    exact_word: bool,
    canonical: Option<&[u16]>,
) {
    let mut score = base_score;
    if covered == path_syl {
        if word_edges == 0 && path_syl >= 2 {
            score -= PURE_CHAR_SENTENCE_PENALTY;
        }
    } else {
        score -= UNCOVERED_SYLLABLE_PENALTY * (path_syl - covered) as i64;
    }
    if !exact_word && min_syl >= 2 && path_syl > min_syl {
        score -= EXTRA_SYLLABLE_PENALTY * (path_syl - min_syl) as i64;
    }
    let kind = if single {
        CandidateKind::SingleChar
    } else {
        CandidateKind::Word
    };
    let source = if used_user {
        CandidateSource::UserLearned
    } else {
        CandidateSource::Dictionary
    };
    // 文本先以 `&str` 参与查表与比较：同文本已有更优候选时直接丢弃，
    // 不分配 `String`（候选表键存文本，值内 `cand.text` 留空，与 `add_scored` 约定一致）。
    let cand = Candidate {
        text: String::new(),
        comment: None,
        source,
        kind,
        span: Span::new(0, span_end),
        score: Score(score),
    };
    if let Some(old) = map.get_mut(text) {
        let ord = crate::rank::cmp_candidates_text(&cand, text, &old.cand, text)
            .then_with(|| raw_end.cmp(&old.raw_end))
            .then_with(|| old.cand.span.end.cmp(&cand.span.end));
        if ord == Ordering::Less {
            *old = ScoredCandidate {
                cand,
                raw_end,
                canonical: canonical.map(|c| c.to_vec()),
                learn_text: None,
                commit_text: None,
            };
        }
        return;
    }
    map.insert(
        text.to_owned(),
        ScoredCandidate {
            cand,
            raw_end,
            canonical: canonical.map(|c| c.to_vec()),
            learn_text: None,
            commit_text: None,
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn translate_path<'a>(
    schema: &'a Schema,
    raw: &str,
    path: &pinyin::SyllablePath,
    ctx: &PathCtx<'_>,
    user: Option<&UserOverlay>,
    fuzzy: &FuzzyTable,
    nbest_full: usize,
    beam_width: usize,
    map: &mut HashMap<String, ScoredCandidate>,
    direct_first_done: &mut HashSet<u32>,
    beam_arena: &mut Vec<u8>,
    span_cache: &mut HashMap<SpanKey, CachedEdges>,
    beams: &mut Vec<Vec<BeamState>>,
    edges_buf: &mut Vec<EdgeWord>,
    edges_texts: &mut Vec<String>,
) {
    let ids = &path.ids;
    let k = ids.len();
    if k == 0 || raw.len() < path.byte_ends[k - 1] as usize {
        return;
    }
    beam_arena.clear();
    // 复用会话级束表：外层长度按需扩到 k+1，内层清空但保留容量。
    if beams.len() < k + 1 {
        beams.resize_with(k + 1, Vec::new);
    }
    for b in beams.iter_mut() {
        b.clear();
    }
    beams[0].push(BeamState {
        score: 0,
        off: 0,
        len: 0,
        used_user: false,
        word_edges: 0,
        edges: 0,
    });
    // 短输入的主切分路径：多边拼接（字词拼出来的伪词）不发射，
    // 见 `ASSEMBLED_MAX_SYLLABLES`；次级切分与 ≥4 音节长句不受限。
    let short_main = k <= ASSEMBLED_MAX_SYLLABLES && k == ctx.min_syl;
    let assembled_blocked = |b: &BeamState| -> bool { short_main && b.edges >= 2 };
    for i in 0..k {
        if beams[i].is_empty() {
            continue;
        }
        if i > 0 {
            // 部分覆盖（前缀）候选：只在最小音节数切分的音节边界上放行
            let raw_end = path.byte_ends[i - 1];
            if ctx.aligned.contains(&raw_end) {
                for b in beams[i].iter().take(PARTIAL_BEAM_EMIT) {
                    // 短输入主切分的多边拼接前缀（我+西→「我西」、真+的+此前段）不是词，
                    // 不发射；词典整词前缀（edges==1）与单字不受影响。
                    if assembled_blocked(b) {
                        continue;
                    }
                    let btxt = std::str::from_utf8(beam_bytes(beam_arena, b)).unwrap_or("");
                    // 删除墓碑同样过滤“单字拼接”复现的同文本（如删“你好”后 你+好 不得复活）。
                    if let Some(u) = user {
                        if u.is_erased(&ids[..i], btxt) {
                            continue;
                        }
                    }
                    let single = crate::rank::is_one_char(&btxt);
                    emit_candidate(
                        map,
                        btxt,
                        single,
                        b.used_user,
                        b.score,
                        i as u32,
                        raw_end,
                        k,
                        i,
                        b.word_edges,
                        ctx.min_syl,
                        false,
                        None,
                    );
                }
            }
        }
        // 把本层束移出以便向后续层（beams[j], j>i）写入；循环结束后归还缓冲区复用。
        let mut states: Vec<BeamState> = std::mem::take(&mut beams[i]);
        let max_j = (i + MAX_WORD_SYLLABLES).min(k);
        for j in (i + 1)..=max_j {
            let span_ids = &ids[i..j];
            let mut direct_limit = if i == 0 {
                // P2 C8：单音节整串与多音节首音节（`j == 1`）都列出该音节全部单字
                //（逐字选生僻字/同音字）；其余前缀只列前 `DIRECT_PREFIX` 条词候选。
                if k == 1 || j == 1 {
                    DIRECT_SINGLE_SYLLABLE
                } else if j == k {
                    DIRECT_FULL_WORD
                } else {
                    DIRECT_PREFIX
                }
            } else {
                0
            };
            let raw_end_j = path.byte_ends[j - 1];
            let is_full = j == k;
            let aligned_end = ctx.aligned.contains(&raw_end_j);
            // 多音节输入的首音节单字（`i==0 && j==1 && k>1`）按首音节字节边界去重：
            // 同一首音节被多个切分路径共享时只由首个路径全量列出，其余路径只留 DP 边。
            if i == 0 && j == 1 && k > 1 && (is_full || aligned_end) {
                if !direct_first_done.insert(raw_end_j) {
                    direct_limit = 0;
                }
            }
            let need_direct = i == 0 && direct_limit > 0 && (is_full || aligned_end);
            // 需要查看的条目上限：direct 候选数或 DP 边数；词典条目已按分数降序，
            // 只有开头的前缀候选才多扫。
            let want = if need_direct {
                direct_limit.max(2)
            } else if i == 0 && k == 1 {
                DIRECT_SINGLE_SYLLABLE
            } else {
                2
            };
            // 非首位置跨度在无用户层、未开模糊时，词典边表只取决于该跨度的音节序列，
            // 可跨切分路径复用（省去重复 lookup 与发射）。
            let cacheable = i > 0 && user.is_none() && !fuzzy.enabled();
            let mut cached = false;
            if cacheable {
                if let Some(ce) = span_cache.get(&SpanKey::new(span_ids)) {
                    if ce.len == 0 {
                        continue;
                    }
                    edges_buf.clear();
                    edges_texts.clear();
                    for idx in 0..ce.len as usize {
                        let c = &ce.items[idx];
                        edges_buf.push(EdgeWord {
                            score: c.score,
                            used_user: false,
                            is_single: c.is_single,
                            word_id: c.word_id,
                            own_idx: DICT_EDGE,
                        });
                    }
                    cached = true;
                }
            }
            let (hits, user_records) = if cached {
                (Hits::Exact(schema.lex.lookup_exact(&[])), Vec::new())
            } else {
                crate::prof::timed(crate::prof::STAGE_LOOKUP, || {
                if fuzzy.enabled() {
                    let variants = fuzzy_variants(span_ids, fuzzy);
                    let hits = Hits::Fuzzy(build_fuzzy_hits(
                        &schema.lex,
                        span_ids,
                        variants.clone(),
                        want,
                    ));
                    let mut user_records: Vec<UserHit> = match user {
                        Some(u) => u
                            .lookup(span_ids)
                            .into_iter()
                            .map(|rec| UserHit {
                                rec,
                                cost: 0,
                                variant: NO_VARIANT,
                            })
                            .collect(),
                        None => Vec::new(),
                    };
                    if let Some(u) = user {
                        for (vi, (v, c)) in variants.iter().enumerate() {
                            for rec in u.lookup(v) {
                                if user_records.iter().any(|x| x.rec.text == rec.text) {
                                    continue;
                                }
                                user_records.push(UserHit {
                                    rec,
                                    cost: *c,
                                    variant: vi as u16,
                                });
                            }
                        }
                        user_records.sort_by(|a, b| {
                            b.rec
                                .score_base()
                                .cmp(&a.rec.score_base())
                                .then_with(|| a.rec.text.cmp(&b.rec.text))
                        });
                    }
                    (hits, user_records)
                } else {
                    let lookup = schema.lex.lookup_exact(span_ids);
                    // 用户覆盖层里该码的已学词
                    let user_records = match user {
                        Some(u) => u
                            .lookup(span_ids)
                            .into_iter()
                            .map(|rec| UserHit {
                                rec,
                                cost: 0,
                                variant: NO_VARIANT,
                            })
                            .collect(),
                        None => Vec::new(),
                    };
                    (Hits::Exact(lookup), user_records)
                }
            })
            };
            if !cached {
            // 该码下的置顶词（精确键；模糊变体不参与置顶查找）。
            let pinned: Vec<String> = match user {
                Some(u) => u.pins_for(span_ids),
                None => Vec::new(),
            };
            if hits.len() == 0 && user_records.is_empty() && pinned.is_empty() {
                if cacheable {
                    span_cache.insert(SpanKey::new(span_ids), CachedEdges::empty());
                }
                continue;
            }
            let dict_scan = want.min(hits.len());
            edges_buf.clear();
            edges_texts.clear();
            let edges: &mut Vec<EdgeWord> = edges_buf;
            crate::prof::timed(crate::prof::STAGE_EMIT, || {
                let mut direct_emitted = 0usize;
                for idx in 0..dict_scan {
                    let Some(hit) = hits.get(idx) else {
                        break;
                    };
                    let word_id = hit.word_id;
                    let text = schema.lex.word_text(word_id);
                    if text.is_empty() {
                        continue;
                    }
                    // 代词开头 3 字低权重碎片（你哈哦/尼哈哦 等）不发射。
                    if crate::rank::is_fragment_word(text, hit.base) {
                        continue;
                    }
                    let key_ids: &[u16] = hit.canonical.unwrap_or(span_ids);
                    if let Some(u) = user {
                        // 删除墓碑：词典同键同词不再出现（重学或导入 word 清墓碑后恢复）。
                        if u.is_erased(key_ids, text) {
                            continue;
                        }
                    }
                    let single = schema.lex.word_is_single(word_id);
                    let mut score = hit.base as i64;
                    let mut used_user = false;
                    if let Some(rec) = user_records.iter().find(|r| r.rec.text == text) {
                        score += rec.rec.score_bonus();
                        used_user = true;
                    }
                    let mut es = edge_score(score as i32, single)
                        - FUZZY_SYLLABLE_PENALTY * hit.cost as i64;
                    // 整词精确命中：词典词恰好覆盖整个输入时加成；模糊命中（hit.cost != 0）
                    // 不给整词加成，只按上方的模糊音节惩罚扣分。
                    // ≥4 音节长词始终给强加成（压过同音拆词拼接；即使同一字母串还有更少音节的
                    // 切分，如 guojiaoweihui 的 guo+jiao+wei+hui 与 guo+ji+ao+wei+hui，长词本身
                    // 就是完整读音匹配，不能因短切分存在而丢掉加成）；2–3 音节短词维持基础加成
                    // 且仅限最小音节数切分（不扰乱单音节输入的同音整词/拆词关系，如 tian 的提案）。
                    if i == 0
                        && j == k
                        && k >= 2
                        && !single
                        && hit.cost == 0
                        && (k == ctx.min_syl || k >= EXACT_LONG_WORD_MIN_SYLLABLES)
                    {
                        es += if k >= EXACT_LONG_WORD_MIN_SYLLABLES {
                            exact_long_word_bonus(k)
                        } else {
                            EXACT_WORD_BONUS
                        };
                    }
                    // 置顶：最高优先级分组（PIN_BOOST 远大于普通词分差，组内仍按原分）。
                    if let Some(u) = user {
                        if u.is_pinned(key_ids, text) {
                            es += PIN_BOOST;
                        }
                    }
                    // 直接作为前缀词候选（从输入开头起算）
                    if need_direct && direct_emitted < direct_limit {
                        emit_candidate(
                            map,
                            text,
                            single,
                            used_user,
                            es,
                            j as u32,
                            raw_end_j,
                            k,
                            j,
                            if single { 0 } else { 1 },
                            ctx.min_syl,
                            is_full && hit.cost == 0,
                            hit.canonical,
                        );
                        direct_emitted += 1;
                    }
                    // 参与 DP 的边只需要每个码的少量高分条目
                    if edges.len() < 2 {
                        edges.push(EdgeWord {
                            score: es,
                            used_user,
                            is_single: single,
                            word_id,
                            own_idx: DICT_EDGE,
                        });
                    }
                    if edges.len() >= 2 && (!need_direct || direct_emitted >= direct_limit) {
                        break;
                    }
                }
                for uh in user_records.iter().take(3) {
                    let rec = &uh.rec;
                    let single = crate::rank::is_one_char(&rec.text);
                    let mut es = edge_score(rec.score_base() as i32, single)
                        - FUZZY_SYLLABLE_PENALTY * uh.cost as i64;
                    if let Some(u) = user {
                        let key_ids = user_canonical(&hits, uh).unwrap_or(span_ids);
                        if u.is_pinned(key_ids, &rec.text) {
                            es += PIN_BOOST;
                        }
                    }
                    if i == 0 && direct_emitted < direct_limit.max(2) && (is_full || aligned_end)
                    {
                        emit_candidate(
                            map,
                            &rec.text,
                            single,
                            true,
                            es,
                            j as u32,
                            raw_end_j,
                            k,
                            j,
                            if single { 0 } else { 1 },
                            ctx.min_syl,
                            false,
                            user_canonical(&hits, uh),
                        );
                        direct_emitted += 1;
                    }
                    let own_idx = edges_texts.len() as u32;
                    edges_texts.push(rec.text.clone());
                    edges.push(EdgeWord {
                        score: es,
                        used_user: true,
                        is_single: single,
                        word_id: 0,
                        own_idx,
                    });
                }
                // 仅存在于置顶表的词（词典未收/已删/未学/超出扫描限额）：作为用户词边补入并带置顶加成；
                // 若词典或用户记录已产出同词则已在上面加过分，这里跳过。
                for ptext in &pinned {
                    if edges.iter().any(|e| edge_str(schema, edges_texts, e) == ptext.as_str()) {
                        continue;
                    }
                    let single = crate::rank::is_one_char(&ptext);
                    let es = edge_score(user_base_score(1) as i32, single) + PIN_BOOST;
                    if i == 0 && direct_emitted < direct_limit.max(2) && (is_full || aligned_end)
                    {
                        emit_candidate(
                            map,
                            ptext.as_str(),
                            single,
                            true,
                            es,
                            j as u32,
                            raw_end_j,
                            k,
                            j,
                            if single { 0 } else { 1 },
                            ctx.min_syl,
                            false,
                            None,
                        );
                        direct_emitted += 1;
                    }
                    let own_idx = edges_texts.len() as u32;
                    edges_texts.push(ptext.clone());
                    edges.push(EdgeWord {
                        score: es,
                        used_user: true,
                        is_single: single,
                        word_id: 0,
                        own_idx,
                    });
                }
            });
            if edges_buf.is_empty() {
                if cacheable {
                    span_cache.insert(SpanKey::new(span_ids), CachedEdges::empty());
                }
                continue;
            }
            if edges_buf.len() > 1 {
                edges_buf.sort_by(|a, b| {
                    b.score.cmp(&a.score).then_with(|| {
                        edge_str(schema, edges_texts.as_slice(), a)
                            .as_bytes()
                            .cmp(edge_str(schema, edges_texts.as_slice(), b).as_bytes())
                    })
                });
            }
            if cacheable {
                let mut ce = CachedEdges::empty();
                let n = edges_buf.len().min(2);
                for idx in 0..n {
                    let e = &edges_buf[idx];
                    ce.items[idx] = CachedEdge {
                        word_id: e.word_id,
                        score: e.score,
                        is_single: e.is_single,
                    };
                }
                ce.len = n as u8;
                span_cache.insert(SpanKey::new(span_ids), ce);
            }
            }
            let dst = &mut beams[j];
            // 束已满且最优可达分仍低于末位：整组转移不可能进榜，直接跳过。
            if dst.len() >= beam_width {
                if let Some(last) = dst.last() {
                    let best_possible = states[0].score + edges_buf[0].score;
                    if best_possible < last.score {
                        continue;
                    }
                }
            }
            let edge_n = edges_buf.len().min(2);
            crate::prof::timed(crate::prof::STAGE_BEAM, || {
                let edge_best = edges_buf[0].score;
                for st in &states {
                    // states 按分数降序：最高边都进不了榜，后续更低的 state 直接停止。
                    if dst.len() >= beam_width {
                        let last_score = dst[beam_width - 1].score;
                        if st.score + edge_best < last_score {
                            break;
                        }
                    }
                    for e in edges_buf.iter().take(edge_n) {
                        if dst.len() >= beam_width
                            && st.score + e.score < dst[beam_width - 1].score
                        {
                            break;
                        }
                        add_beam(
                            dst,
                            beam_arena,
                            st.off,
                            st.len,
                            edge_str(schema, edges_texts.as_slice(), e),
                            st.score + e.score,
                            st.used_user || e.used_user,
                            st.word_edges + if e.is_single { 0 } else { 1 },
                            st.edges + 1,
                            beam_width,
                        );
                    }
                }
            });
        }
        // 归还本层 states 缓冲区（内容在下次开头清空），保留其容量跨刷新复用。
        states.clear();
        beams[i] = states;
    }
    // 完整覆盖输入的候选（整词/整句）：只在最小音节数切分上列出终点束的前若干条。
    // 非最小切分（如 `jintian` 的 jin+ti+an、`zhongguo` 的 zhong+gu+o）上的多边拼接
    // 几乎全是无意义拆词（进+提案、中古+哦）；其整词仍由上面的直接整词发射覆盖。
    // 次级切分（音节数 > 最小音节数）上的「纯单字整句」（每条边都是单字，edges == k，
    // 如 nihao 的 ni|ha|o →「你哈哦」、nihxao 的退化切分）不发射：没有任何词边支撑，
    // 只是把最小切分已提供的单字兜底换一种拆分复述；主切分上的纯单字兜底（生僻词逐字
    // 整句）与含词边的候选不受影响。
    let secondary_pure_chars_blocked = |b: &BeamState| -> bool { k > ctx.min_syl && b.edges == k as u32 };
    if let Some(last) = beams.get(k) {
        let raw_end = path.byte_ends[k - 1];
        for b in last.iter().take(nbest_full) {
            // 短输入主切分的多边拼接整句（给+握→「给握」、真的+此→「真的此」、
            // 吉林+冲→「吉林冲」）不是词典整词，不发射；整词（edges==1）与单字不受影响。
            if assembled_blocked(b) || secondary_pure_chars_blocked(b) {
                continue;
            }
            let btxt = std::str::from_utf8(beam_bytes(beam_arena, b)).unwrap_or("");
            // 删除墓碑同样过滤“单字拼接”复现的同文本（如删“你好”后 你+好 不得复活）。
            if let Some(u) = user {
                if u.is_erased(ids, btxt) {
                    continue;
                }
            }
            let single = crate::rank::is_one_char(&btxt);
            emit_candidate(
                map,
                btxt,
                single,
                b.used_user,
                b.score,
                k as u32,
                raw_end,
                k,
                k,
                b.word_edges,
                ctx.min_syl,
                false,
                None,
            );
        }
    }
}

/// 把输入的某段原始文本按指定音节数取回规范音节 id（学习记录用；不含未提交原文）。
/// 双拼方案按键位表解码后取规范音节，全拼按 `segment` 切分。
pub(crate) fn canonical_ids_for(raw: &str, syllables: usize, codec: crate::types::CodecKind) -> Vec<u16> {
    let paths = pinyin::codec::segment_for(codec, raw, SYLLABLE_PATHS);
    if let Some(p) = paths.iter().find(|p| p.ids.len() == syllables) {
        return p.ids.clone();
    }
    paths.first().map(|p| p.ids.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligned_boundaries_use_minimal_segmentation() {
        // shijie 的最小音节数切分是 shi+jie，边界只有 3 与 6；shi+ji+e 的 5 不是合法前缀落点
        let paths = pinyin::segment("shijie", SYLLABLE_PATHS);
        let min_syl = paths.iter().map(|p| p.ids.len()).min().unwrap_or(0);
        assert_eq!(min_syl, 2);
        let mut aligned: Vec<u32> = Vec::new();
        for p in &paths {
            if p.ids.len() == min_syl {
                for &be in &p.byte_ends {
                    if !aligned.contains(&be) {
                        aligned.push(be);
                    }
                }
            }
        }
        assert!(aligned.contains(&3) && aligned.contains(&6));
        assert!(!aligned.contains(&5));
    }
}
