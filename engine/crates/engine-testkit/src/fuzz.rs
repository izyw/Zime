//! 确定性伪随机事件序列 fuzz（acceptance.md §6、api-v0 §8 不变量）。
//!
//! 不依赖外部 crate：SplitMix64 生成可重放的事件序列；逐步检查不变量，
//! 记录首个失败事件与输出摘要，便于复现（同 seed 同序列）。

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use engine_core::rank::cmp_candidates;
use engine_core::types::{
    CandidateKind, CandidateSource, CodecKind, Effect, Event, FuzzyMask, MoveUnit, OptionChange,
    SchemaId, SessionOptions, StepOutput,
};
use engine_core::{pinyin, Session, Workspace};

/// fuzz 侧按方案 id 推断编码类型（四套内置方案的固定命名；未知按全拼）。
fn codec_of_schema(id: &str) -> CodecKind {
    match id {
        "pinyin.double.ziran" => CodecKind::DoublePinyinZiran,
        "pinyin.double.ms" => CodecKind::DoublePinyinMs,
        "pinyin.double.xiaohe" => CodecKind::DoublePinyinXiaohe,
        _ => CodecKind::Full,
    }
}

/// SplitMix64：确定性、跨平台一致。
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Rng {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
        }
    }
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next_u64() % n
        }
    }
    fn range_i32(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        lo + self.below((hi - lo + 1) as u64) as i32
    }
}

#[derive(Clone, Debug, Default)]
pub struct FuzzReport {
    pub seed: u64,
    pub steps: u64,
    pub events: u64,
    pub counts: BTreeMap<String, u64>,
    pub panics: u64,
    pub invariant_failures: Vec<String>,
    pub unexpected_errors: Vec<String>,
    pub commit_steps: u64,
    pub commit_chars: u64,
}

impl FuzzReport {
    pub fn ok(&self) -> bool {
        self.panics == 0 && self.invariant_failures.is_empty() && self.unexpected_errors.is_empty()
    }
}

fn rand_letter(rng: &mut Rng) -> char {
    let r = rng.below(100);
    if r < 88 {
        (b'a' + rng.below(26) as u8) as char
    } else if r < 96 {
        '\''
    } else if r < 98 {
        // 大写字母（应被接受并转小写）
        (b'A' + rng.below(26) as u8) as char
    } else {
        // 非拼音字符（应返回 Beep 且不改变状态）
        b"123 !-_".get(rng.below(6) as usize).copied().unwrap_or(b'1') as char
    }
}

fn rand_text(rng: &mut Rng) -> String {
    let len = 1 + rng.below(4) as usize;
    let mut s = String::new();
    for _ in 0..len {
        s.push(rand_letter(rng));
    }
    s
}

