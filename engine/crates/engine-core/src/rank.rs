//! 排序（P1）：定分与全序 tie-break（api-v0 §5）。

use std::cmp::Ordering;

use crate::types::{Candidate, CandidateSource, Score};

/// 词条权重 → 定点对数值（编译期算好存进 .lex，运行期只做整数加法，跨平台逐位一致）。
pub fn score_from_weight(weight: u32) -> i32 {
    let w = weight.max(1) as f64;
    (w.ln() * Score::SCALE as f64).round() as i32
}

/// 词条边的统一下沉常数（以 4096 为 1.0）：每条词边都扣同样的常数，
/// 让“少而长的整词/整句路径”能压过“多而碎的拼词路径”（api-v0 §5.2 节点分）。
pub const WORD_EDGE_PENALTY: i64 = 11 * Score::SCALE;

/// 单字兜底边的基础下沉常数：单字边 = ln(单字权重) - CHAR_EDGE_PENALTY。
/// 满足两个约束：1) 两个最高频单字拼起来也压不过同音整词（“世界”>“是+级”）；
/// 2) 整词好过“词 + 单字”（“我爱你”>“我爱+你”）。单字只是兜底边。
pub const CHAR_EDGE_PENALTY: i64 = 16 * Score::SCALE;

/// 纯单字整句（路径里没有任何多字词边）的额外下沉：整句至少要有词条支撑，
/// 否则只作为更靠后的兜底候选。
pub const PURE_CHAR_SENTENCE_PENALTY: i64 = 6 * Score::SCALE;

/// 短输入（≤ 此音节数）「主切分多边拼接」候选（由 ≥2 条字/词边拼成、词典无此整词）不发射。
/// 这类串（给+握→「给握」、真的+此→「真的此」、吉林+冲→「吉林冲」、我+西望→「我西望」、
/// 呋+寒→「呋寒」）不是词典词条却以 `dict word` 身份发射，覆盖全音节不受 UNCOVERED 惩罚，
/// 会压过真词（真的/吉林/希望），也是候选里“莫名其妙的词”的主要来源；
/// 短输入只保留词典整词、前缀词与单字候选（生僻字逐字选经单字列表可达）。
/// ≥4 音节的拼接整句（长句输入正路）与次级切分路径（如 qing+ni+an 的「请你按」，
/// 已扣 EXTRA_SYLLABLE_PENALTY、排在真词之后）不受此限。
///
/// 词典侧的占位短语碎片（ext/tencent 的 2–3 字占位词）在 engine-compiler 编译期治理
/// （代词开头 3 字占位条目不编译、同键有真实词即降权），运行时不再按权重猜碎片：
/// base 的真实权重词条里低权重者多半是真词/专名（「考释 2」「宝安 11」「信安 119」
/// 「何难 401」），运行时按权重过滤会误杀。跨键竞争由排序分自然决定。
pub const ASSEMBLED_MAX_SYLLABLES: usize = 3;

/// 部分提交候选（未覆盖整个输入）每剩余一个音节的下沉：保证完整覆盖输入的
/// 候选优先于同分的半截候选，同时保留“选前缀词、余下继续组字”的能力。
pub const UNCOVERED_SYLLABLE_PENALTY: i64 = 3 * Score::SCALE;

/// 整词精确命中加成（2–3 音节短词）：某条词典词恰好覆盖整个输入
/// （音节数 = 输入的最小音节数切分）时，在它的节点分上加成。让「整词」优先于
/// 「由别的词+单字拼成的同音句」——例如“开发者”压过“开发+这”、“输入法”压过“输入+发”。
/// 短词维持 3.5：不能把精确命中的短词抬得过高，否则会压过热频更高的模糊音命中词
/// （如 `fazan`+模糊 zh-z 时“发簪”不应压过“发展”）并改变 2–3 音节整词/拆词的页序。
pub const EXACT_WORD_BONUS: i64 = 7 * Score::SCALE / 2;

