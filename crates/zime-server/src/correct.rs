//! 全拼输入自动纠错：识别常见手误（多打一个相邻重复字母、相邻字母颠倒）并给出纠正后的拼写。
//!
//! 仅在当前方案为全拼（`rime_ice`）时启用。纠错只针对「原拼写本身不是合法拼音」的明确手误：
//! 1. 纯规则：消掉相邻重复字母后变成合法拼音（如 `baiidu` → `baidu`），直接纠正，不查询引擎；
//! 2. 打分：枚举相邻字母对调 / 删一个多余字母得到的合法拼音，用内置词频比较首候选，
//!    只有纠正后首候选明显比原首候选更常用才纠正（如 `shejih` → `sheji`）。
//!
//! 原拼写本身能切分成合法拼音（`jiucuo`、`caijian`、`yinhao`、`kuohao`、`duicheng` 等）时
//! 一律不做猜测性改写：那类输入本来就有引擎给出的正确候选，换成另一个拼音只会把
//! 正确词「纠」成别的词（纠错→举措、裁剪→财经、引号→一号）。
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

/// 按读音（无声调拼音音节）查常用单字：按词典词频降序，最多返回 `limit` 个。
/// 长句输入时用来给候选栏补充「每个音节对应的常用字」，解决长串拼音里翻不到某个字的问题。
pub fn syllable_chars(syl: &str, limit: usize) -> Vec<String> {
    if limit == 0 {
        return Vec::new();
    }
    char_index()
        .get(syl)
        .map(|v| v.iter().take(limit).cloned().collect())
        .unwrap_or_default()
}

/// 该单字是否读作该音节（按主词典单字读音表）。
/// 用于把候选词里出现过的字归到对应音节的补充字表，保证刚在词里看到的字能以单字选到。
pub fn syllable_has_char(syl: &str, ch: &str) -> bool {
    char_index()
        .get(syl)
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
            if cs.next().is_some() || !('\u{4E00}'..='\u{9FFF}').contains(&c) || info.pinyin.is_empty() {
                continue;
            }
            for p in info.pinyin.split(',') {
                if !is_syllable(p) {
                    continue;
                }
                tmp.entry(p.to_string()).or_default().push((info.freq, w.clone()));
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
    Some(info.pinyin.split(',').any(|p| p == want))
}

/// 模糊音折叠器：把词典读音与输入拼写按当前模糊规则归一到同一「规范形」再比较，
/// 使模糊音开启时各变体（如 mingming / minmin）互相视为精确匹配，排序不再被精确匹配差异打散。
/// 规则必须与 `rime::fuzzy_derive` 的代码一一对应（`zh=z`/`zcs`/`nl`/`fh`/`ng` 等）。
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
        let mut s = syl.to_string();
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
    // 原拼写本身就是合法拼音：不再猜测换位/删字母（否则 jiucuo→jucuo、caijian→caijin
    // 这类把正确词改坏的误纠会大量出现）。纠错只服务于非法拼写。
    if is_valid_pinyin(raw) {
        return (None, false);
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
    fn valid_pinyin_never_corrected() {
        // 曾经被误纠的合法拼音：无论替代拼写首候选词频多高都不能改
        for (raw, first) in [
            ("jiucuo", "纠错"),
            ("caijian", "裁剪"),
            ("yinhao", "引号"),
            ("kuohao", "括号"),
            ("duicheng", "对称"),
            ("shejigao", "设计稿"),
            ("huxian", "弧线"),
            ("anni", "按你"),
        ] {
            let mut probed = false;
            let (got, _) = correct(raw, first, |_| {
                probed = true;
                9_999_999
            });
            assert_eq!(got, None, "{} 是合法拼音，不应被纠错", raw);
            assert!(!probed, "{} 不应进入候选探测", raw);
        }
    }

    #[test]
    fn invalid_pinyin_typo_still_corrected() {
        // 非法拼写（多打/漏打字母）：仍按词频纠正
        assert_eq!(
            correct("baiidu", "白度", |_| 0).0.as_deref(),
            Some("baidu")
        );
        assert_eq!(
            correct("shejih", "深几", |alt| if alt == "sheji" { 502_372 } else { 0 })
                .0
                .as_deref(),
            Some("sheji")
        );
        assert_eq!(
            correct("zhuangtail", "状太", |alt| if alt == "zhuangtai" { 400_000 } else { 0 })
                .0
                .as_deref(),
            Some("zhuangtai")
        );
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
}
