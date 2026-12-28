//! 宿主侧拼音辅助表：词频、读音匹配、单字表（按读音查常用字）与拼写切分/模糊音折叠。
//!
//! 词频来自随包的宿主词表目录 `engine/host`（`base.dict.yaml` 多字词权重 + `8105.dict.yaml`
//! 单字权重与读音），后台线程首次加载后常驻；加载失败时查询一律返回 0，
//! 单字表为空，不影响正常输入（排序退化为不按词频/读音校验，长句补充退化为按位置归字）。
//! 拼写切分、音节计数与模糊音折叠为纯规则算法，不依赖词表。纠错由自研引擎会话内部完成。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

const FREQ_MIN_WEIGHT: u32 = 500;

static DICT_DIR: OnceLock<PathBuf> = OnceLock::new();
/// 词典词条信息：权重 + 读音（去空格小写拼音，多音字用逗号分隔）。
struct WordInfo {
    freq: u32,
    pinyin: String,
}
static INFO: OnceLock<HashMap<String, WordInfo>> = OnceLock::new();

/// 设置词库目录并后台预热词频表（不阻塞服务启动）。
pub fn init(dict_dir: &std::path::Path) {
    let _ = DICT_DIR.set(dict_dir.to_path_buf());
    let _ = std::thread::Builder::new()
        .name("zime-correct-freq".into())
        .spawn(|| {
            let _ = info_map();
        });
}

fn info_map() -> &'static HashMap<String, WordInfo> {
    INFO.get_or_init(|| {
        let mut map: HashMap<String, WordInfo> = HashMap::new();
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
                // 读音列：只接受纯小写 ASCII 字母/空格/撇号的拼音（多字词音节以空格分隔）
                let py_raw = rest[0].trim();
                let py_ok = !py_raw.is_empty()
                    && py_raw
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c == ' ' || c == '\'');
                let e = map.entry(word.to_string()).or_insert_with(|| WordInfo {
                    freq: 0,
                    pinyin: String::new(),
                });
                if w >= FREQ_MIN_WEIGHT && w > e.freq {
                    e.freq = w;
                }
                if py_ok {
                    let py: String = py_raw.chars().filter(|c| c.is_ascii_alphabetic()).collect();
                    if !py.is_empty() && !e.pinyin.split(',').any(|x| x == py) {
                        if !e.pinyin.is_empty() {
                            e.pinyin.push(',');
                        }
                        e.pinyin.push_str(&py);
                    }
                }
            }
        }
        map
    })
}

/// 查一个候选词的频率权重（未知词 / 未加载完成时返回 0）。
pub fn freq(word: &str) -> u32 {
    info_map().get(word).map(|i| i.freq).unwrap_or(0)
}

/// 该词是否已被主词典（base / 8105）收录。
pub fn in_dict(word: &str) -> bool {
    info_map().contains_key(word)
}

/// 汉字判定：CJK 统一表意文字所有区块（含扩展 A–I 与兼容表意文字）。
/// 宿主所有「是不是汉字」的地方统一走这里，避免漏掉基本区以外的生僻字
/// （8105 字表里有 287 个扩展区字，如 㞎 / 𰻝 / 𤭢 / 𩽾）。
pub fn is_han_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2EBEF
            | 0x2EBF0..=0x2EE5F
            | 0x2F800..=0x2FA1F
            | 0x30000..=0x323AF
    )
}

/// 音节别名归一：输入里的 `lue` / `nue` 视作词库规范拼写 `lve` / `nve`
/// （与引擎输入别名、rime 的 `derive/^([nl])ve$/$1ue/` 一致）。
/// 词典读音表按规范拼写建键，查表与读音比较前都要先归一。
pub fn canonical_syllable(s: &str) -> &str {
    match s {
        "lue" => "lve",
        "nue" => "nve",
        _ => s,
    }
}

/// 整串拼写的音节别名归一：能切成合法音节时逐音节替换，切不动时原样返回。
pub fn canonical_spelling(s: &str) -> String {
    match split_syllables(s) {
        Some(syls) => syls.iter().map(|x| canonical_syllable(x)).collect(),
        None => s.to_string(),
    }
}