/// 长整词（≥ [`EXACT_LONG_WORD_MIN_SYLLABLES`] 音节，成语/专名/多音节词）的精确命中加成：
/// 长词与“若干高频短词拼接”的同音拆词竞争时，基础加成不足以抵消拆词的词频累积，
/// 用更强加成保证整词优先——例如“全力以赴”压过“权利+衣服”、“拼音输入法”压过
/// “拼音输入+发”。只作用于 ≥4 音节整词，不影响短词与模糊音的相对关系。
/// 按音节数分档：4 音节 5.0（过高会让低权重词典收录短语如「位于安徽」压过 3 音节高频词
/// 「委员会」），5 音节 7.0（压过 3 词拼接如「跨越是发展」），≥6 音节 6.5
/// （过高会让词典收录句如「她是我的朋友」压过「他是我的朋友」这类单字拼句）。
pub fn exact_long_word_bonus(syllables: usize) -> i64 {
    match syllables {
        0..=3 => 0,
        4 => 5 * Score::SCALE,
        5 => 7 * Score::SCALE,
        _ => 13 * Score::SCALE / 2,
    }
}

/// 启用长词精确加成（[`exact_long_word_bonus`]）的最小音节数。
pub const EXACT_LONG_WORD_MIN_SYLLABLES: usize = 4;

/// 多音节切分惩罚：切分音节数超过最小音节数（如 `tian` 被拆成 `ti+an`）时，
/// 每多一个音节下沉。规范拼音层默认偏好最小音节数切分（输入法常见行为）；
/// 单音节输入（最小音节数为 1）不做此惩罚，保留“西安(xi+an) 压过 先(xian)”这类整词优先。
pub const EXTRA_SYLLABLE_PENALTY: i64 = 3 * Score::SCALE;

/// 模糊命中惩罚：每模糊替换一个音节扣 1 分（× SCALE，双音节替换为 2 分）。
/// 精确命中不扣；同词的精确候选必高于同权重的模糊候选；模糊命中不给整词精确加成，
/// 但单音节轻惩罚让常用模糊词（`siji`+`sh-s` 的「实际」、`lihao`+`n-l` 的「你好」）
/// 仍能与其他候选一起进入首屏。
pub const FUZZY_SYLLABLE_PENALTY: i64 = 1 * Score::SCALE;

/// 日期/时间触发词的基准分（每条格式递减 1，保持输出顺序）。
/// 取 24×SCALE（高于用户词基础分 20×SCALE 与词典最高分），保证日期候选稳定靠前。
pub const DATE_BASE_SCORE: i64 = 24 * Score::SCALE;

/// 精确符号码候选的基准分（每条候选递减 1，保持符号表内顺序）。
/// 取 18×SCALE：高于词典词边最高分（ln(权重) − 词边惩罚 + 整词加成 ≤ 约 8×SCALE），
/// 使 `si`→④、`yinhao`→“” 等精确符号稳定出现在首页词条之前；低于用户词基础分 20×SCALE
/// 与日期 24×SCALE。符号是流内正常项，不替换词条（词条仅顺延到后续页）。
pub const SYMBOL_BASE_SCORE: i64 = 18 * Score::SCALE;

/// 英文词精确命中的基准分（同 key 多文本按序递减 1）。
/// 取 −5×SCALE：低于中文常见词与常用单字（约 5–7×SCALE），保证有拼音候选时中文优先
/// （`women`→我们、`beijing`→北京）；同时不沉到常用单字之下太远，让英文精确候选
/// 在分页首屏仍可见（`beijing`→Beijing 排在约第 9 位）。无拼音切分时（`ok`/`github`）
/// 英文候选是唯一来源，自然成流首位；仍高于不完整前缀里的低频单字（`ok` 的 哦/噢
/// 约 −7.9×SCALE），保持 `ok`→OK。
pub const ENGLISH_EXACT_BASE: i64 = -5 * Score::SCALE;

/// 英文前缀补全（无拼音切分路径时启用）的基准分，逐条递减 1；低于精确词。
pub const ENGLISH_PREFIX_BASE: i64 = -10 * Score::SCALE;

/// 全拼单音节完整输入附带英文前缀补全的基准分，逐条递减 1。
/// 取 −20×SCALE：低于单字兜底边最低分（ln(1)−16×SCALE = −16×SCALE），
/// 保证中文候选与全部生僻字都排在英文前缀补全之前，不改变首屏与中文覆盖。
pub const SHORT_ENGLISH_PREFIX_BASE: i64 = -20 * Score::SCALE;

/// 单字母输入（无完整音节切分，如 `b`/`z`/`v`）的常用汉字加成。
/// 单字母原本只能取到英文前缀补全（基准 −10×SCALE）；从此键下的单字词条按词典权重
/// 加 `SINGLE_LETTER_BOOST`，最低档 `ln(1)−16×SCALE+10×SCALE = −6×SCALE`，
/// 与英文精确词（−6×SCALE）同分时词典来源先验在前，整体稳定高于英文前缀补全；
/// 最高档约 7.8×SCALE，仍低于精确符号 18×SCALE、日期 24×SCALE 与短语 40×SCALE。
pub const SINGLE_LETTER_BOOST: i64 = 10 * Score::SCALE;