fn check_invariants(
    ws: &Workspace,
    session: &Session,
    out: &StepOutput,
    schema: &str,
    kind: &str,
    report: &mut FuzzReport,
    context: &str,
) {
    let codec = codec_of_schema(schema);
    let raw_char_ok =
        |b: u8| b.is_ascii_alphabetic() || b == b'\'' || (codec == CodecKind::DoublePinyinMs && b == b';');
    // 工具组串（`r123`/`cc1+2`/`u4f60`/`nl2026` 等）合法地包含数字与表达式符号，
    // 但仅当整串仍处于工具输入态时允许这些字符出现在 raw 中。
    let raw_ok = |raw: &str| {
        let tool = engine_core::tools::tool_input_active(raw);
        raw.bytes()
            .all(|b| raw_char_ok(b) || (tool && engine_core::tools::is_tool_input_byte(b)))
    };
    let fail = |msg: String, report: &mut FuzzReport| {
        if report.invariant_failures.len() < 32 {
            report.invariant_failures.push(format!("step {} [{kind}] {context}: {msg}", report.steps));
        }
    };
    if let Some(err) = &out.error {
        if report.unexpected_errors.len() < 32 {
            report.unexpected_errors.push(format!(
                "step {} [{kind}] {context}: {err}",
                report.steps
            ));
        }
    }
    // 不变量 1：preedit.raw 合法、cursor ≤ chars(raw)
    if let Some(pre) = &out.preedit {
        if !raw_ok(&pre.raw) {
            fail(format!("preedit.raw 含非法字符：{:?}", pre.raw), report);
        }
        if pre.cursor as usize > pre.raw.chars().count() {
            fail(
                format!("cursor {} 超过 raw 字符数 {}", pre.cursor, pre.raw.chars().count()),
                report,
            );
        }
        if pre.raw.len() > 128 {
            fail(format!("raw 超过上限 128：{}", pre.raw.len()), report);
        }
    }
    // 不变量 2：页大小、选中、span
    if out.page.len() > out.page_info.size as usize {
        fail(
            format!("page.len() {} > page_info.size {}", out.page.len(), out.page_info.size),
            report,
        );
    }
    let opts_ps = session.options().page_size as usize;
    if out.page.len() > opts_ps {
        fail(
            format!("page.len() {} > page_size {}", out.page.len(), opts_ps),
            report,
        );
    }
    if out.page.is_empty() {
        if out.selected != 0 {
            fail(format!("空页 selected={} 应为 0", out.selected), report);
        }
    } else if out.selected as usize >= out.page.len() {
        fail(
            format!("selected {} 越界 page.len() {}", out.selected, out.page.len()),
            report,
        );
    }
    if out.preedit.is_none() {
        if !out.page.is_empty() {
            fail("空闲时 page 应为空".to_string(), report);
        }
        if session.is_composing() {
            fail("preedit=None 但 session 仍在组字".to_string(), report);
        }
    } else if !session.is_composing() {
        fail("preedit 非空但 session 不在组字".to_string(), report);
    }
    let syl_max = out
        .preedit
        .as_ref()
        .and_then(|pre| {
            // 全拼开启模糊时切分口径含非规范音节映射（`no`+n-l→`lo`），
            // 规范音节数须与流水线一致，否则会把模糊切分候选误判为整串字节 span。
            let paths = if codec == CodecKind::Full && session.options().fuzzy.bits() != 0 {
                pinyin::segment_fuzzy(&pre.raw, 8, session.options().fuzzy)
            } else {
                pinyin::codec::segment_for(codec, &pre.raw, 8)
            };
            paths.iter().map(|p| p.ids.len() as u32).max()
        })
        .unwrap_or(0);
    let raw = out.preedit.as_ref().map(|p| p.raw.as_str()).unwrap_or("");
    let raw_bytes = raw.len() as u32;
    for c in &out.page {
        if c.span.start != 0 || c.span.end == 0 {
            fail(format!("候选 {:?} span={:?} 非法", c.text, c.span), report);
        }
        // api-v0 §8 不变量 2：整串匹配的规则候选（日期/符号/Emoji/英文与混输/自定义短语，
        // 以及无拼音切分时的简拼、纠错兜底词条）没有音节切分，span.end == raw.len()（字节长）；
        // 其余走拼音切分的候选 span.end ≤ 当前规范音节数。
        let byte_span = syl_max == 0
            || matches!(
                c.kind,
                CandidateKind::Phrase
                    | CandidateKind::English
                    | CandidateKind::Symbol
                    | CandidateKind::Emoji
                    | CandidateKind::Date
                    | CandidateKind::Number
                    | CandidateKind::Other
            )
            || matches!(
                c.source,
                CandidateSource::UserPhrase
                    | CandidateSource::EnglishLexicon
                    | CandidateSource::DateRule
                    | CandidateSource::ToolRule
                    | CandidateSource::SymbolTable
                    | CandidateSource::EmojiTable
            );
        if byte_span {
            if c.span.end != raw_bytes {
                fail(
                    format!(
                        "整串候选 {:?} span.end {} != raw 字节长 {}（raw={:?}）",
                        c.text, c.span.end, raw_bytes, raw
                    ),
                    report,
                );
            }
        } else if c.span.end > syl_max {
            fail(
                format!(
                    "候选 {:?} span.end {} > 规范音节数 {}（raw={:?}）",
                    c.text, c.span.end, syl_max, raw
                ),
                report,
            );
        }
        if c.text.is_empty() {
            fail("候选 text 为空".to_string(), report);
        }
    }
    for w in out.page.windows(2) {
        if cmp_candidates(&w[0], &w[1]) != std::cmp::Ordering::Less {
            fail(
                format!(
                    "页内顺序非严格升序：{:?}({}) 后接 {:?}({})",
                    w[0].text, w[0].score.0, w[1].text, w[1].score.0
                ),
                report,
            );
        }
        if w[0].text == w[1].text {
            fail(format!("页内文本重复：{:?}", w[0].text), report);
        }
    }
    // 不变量 7：Persist 只含已提交词与合法音节码，不含未提交输入
    let commit_texts: Vec<&str> = out
        .effects
        .iter()
        .filter_map(|e| match e {
            Effect::Commit { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for e in &out.effects {
        if let Effect::Persist(batch) = e {
            for entry in batch.entries() {
                if entry.text.is_empty() {
                    fail("Persist 条目 text 为空".to_string(), report);
                }
                if entry.syllables.is_empty() {
                    fail(format!("Persist 条目 {:?} 无音节码", entry.text), report);
                }
                if entry.syllables.iter().any(|&id| {
                    pinyin::syllable_str(id).is_none()
                }) {
                    fail(format!("Persist 条目 {:?} 含未知音节 id", entry.text), report);
                }
                if entry.weight == 0 {
                    fail(format!("Persist 条目 {:?} weight=0", entry.text), report);
                }
                // 学习条目应能对应到本步已上屏文本：Emoji 附加时候选上屏为「原词 + 空格 + emoji」，
                // 简繁打开时上屏为繁体形式，学习仍记原词（`learn_text` 口径，api-v0 §5.6/§7）。
                let opts = session.options();
                let transformed = |ct: &str, word: &str| -> bool {
                    opts.emoji
                        && ct.len() > word.len()
                        && ct.starts_with(word)
                        && ct.as_bytes().get(word.len()) == Some(&b' ')
                };
                let tr_word = if opts.traditional {
                    Some(engine_core::traditional::to_traditional(ws, &entry.text))
                } else {
                    None
                };
                let matched = commit_texts.iter().any(|ct| {
                    *ct == entry.text
                        || transformed(ct, &entry.text)
                        || tr_word
                            .as_deref()
                            .is_some_and(|tw| *ct == tw || transformed(ct, tw))
                });
                if !matched {
                    fail(
                        format!(
                            "Persist 条目 {:?} 未在本步 Commit 中出现（疑似包含未提交原文）",
                            entry.text
                        ),
                        report,
                    );
                }
            }
        }
    }
}

fn gen_event(rng: &mut Rng) -> (&'static str, Event) {
    let r = rng.below(100);
    if r < 34 {
        ("text", Event::Text(Arc::from(rand_text(rng).as_str())))
    } else if r < 48 {
        ("backspace", Event::Backspace)
    } else if r < 55 {
        ("delete_forward", Event::DeleteForward)
    } else if r < 65 {
        ("select", Event::Select { index: rng.below(12) as u16 })
    } else if r < 73 {
        ("page", Event::Page { delta: rng.range_i32(-3, 3) })
    } else if r < 80 {
        let unit = if rng.below(2) == 0 {
            MoveUnit::ByChar
        } else {
            MoveUnit::BySyllable
        };
        ("move_cursor", Event::MoveCursor { delta: rng.range_i32(-4, 4), unit })
    } else if r < 88 {
        ("commit", Event::Commit)
    } else if r < 92 {
        ("cancel", Event::Cancel)
    } else {
        ("commit_raw", Event::CommitRaw)
    }
}

fn gen_option(rng: &mut Rng) -> (&'static str, OptionChange) {
    match rng.below(8) {
        0 => {
            let ps = (rng.below(10) + 1) as u16;
            ("opt_page_size", OptionChange::PageSize(ps))
        }
        1 => ("opt_fuzzy", OptionChange::Fuzzy(FuzzyMask::from_bits(rng.below(256) as u16))),
        2 => ("opt_learn", OptionChange::Learn(rng.below(2) == 0)),
        3 => ("opt_abbrev", OptionChange::Abbrev(rng.below(2) == 0)),
        4 => ("opt_correction", OptionChange::Correction(rng.below(2) == 0)),
        5 => ("opt_traditional", OptionChange::Traditional(rng.below(2) == 0)),
        6 => ("opt_emoji", OptionChange::Emoji(rng.below(2) == 0)),
        _ => ("opt_show_raw", OptionChange::ShowRaw(rng.below(2) == 0)),
    }
}

/// 运行 `steps` 步随机事件（约 8% 为选项热更新）。`seed` 相同则序列完全相同。
pub fn run_fuzz(
    ws: &Workspace,
    schema: &str,
    opts: SessionOptions,
    steps: u64,
    seed: u64,
) -> Result<FuzzReport, String> {
    let mut session = Session::new(ws, SchemaId::new(schema), opts, None)
        .map_err(|e| format!("创建会话失败：{e}"))?;
    let mut rng = Rng::new(seed);
    let mut report = FuzzReport {
        seed,
        ..Default::default()
    };
    for step in 1..=steps {
        report.steps = step;
        let opt = rng.below(100) < 8;
        let (kind, ctx, res): (&'static str, String, Result<StepOutput, Box<dyn std::any::Any + Send>>) =
            if opt {
                let (k, ch) = gen_option(&mut rng);
                let ctx = format!("{ch:?}");
                let r = catch_unwind(AssertUnwindSafe(|| session.set_option(ch)));
                (k, ctx, r)
            } else {
                let (k, ev) = gen_event(&mut rng);
                let ctx = format!("{ev:?}");
                let r = catch_unwind(AssertUnwindSafe(|| session.step(ev)));
                (k, ctx, r)
            };
        let out = match res {
            Ok(o) => o,
            Err(_) => {
                report.panics += 1;
                if report.invariant_failures.len() < 32 {
                    report
                        .invariant_failures
                        .push(format!("step {step} [{kind}] {ctx}: panic"));
                }
                break;
            }
        };
        let count = report.counts.entry(kind.to_string()).or_insert(0);
        *count += 1;
        report.events += 1;
        if !opt {
            let mut commits = 0u64;
            for e in &out.effects {
                if let Effect::Commit { text, .. } = e {
                    commits += 1;
                    report.commit_chars += text.chars().count() as u64;
                }
            }
            if commits > 0 {
                report.commit_steps += 1;
            }
        }
        check_invariants(ws, &session, &out, schema, kind, &mut report, &ctx);
    }
    Ok(report)
}