/// 按读音（无声调拼音音节）查常用单字：按词典词频降序，最多返回 `limit` 个。
/// 长句输入时用来给候选栏补充「每个音节对应的常用字」，解决长串拼音里翻不到某个字的问题。
pub fn syllable_chars(syl: &str, limit: usize) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }
    char_index()
        .get(canonical_syllable(syl))
        .map(|v| v.iter().take(limit).cloned().collect())
        .unwrap_or_default()
}

/// 该单字是否读作该音节（按主词典单字读音表）。
/// 用于把候选词里出现过的字归到对应音节的补充字表，保证刚在词里看到的字能以单字选到。
pub fn syllable_has_char(syl: &str, ch: &str) -> bool {
    char_index()
        .get(canonical_syllable(syl))
        .map(|v| v.iter().any(|c| c == ch))
        .unwrap_or(false)
}

/// 单字读音表是否已加载（词典目录已设置且读到字表）。
pub fn syllable_index_ready() -> bool {
    !char_index().is_empty()
}

/// 音节 → 常用单字表（按词频降序）。首次使用时从主词典一次性建好。
static CHAR_INDEX: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();

fn char_index() -> &'static HashMap<String, Vec<String>> {
    CHAR_INDEX.get_or_init(|| {
        let mut tmp: HashMap<String, Vec<(u32, String)>> = HashMap::new();
        for (w, info) in info_map() {
            let mut cs = w.chars();
            let Some(c) = cs.next() else { continue };
            if cs.next().is_some() || !is_han_char(c) || info.pinyin.is_empty() {
                continue;
            }
            for p in info.pinyin.split(',') {
                if !is_syllable(p) {
                    continue;
                }
                tmp.entry(canonical_syllable(p).to_string())
                    .or_default()
                    .push((info.freq, w.clone()));
            }
        }
        tmp.into_iter()
            .map(|(k, mut v)| {
                v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                v.dedup_by(|a, b| a.1 == b.1);
                (k, v.into_iter().map(|x| x.1).collect())
            })
            .collect()
    })
}

/// 候选词的读音是否与当前拼写一致：`Some(true)` 一致，`Some(false)` 不一致（引擎的
/// 模糊音/邻键纠错候选），`None` 未知（词典查不到该词或该词读音不可用）。
/// 只在全拼方案调用；拼写会先去掉撇号等非字母数字字符再与词典读音比较。
pub fn pinyin_matches(word: &str, spelling: &str) -> Option<bool> {
    let info = info_map().get(word)?;
    if info.pinyin.is_empty() {
        return None;
    }
    let want: String = spelling
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if want.is_empty() {
        return None;
    }
    let want = canonical_spelling(&want);
    Some(info.pinyin.split(',').any(|p| p == want))
}

/// 模糊音折叠器：把词典读音与输入拼写按当前模糊规则归一到同一「规范形」再比较，
/// 使模糊音开启时各变体（如 mingming / minmin）互相视为精确匹配，排序不再被精确匹配差异打散。
/// 规则必须与旧宿主适配层的模糊代码一一对应（`zh=z`/`zcs`/`nl`/`fh`/`ng` 等）。
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FuzzyFold {
    zh_z: bool,
    ch_c: bool,
    sh_s: bool,
    n_l: bool,
    f_h: bool,
    an_ang: bool,
    en_eng: bool,
    in_ing: bool,
}

impl FuzzyFold {
    /// 从配置里的逗号分隔模糊音代码构造折叠器（空串 / 未知代码 → 恒等折叠）。
    pub fn from_csv(csv: &str) -> Self {
        let codes: Vec<&str> = csv.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        let has = |xs: &[&str]| codes.iter().any(|c| xs.contains(c));
        FuzzyFold {
            zh_z: has(&["zh=z", "zh-z", "z-zh", "zcs"]),
            ch_c: has(&["ch=c", "ch-c", "c-ch", "zcs"]),
            sh_s: has(&["sh=s", "sh-s", "s-sh", "zcs"]),
            n_l: has(&["n=l", "n-l", "l-n", "nl"]),
            f_h: has(&["f=h", "f-h", "h-f", "fh"]),
            an_ang: has(&["an=ang", "an-ang", "ang-an", "ng"]),
            en_eng: has(&["en=eng", "en-eng", "eng-en", "ng"]),
            in_ing: has(&["in=ing", "in-ing", "ing-in", "ng"]),
        }
    }