/// 不完整拼音前缀（P3 真机修复）：无完整切分、但可解释为「完整音节 + 末尾未完成音节前缀」
/// 时，所有前缀候选统一下沉 1×SCALE（尾音节尚未输入完整，信息不完整）。使中英混输精确
/// 命中（0 分，如 `gaibug`→改bug 压过 改不改）与英文精确（−6×SCALE）在仅完整部分命中时
/// 仍保持既有优先级。
pub const INCOMPLETE_PREFIX_PENALTY: i64 = 1 * Score::SCALE;

/// 尾串补全键 `S+[c]` 有命中时，完整部分键 `S` 的候选不再额外下沉（0）：
/// 完整键与补全键只按各自词边分自然排序——常见整词（`shejih`→设计 2.13、`xuexig`→学习 2.13）
/// 天然高于补全出的弱词（设计后/学习过 0.51），而较弱的完整键（`laoshih`→老师 0.52）与
/// 等强补全词（老师会 0.51）则完整键凭词条分略胜，`buzhengc`→不正常（0.54）也能压过
/// `不正`（−0.09）。尾串完全补不出词时才改用 `INCOMPLETE_TAIL_PENALTY_HARD`。
pub const INCOMPLETE_TAIL_PENALTY: i64 = 0;

/// 三音节尾串补全词（`beijingsh`→北京市、`fuwuq`→服务器）的强词优先加成：
/// 仅当补全词条目分达到 [`TAIL_COMPLETE_STRONG_MIN_SCORE`]（权重约 ≥20 万，真正的高频词，
/// 区别于「老师会」「设计后」这类固定 10 万分的弱短语）时加 1×SCALE，
/// 让用户多打的尾字母补成的高频整词压过忽略尾字母的较短完整词（北京市 > 北京、服务器 > 服务），
/// 同时不破坏 `laoshih`→老师、`shejih`→设计、`buzhengc`→不正常 的既有契约。
pub const TAIL_COMPLETE_STRONG_BONUS: i64 = 1 * Score::SCALE;

/// 三音节尾串补全词获得 [`TAIL_COMPLETE_STRONG_BONUS`] 的最小条目分（约对应权重 20 万）。
pub const TAIL_COMPLETE_STRONG_MIN_SCORE: i32 = 50_000;

/// 尾音补全候选（完整切分后的尾串补全，如 `shangha`→上海、`jintia`→今天）的**短词**
/// （2–3 音节）词典条目最低分：条目分是 `ln(权重)×SCALE`，此门槛约对应权重 20 万，
/// 过滤 `wo+meng`→我盟（权重 2155）、`fu+hang`→复航（权重 3333）以及「老关/老光」这类
/// 低频 2–3 字词，避免它们插进完整输入（`women`、`fuhan`、`laogua`）的页面挤掉原有候选；
/// 常用短词（上海 502185→53740、北京 1119506→57316、电话 502776→53770 等）高于此门槛。
/// ≥4 音节长词的尾音补全不设此门槛（长词补全词典条目本就稀少，`进一步加强 197585→49910`
/// 这类 5 字高频词分也低于 50000），保留在 `emit_prefix_key` 中按音节数豁免。
pub const TAIL_COMPLETE_MIN_BASE: i32 = 50_000;

/// 尾音补全候选进入前列的名额上限（2 条）：补全词分数高于完整精确整词时（`zhihu` 的
/// 只会/智慧、`youxi` 的 有些/优秀），只允许最强的 2 条保持原分，其余统一下沉
/// [`TAIL_COMPLETE_OVERFLOW_PENALTY`]，让完整切分下的精确同音词（`youxi` 的有戏/右膝/有喜）
/// 仍能留在 top7（C3 同音异义可发现），同时不牺牲高频整词补全（`shangha`→上海、
/// `zhonggu`→中国、`dianhu`→电话、`jintia`→今天）成为首候选。
pub const TAIL_COMPLETE_FRONT_LIMIT: usize = 2;

/// 超出 [`TAIL_COMPLETE_FRONT_LIMIT`] 的尾音补全候选下沉量（3×SCALE）。
pub const TAIL_COMPLETE_OVERFLOW_PENALTY: i64 = 3 * Score::SCALE;

