//! 全拼输入自动纠错：识别常见手误（多打一个相邻重复字母、相邻字母颠倒）并给出纠正后的拼写。
//!
//! 仅在当前方案为全拼（`rime_ice`）时启用。纠错分两层：
//! 1. 纯规则：原拼写不是合法拼音、但消掉相邻重复字母后是合法拼音（如 `baiidu` → `baidu`），
//!    直接纠正，不查询引擎；
//! 2. 打分：原文本身能切分（如 `badiu` = `ba`+`diu`）时，枚举相邻字母对调 / 删一个多余字母
//!    得到的合法拼音，用内置词频比较首候选：只有纠正后首候选明显比原首候选更常用才纠正。
//!    这样 `badiu` → `baidu`（百度），而 `xian` 不会因为 `xina` 恰好也是合法拼音被改掉。
//!
//! 词频来自 `rime/shared/cn_dicts/base.dict.yaml`（多字词权重）+ `8105.dict.yaml`（单字权重），
//! 后台线程首次加载后常驻；加载失败时查询一律返回 0，纠错会退化为不生效，不影响正常输入。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

const FREQ_MIN_WEIGHT: u32 = 500;
/// 原拼写首候选的词频达到该值就认为输入已经指向一个常用词，不再考虑纠错。
const RAW_SKIP_SCORE: u32 = 50_000;
/// 纠正后首候选至少要达到的分数（且高于原分数数倍）才采纳。
const CORRECT_MIN_SCORE: u32 = 50_000;

static DICT_DIR: OnceLock<PathBuf> = OnceLock::new();
static FREQ: OnceLock<HashMap<String, u32>> = OnceLock::new();

/// 设置词库目录并后台预热词频表（不阻塞服务启动）。
pub fn init(dict_dir: &std::path::Path) {
    let _ = DICT_DIR.set(dict_dir.to_path_buf());
    let _ = std::thread::Builder::new()
        .name("zime-correct-freq".into())
        .spawn(|| {
            let _ = freq_map();
        });
}

fn freq_map() -> &'static HashMap<String, u32> {
    FREQ.get_or_init(|| {
        let mut map: HashMap<String, u32> = HashMap::new();
        let Some(dir) = DICT_DIR.get() else {
            return map;
        };
        for name in ["base.dict.yaml", "8105.dict.yaml"] {
            let path = dir.join(name);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in text.lines() {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let mut parts = line.split('\t');
                let Some(word) = parts.next() else { continue };
                let rest: Vec<&str> = parts.collect();
                if rest.len() < 2 {
                    continue;
                }
                let Some(w) = rest.last().and_then(|s| s.trim().parse::<u32>().ok()) else {
                    continue;
                };
                if w < FREQ_MIN_WEIGHT {
                    continue;
                }
                let e = map.entry(word.to_string()).or_insert(0);
                if w > *e {
                    *e = w;
                }
            }
        }
        map
    })
}

/// 查一个候选词的频率权重（未知词 / 未加载完成时返回 0）。
pub fn freq(word: &str) -> u32 {
    freq_map().get(word).copied().unwrap_or(0)
}