    /// 没有任何模糊规则生效（等于原精确比较）。
    pub fn is_inert(&self) -> bool {
        !(self.zh_z || self.ch_c || self.sh_s || self.n_l || self.f_h || self.an_ang || self.en_eng || self.in_ing)
    }

    /// 归一单个音节：声母（zh→z、ch→c、sh→s、n→l、f→h）与韵尾（ang→an、eng→en、ing→in）。
    fn fold_syl(&self, syl: &str) -> String {
        let mut s = canonical_syllable(syl).to_string();
        if self.in_ing && s.ends_with("ing") {
            s.truncate(s.len() - 1);
        } else if self.en_eng && s.ends_with("eng") {
            s.truncate(s.len() - 1);
        } else if self.an_ang && s.ends_with("ang") {
            s.truncate(s.len() - 1);
        }
        if self.zh_z && s.starts_with("zh") {
            s.remove(1);
        } else if self.ch_c && s.starts_with("ch") {
            s.remove(1);
        } else if self.sh_s && s.starts_with("sh") {
            s.remove(1);
        } else if self.n_l && s.starts_with('n') && !s.starts_with("ng") {
            s.replace_range(0..1, "l");
        } else if self.f_h && s.starts_with('f') {
            s.replace_range(0..1, "h");
        }
        s
    }

    /// 把（无空格）拼音串归一到规范形：小数音节切分，切不动就原样返回（英文等非拼音不参与折叠）。
    pub fn fold_spelling(&self, spelling: &str) -> String {
        let cleaned: String = spelling
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if self.is_inert() {
            return cleaned;
        }
        match split_syllables(&cleaned) {
            Some(syls) => syls.iter().map(|s| self.fold_syl(s)).collect(),
            None => cleaned,
        }
    }

    /// 归一词典读音串（无空格，可能是多音字逗号分隔的多个读音之一）。
    fn fold_pinyin(&self, py: &str) -> String {
        if self.is_inert() {
            return py.to_string();
        }
        match split_syllables(py) {
            Some(syls) => syls.iter().map(|s| self.fold_syl(s)).collect(),
            None => py.to_string(),
        }
    }

    /// 候选词读音是否与（已折叠的）拼写匹配：`Some(true)` 一致，`Some(false)` 不一致，`None` 未知。
    pub fn matches_folded(&self, word: &str, folded_want: &str) -> Option<bool> {
        let info = info_map().get(word)?;
        if info.pinyin.is_empty() || folded_want.is_empty() {
            return None;
        }
        Some(info.pinyin.split(',').any(|p| self.fold_pinyin(p) == folded_want))
    }
}

/// 纯判定：给定候选词读音串（逗号分隔多读音）与输入拼写，是否属于模糊音命中
/// （精确读音与拼写不一致，但按模糊规则折叠后一致）。不依赖词典，便于单测。
#[allow(dead_code)]
pub fn fuzzy_hit_with_pinyin(pinyin: &str, spelling: &str, fuzzy: &FuzzyFold) -> bool {
    if fuzzy.is_inert() || pinyin.is_empty() || spelling.is_empty() {
        return false;
    }
    let folded_want = fuzzy.fold_spelling(spelling);
    pinyin
        .split(',')
        .any(|p| p != spelling && fuzzy.fold_pinyin(p) == folded_want)
}