/// 尾串补全键 `S+[c]` 全部无命中时（如 `ok`：`o` 可完整切分但 `k*` 补不出任何词），
/// 完整部分键 `S` 的候选额外下沉 6×SCALE（连同统一 1×SCALE 共 7×SCALE）：
/// 把 `o` 的单字（哦 −0.91×SCALE 等）压到英文精确 `OK`（−6×SCALE）之下，保持 `ok`→OK。
pub const INCOMPLETE_TAIL_PENALTY_HARD: i64 = 6 * Score::SCALE;

/// 中英混输词（`cn_en` 表，整串精确匹配）基准分，逐条递减 1。
/// 取 0：高于低频拼音词与单字（如 `agu` 的“阿古”、`oxing` 的“欧星”），
/// 低于常见整词（如 `nihao` 的“你好”约 5.2×SCALE）。
pub const MIXED_BASE_SCORE: i64 = 0;

/// 置顶（pin）加成（P2 C13）：置顶词在自身候选分之上加 `PIN_BOOST`，成为最高优先级分组
/// （组内仍按原候选分排序）。普通候选最高约 15×SCALE（已学整词），自定义短语基准 40×SCALE，
/// 置顶最小约 4×SCALE（未学单字）+ 56×SCALE = 60×SCALE，恒高于短语与普通候选。
pub const PIN_BOOST: i64 = 56 * Score::SCALE;

/// 自定义短语（精确代码命中）基准分，逐条递减 1（按短语表内顺序）。
/// 取 40×SCALE：高于日期 24×SCALE、符号 18×SCALE 与一切普通词条候选（约 ≤15×SCALE），
/// 低于置顶分组（≥60×SCALE）——对应“置顶 > 自定义短语精确命中 > 其他”。
pub const PHRASE_BASE_SCORE: i64 = 40 * Score::SCALE;

/// 内置小工具（农历/数字金额大写/计算器/UUID/Unicode）触发候选基准分，逐条递减 1。
/// 取 26×SCALE：高于日期 24×SCALE、符号 18×SCALE 与英文精确 −6×SCALE，
/// 低于自定义短语 40×SCALE 与置顶；触发词均不与合法拼音切分冲突（整串命中即唯一来源）。
pub const TOOL_BASE_SCORE: i64 = 26 * Score::SCALE;

/// 词典条目分 → 是否属于「代词开头三字碎片」（命中时不作为候选发射）。
///
/// base 里混有少量以代词开头、权重极低的 3 字口语切分碎片（`你哈哦 1`、`尼哈哦 1`、
/// `你哈噢 1`、`我下午 1` 等），在输入 `nihao` 这类同音串时会作为三字词条出现在候选页
/// 尾部，观感是「编出来的词」。只清「代词开头 + 3 字 + 权重 < 2000（base < 31133）」：
/// 保留 我爱你(169455) / 你好吗(24275) / 我明天(19955) 等有语料权重的真实口语短句；
/// 2 字条目一律不动（C3 的低权重真词如 长案111 / 信安119 / 何难401 / 考释2 / 宝安11 都在此列，
/// 过滤 2 字会误伤真词，且代词开头 2 字如 我洗/我靠/你俩 属真实口语组合或实词）。
/// 占位短语库（ext/tencent）的代词开头 3 字碎片已在编译期整体不编译，不依赖此函数。
pub fn is_fragment_word(text: &str, base: i32) -> bool {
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
    n == 3 && base < 31_133
}

#[inline]
pub fn edge_score(entry_score: i32, single_char: bool) -> i64 {
    entry_score as i64
        - if single_char {
            CHAR_EDGE_PENALTY
        } else {
            WORD_EDGE_PENALTY
        }
}

/// 来源先验类别序（越小越优先；用于同分 tie-break）。
pub fn source_rank(src: CandidateSource) -> u8 {
    match src {
        CandidateSource::BuiltinPhrase => 0,
        CandidateSource::UserPhrase => 1,
        CandidateSource::UserLearned => 2,
        CandidateSource::Dictionary => 3,
        CandidateSource::EnglishLexicon => 4,
        CandidateSource::DateRule => 5,
        CandidateSource::ToolRule => 6,
        CandidateSource::SymbolTable => 7,
        CandidateSource::EmojiTable => 8,
    }
}