/// 标准汉语拼音音节表（无声调、ü 写作 v 的拼写亦接受）。
const SYLLABLES: &[&str] = &[
    "a", "ai", "an", "ang", "ao",
    "ba", "bai", "ban", "bang", "bao", "bei", "ben", "beng", "bi", "bian", "biao", "bie",
    "bin", "bing", "bo", "bu",
    "ca", "cai", "can", "cang", "cao", "ce", "cen", "ceng", "cha", "chai", "chan", "chang",
    "chao", "che", "chen", "cheng", "chi", "chong", "chou", "chu", "chua", "chuai", "chuan",
    "chuang", "chui", "chun", "chuo", "ci", "cong", "cou", "cu", "cuan", "cui", "cun", "cuo",
    "da", "dai", "dan", "dang", "dao", "de", "dei", "den", "deng", "di", "dia", "dian", "diao",
    "die", "ding", "diu", "dong", "dou", "du", "duan", "dui", "dun", "duo",
    "e", "ei", "en", "eng", "er",
    "fa", "fan", "fang", "fei", "fen", "feng", "fo", "fou", "fu",
    "ga", "gai", "gan", "gang", "gao", "ge", "gei", "gen", "geng", "gong", "gou", "gu", "gua",
    "guai", "guan", "guang", "gui", "gun", "guo",
    "ha", "hai", "han", "hang", "hao", "he", "hei", "hen", "heng", "hong", "hou", "hu", "hua",
    "huai", "huan", "huang", "hui", "hun", "huo",
    "ji", "jia", "jian", "jiang", "jiao", "jie", "jin", "jing", "jiong", "jiu", "ju", "juan",
    "jue", "jun",
    "ka", "kai", "kan", "kang", "kao", "ke", "kei", "ken", "keng", "kong", "kou", "ku", "kua",
    "kuai", "kuan", "kuang", "kui", "kun", "kuo",
    "la", "lai", "lan", "lang", "lao", "le", "lei", "leng", "li", "lia", "lian", "liang", "liao",
    "lie", "lin", "ling", "liu", "long", "lou", "lu", "luan", "lue", "lun", "luo", "lv", "lve",
    "ma", "mai", "man", "mang", "mao", "me", "mei", "men", "meng", "mi", "mian", "miao", "mie",
    "min", "ming", "miu", "mo", "mou", "mu",
    "na", "nai", "nan", "nang", "nao", "ne", "nei", "nen", "neng", "ni", "nian", "niang", "niao",
    "nie", "nin", "ning", "niu", "nong", "nou", "nu", "nuan", "nue", "nuo", "nv", "nve",
    "o", "ou",
    "pa", "pai", "pan", "pang", "pao", "pei", "pen", "peng", "pi", "pian", "piao", "pie", "pin",
    "ping", "po", "pou", "pu",
    "qi", "qia", "qian", "qiang", "qiao", "qie", "qin", "qing", "qiong", "qiu", "qu", "quan",
    "que", "qun",
    "ran", "rang", "rao", "re", "ren", "reng", "ri", "rong", "rou", "ru", "rua", "ruan", "rui",
    "run", "ruo",
    "sa", "sai", "san", "sang", "sao", "se", "sen", "seng", "sha", "shai", "shan", "shang",
    "shao", "she", "shei", "shen", "sheng", "shi", "shou", "shu", "shua", "shuai", "shuan",
    "shuang", "shui", "shun", "shuo", "si", "song", "sou", "su", "suan", "sui", "sun", "suo",
    "ta", "tai", "tan", "tang", "tao", "te", "teng", "ti", "tian", "tiao", "tie", "ting", "tong",
    "tou", "tu", "tuan", "tui", "tun", "tuo",
    "wa", "wai", "wan", "wang", "wei", "wen", "weng", "wo", "wu",
    "xi", "xia", "xian", "xiang", "xiao", "xie", "xin", "xing", "xiong", "xiu", "xu", "xuan",
    "xue", "xun",
    "ya", "yan", "yang", "yao", "ye", "yi", "yin", "ying", "yo", "yong", "you", "yu", "yuan",
    "yue", "yun",
    "za", "zai", "zan", "zang", "zao", "ze", "zei", "zen", "zeng", "zha", "zhai", "zhan",
    "zhang", "zhao", "zhe", "zhei", "zhen", "zheng", "zhi", "zhong", "zhou", "zhu", "zhua",
    "zhuai", "zhuan", "zhuang", "zhui", "zhun", "zhuo", "zi", "zong", "zou", "zu", "zuan", "zui",
    "zun", "zuo",
];

fn is_syllable(s: &str) -> bool {
    SYLLABLES.binary_search(&s).is_ok()
}

/// 判断整串是否可切分成合法拼音音节（DP，最大音节长度 6）。
pub fn is_valid_pinyin(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || !b.iter().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    let n = b.len();
    let mut dp = vec![false; n + 1];
    dp[0] = true;
    for i in 0..n {
        if !dp[i] {
            continue;
        }
        let max = (i + 6).min(n);
        for j in (i + 1)..=max {
            let slice = std::str::from_utf8(&b[i..j]).unwrap_or("");
            if is_syllable(slice) {
                dp[j] = true;
            }
        }
    }
    dp[n]
}