/// 把无空格拼写切成最少个数的合法音节（DP 回溯）；切不动返回 None。
pub fn split_syllables(s: &str) -> Option<Vec<&str>> {
    let b = s.as_bytes();
    if b.is_empty() || !b.iter().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    let n = b.len();
    let mut dp = vec![usize::MAX; n + 1];
    let mut prev = vec![0usize; n + 1];
    dp[0] = 0;
    for j in 1..=n {
        let lo = j.saturating_sub(6);
        for i in lo..j {
            if dp[i] == usize::MAX {
                continue;
            }
            let slice = &s[i..j];
            if is_syllable(slice) && dp[i] + 1 < dp[j] {
                dp[j] = dp[i] + 1;
                prev[j] = i;
            }
        }
    }
    if dp[n] == usize::MAX {
        return None;
    }
    let mut out = Vec::new();
    let mut j = n;
    while j > 0 {
        let i = prev[j];
        out.push(&s[i..j]);
        j = i;
    }
    out.reverse();
    Some(out)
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

/// 把拼写切成合法音节，返回最少音节个数（DP，按音节表可完全切分时）。
/// 音节边界有歧义时取最少音节数的切分：如 `baoxiangongsi` 是 bao+xian+gong+si（4 音），
/// 不能按最长匹配切成 bao+xiang+o+n+g+si（× 多出 2 个音）；`xian` 仍算 1 个音。
/// 整串不能完全切成合法音节时退回逐字符最长匹配计数（仍用于单/多音节判断）。
pub fn syllable_count(s: &str) -> usize {
    let b = s.as_bytes();
    let n = b.len();
    if n > 0 && b.iter().all(|c| c.is_ascii_lowercase()) {
        let mut dp = vec![usize::MAX; n + 1];
        dp[n] = 0;
        for i in (0..n).rev() {
            let max = (i + 6).min(n);
            for j in (i + 1..=max).rev() {
                if let Ok(slice) = std::str::from_utf8(&b[i..j]) {
                    if is_syllable(slice) && dp[j] != usize::MAX {
                        let v = dp[j] + 1;
                        if v < dp[i] {
                            dp[i] = v;
                        }
                    }
                }
            }
        }
        if dp[0] != usize::MAX {
            return dp[0];
        }
    }
    let mut i = 0usize;
    let mut count = 0usize;
    while i < n {
        let mut step = 1usize;
        let max = (i + 6).min(n);
        for j in (i + 1..=max).rev() {
            if let Ok(slice) = std::str::from_utf8(&b[i..j]) {
                if is_syllable(slice) {
                    step = j - i;
                    break;
                }
            }
        }
        i += step;
        count += 1;
    }
    count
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
    fn syllable_counts() {
        assert_eq!(syllable_count("shi"), 1);
        assert_eq!(syllable_count("xian"), 1);
        assert_eq!(syllable_count("anniu"), 2);
        assert_eq!(syllable_count("zhuangtai"), 2);
    }

    #[test]
    fn syllable_boundary_ambiguity() {
        // 最长匹配会把 xian+gong 的 g 吃成 xiang，多算出 2 个音；DP 取最少音节切分
        assert_eq!(syllable_count("baoxiangongsi"), 4);
        assert_eq!(syllable_count("youxianzerengongsi"), 6);
        assert_eq!(syllable_count("youxiangongsi"), 4);
        assert_eq!(syllable_count("gufenyouxiangongsi"), 6);
        assert_eq!(syllable_count("xianzai"), 2);
        assert_eq!(syllable_count("fangan"), 2);
        // 非法拼写仍能给出非零计数
        assert!(syllable_count("nihk") >= 1);
    }

    #[test]
    fn fuzzy_hit_with_pinyin_marks_only_real_fuzzy_matches() {
        let zh_z = FuzzyFold::from_csv("zh=z");
        assert!(fuzzy_hit_with_pinyin("zhi", "zi", &zh_z));
        assert!(!fuzzy_hit_with_pinyin("zhi", "zhi", &zh_z));
        assert!(!fuzzy_hit_with_pinyin("zhi", "zi", &FuzzyFold::from_csv("")));
        assert!(!fuzzy_hit_with_pinyin("", "zi", &zh_z));
        assert!(!fuzzy_hit_with_pinyin("zhi", "", &zh_z));
        let all = FuzzyFold::from_csv("zh=z,ch=c,sh=s,n=l,f=h,an=ang,en=eng,in=ing");
        assert!(fuzzy_hit_with_pinyin("zhongguo", "zongguo", &all));
        assert!(!fuzzy_hit_with_pinyin("zhongguo", "zhongguo", &all));
    }

    #[test]
    fn fuzzy_fold_equivalence() {
        // 空规则：恒等
        let off = FuzzyFold::from_csv("");
        assert!(off.is_inert());
        assert_eq!(off.fold_spelling("mingming"), "mingming");

        // 仅开 in=ing：mingming 与 minmin 折成同一个规范形
        let ng = FuzzyFold::from_csv("in=ing");
        assert!(!ng.is_inert());
        assert_eq!(ng.fold_spelling("mingming"), "minmin");
        assert_eq!(ng.fold_spelling("minmin"), "minmin");
        assert_eq!(ng.fold_spelling("jin"), "jin");
        assert_eq!(ng.fold_spelling("jing"), "jin");

        // 全开（设置界面「对称档」）：各变体折成同一形式
        let all = FuzzyFold::from_csv("zh=z,ch=c,sh=s,n=l,f=h,an=ang,en=eng,in=ing");
        assert_eq!(all.fold_spelling("zhuangtai"), all.fold_spelling("zuangtai"));
        assert_eq!(all.fold_spelling("nengliang"), all.fold_spelling("lengliang"));
        assert_eq!(all.fold_spelling("zhongguo"), "zongguo");
        assert_eq!(all.fold_spelling("shurufa"), "suruha");
        assert_eq!(all.fold_spelling("chumen"), "cumen");
        assert_eq!(all.fold_spelling("fenghuang"), "henhuan");

        // 旧版整档代码也要生效
        let old = FuzzyFold::from_csv("zcs,nl,fh,ng");
        assert!(!old.is_inert());
        assert_eq!(old.fold_spelling("zhongguo"), "zongguo");
        assert_eq!(old.fold_spelling("mingming"), "minmin");
        assert_eq!(old.fold_spelling("nengliang"), "lenlian");
    }

    #[test]
    fn split_syllables_dp() {
        assert_eq!(split_syllables("mingming"), Some(vec!["ming", "ming"]));
        assert_eq!(split_syllables("zhuangtai"), Some(vec!["zhuang", "tai"]));
        assert_eq!(split_syllables("baoxiangongsi"), Some(vec!["bao", "xian", "gong", "si"]));
        assert_eq!(split_syllables("zzz"), None);
    }

    #[test]
    fn han_char_covers_extensions() {
        // 基本区与扩展 A/B/G（8105 字表里的生僻字）
        assert!(is_han_char('中') && is_han_char('㞎') && is_han_char('𤭢') && is_han_char('𰻝'));
        assert!(is_han_char('𩽾') && is_han_char('䅟') && is_han_char('𬭛'));
        assert!(!is_han_char('a') && !is_han_char('1') && !is_han_char('，') && !is_han_char('😀'));
    }

    #[test]
    fn lue_nue_input_alias() {
        // lue/nue 是 lve/nve 的输入别名：切分保持 1 音节，读音比较/查表前归一
        assert_eq!(split_syllables("lue"), Some(vec!["lue"]));
        assert_eq!(split_syllables("lueguo"), Some(vec!["lue", "guo"]));
        assert_eq!(split_syllables("nuedai"), Some(vec!["nue", "dai"]));
        assert_eq!(canonical_syllable("lue"), "lve");
        assert_eq!(canonical_syllable("nue"), "nve");
        assert_eq!(canonical_syllable("luo"), "luo");
        assert_eq!(canonical_spelling("lueguo"), "lveguo");
        assert_eq!(canonical_spelling("nuedai"), "nvedai");
        assert_eq!(canonical_spelling("hello"), "hello");
        // 模糊折叠也归一到同一规范形（lue 与 lve 等价）
        let ng = FuzzyFold::from_csv("in=ing");
        assert_eq!(ng.fold_spelling("lue"), "lve");
        assert_eq!(ng.fold_spelling("lueguo"), "lveguo");
    }
}