#[inline]
fn source_id(src: CandidateSource) -> u8 {
    match src {
        CandidateSource::Dictionary => 0,
        CandidateSource::UserPhrase => 1,
        CandidateSource::UserLearned => 2,
        CandidateSource::BuiltinPhrase => 3,
        CandidateSource::EnglishLexicon => 4,
        CandidateSource::DateRule => 5,
        CandidateSource::ToolRule => 6,
        CandidateSource::SymbolTable => 7,
        CandidateSource::EmojiTable => 8,
    }
}

/// tie-break 全序：分数降序 → 先验类别序 → 词条长度降序 → 词文本字节序升序 → 来源 id 升序。
pub fn cmp_candidates(a: &Candidate, b: &Candidate) -> Ordering {
    cmp_candidates_text(a, &a.text, b, &b.text)
}

/// 与 `cmp_candidates` 全序相同，但 `b` 的文本由外部给出（`b.text` 视为空）。
/// 供候选表以键保存文本、值内文本置空时做比较（避免每次插入都克隆文本）。
pub(crate) fn cmp_candidate_with_text(a: &Candidate, b: &Candidate, b_text: &str) -> Ordering {
    cmp_candidates_text(a, &a.text, b, b_text)
}

/// 与 `cmp_candidates` 全序相同，两边文本都由外部给出：用于候选文本尚未（或
/// 不）分配 `String` 时的比较（候选表键存文本 / 发射去分配路径），不产生任何分配。
pub(crate) fn cmp_candidates_text(
    a: &Candidate,
    a_text: &str,
    b: &Candidate,
    b_text: &str,
) -> Ordering {
    // 显式早退：分数/来源类别不同时不再走闭包链，排序热路径少一层状态机。
    let ord = b.score.0.cmp(&a.score.0);
    if ord != Ordering::Equal {
        return ord;
    }
    let ord = source_rank(a.source).cmp(&source_rank(b.source));
    if ord != Ordering::Equal {
        return ord;
    }
    let ord = text_char_len(b_text).cmp(&text_char_len(a_text));
    if ord != Ordering::Equal {
        return ord;
    }
    let ord = a_text.as_bytes().cmp(b_text.as_bytes());
    if ord != Ordering::Equal {
        return ord;
    }
    source_id(a.source).cmp(&source_id(b.source))
}

/// 文本的 Unicode 标量个数（等价 `s.chars().count()`）：UTF-8 非续字节数即码点数，
/// 逐字节查位掩码比解码迭代更省（仅用于排序 tie-break 与长度门槛判断）。
#[inline]
pub(crate) fn text_char_len(s: &str) -> usize {
    s.as_bytes().iter().filter(|b| (**b & 0xC0) != 0x80).count()
}

/// 是否恰好一个 Unicode 标量（等价 `s.chars().count() == 1`）：看首字节对应的
/// UTF-8 序列长度是否等于总字节数，O(1) 判定，不做解码遍历。
#[inline]
pub(crate) fn is_one_char(s: &str) -> bool {
    let b = s.as_bytes();
    let Some(&first) = b.first() else {
        return false;
    };
    let need = match first {
        0x00..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        // 非法首字节不在合法 &str 中，保守退回通用口径。
        _ => return s.chars().count() == 1,
    };
    b.len() == need
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CandidateKind, Span};

    fn c(text: &str, score: i64, src: CandidateSource) -> Candidate {
        Candidate {
            text: text.to_string(),
            comment: None,
            source: src,
            kind: CandidateKind::Word,
            span: Span::new(0, 2),
            score: Score(score),
        }
    }

    #[test]
    fn order_rules() {
        let mut v = vec![
            c("乙", 100, CandidateSource::Dictionary),
            c("甲", 100, CandidateSource::Dictionary),
            c("甲甲", 100, CandidateSource::Dictionary),
            c("丙", 200, CandidateSource::Dictionary),
            c("丁", 100, CandidateSource::UserLearned),
        ];
        v.sort_by(cmp_candidates);
        let texts: Vec<&str> = v.iter().map(|c| c.text.as_str()).collect();
        // 分数高者先；同分用户来源先；同分同来源长度长者先；同长度按字节序
        assert_eq!(texts, vec!["丙", "丁", "甲甲", "乙", "甲"]);
    }

    #[test]
    fn log_score_sane() {
        // ln(1)=0，ln(e)≈4096，单调
        assert_eq!(score_from_weight(1), 0);
        let s2 = score_from_weight(2);
        let s10 = score_from_weight(10);
        let s500k = score_from_weight(500_000);
        assert!(0 < s2 && s2 < s10 && s10 < s500k);
        assert!((s500k as f64 / 4096.0 - 13.122).abs() < 0.01);
    }
}