/// 消掉相邻重复字母后是否变成合法拼音：仅当原串本身不合法时纠正（如 `baiidu` → `baidu`）。
/// 原串合法时不动，避免把 `faan`（fa+an）、`benneng`（ben+neng）这类跨音节重复改坏。
fn dedupe_typo(raw: &str) -> Option<String> {
    if is_valid_pinyin(raw) {
        return None;
    }
    let mut out = String::with_capacity(raw.len());
    let mut last: Option<char> = None;
    for ch in raw.chars() {
        if Some(ch) == last {
            continue;
        }
        out.push(ch);
        last = Some(ch);
    }
    if out != raw && is_valid_pinyin(&out) {
        Some(out)
    } else {
        None
    }
}

/// 给定原拼写和它的首候选，返回 (纠正后的拼写, 是否探测过候选拼写)。
/// `probe(alt)` 返回候选纠正拼写 `alt` 的首候选词频（由调用方查询 Rime 得到）。
/// 第二个返回值用于告诉调用方：即使没采纳纠正，Rime 会话也被探测改写过，需要恢复原拼写。
pub fn correct(raw: &str, raw_first: &str, mut probe: impl FnMut(&str) -> u32) -> (Option<String>, bool) {
    if raw.len() < 3 || !raw.bytes().all(|b| b.is_ascii_lowercase()) {
        return (None, false);
    }
    if let Some(d) = dedupe_typo(raw) {
        return (Some(d), false);
    }
    if raw.len() < 4 {
        return (None, false);
    }
    let raw_score = freq(raw_first);
    if raw_score >= RAW_SKIP_SCORE {
        return (None, false);
    }
    let chars: Vec<char> = raw.chars().collect();
    let mut alts: Vec<String> = Vec::new();
    let push_alt = |s: String, alts: &mut Vec<String>| {
        if s != raw && is_valid_pinyin(&s) && !alts.contains(&s) {
            alts.push(s);
        }
    };
    // 相邻字母对调（如 badiu → baidu / badui）
    for i in 0..chars.len().saturating_sub(1) {
        if chars[i] == chars[i + 1] {
            continue;
        }
        let mut v = chars.clone();
        v.swap(i, i + 1);
        push_alt(v.into_iter().collect(), &mut alts);
    }
    // 删一个多余字母（如 baidiu → baidu）；长度至少 5 才启用，避免打字中途把前缀纠正掉
    if chars.len() >= 5 {
        for i in 0..chars.len() {
            let mut v = chars.clone();
            v.remove(i);
            push_alt(v.into_iter().collect(), &mut alts);
        }
    }
    if alts.is_empty() {
        return (None, false);
    }
    let floor = raw_score.saturating_mul(4).max(CORRECT_MIN_SCORE);
    let mut best: Option<(String, u32)> = None;
    for alt in alts.into_iter().take(16) {
        let score = probe(&alt);
        if score >= floor && best.as_ref().map_or(true, |(_, b)| score > *b) {
            best = Some((alt, score));
        }
    }
    (best.map(|(a, _)| a), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllables_sorted() {
        for w in SYLLABLES.windows(2) {
            assert!(w[0] < w[1], "音节表未排序: {} >= {}", w[0], w[1]);
        }
    }

    #[test]
    fn pinyin_validation() {
        for w in ["baidu", "badiu", "baidiu", "xian", "zhongguo", "faan", "benneng"] {
            assert!(is_valid_pinyin(w), "{} 应为合法拼音", w);
        }
        for w in ["baii", "baiidu", "baiud", "baiduu"] {
            assert!(!is_valid_pinyin(w), "{} 应为非法拼音", w);
        }
    }

    #[test]
    fn dedupe_only_when_invalid() {
        assert_eq!(dedupe_typo("baiidu").as_deref(), Some("baidu"));
        assert_eq!(dedupe_typo("baiduu").as_deref(), Some("baidu"));
        assert_eq!(dedupe_typo("faan"), None);
        assert_eq!(dedupe_typo("benneng"), None);
    }
}
