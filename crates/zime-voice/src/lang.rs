//! 语言层（第 3 步）：整句精修之后的展示规范化与用户词典替换。
//!
//! SenseVoice 整句模型输出带标点与 ITN，但英文一律为大写并用空格与中文隔开
//! （`这个 PPT 我明天`）。这里做三件事：
//! 1. 去掉中文与拉丁字母/数字之间的空格（英文词之间的空格保留）；
//! 2. 常见品牌/缩写/英文词的大小写规范化（`WIFI`→`WiFi`、`GITHUB`→`GitHub`）；
//! 3. 用户词典（同音替换表）按最长匹配做字面替换：`from\tto`（UTF-8，`#` 注释）。
//!
//! 全部是纯文本规则，不依赖模型，按 D-044 不做本地 LLM。

/// 规范大小写表：键为小写形式；值为展示形式。`Meeting room` 这种多词条按整段匹配。
const CANON: &[(&str, &str)] = &[
    // 缩写（全大写）
    ("app", "APP"), ("api", "API"), ("ppt", "PPT"), ("pdf", "PDF"), ("url", "URL"),
    ("hr", "HR"), ("okr", "OKR"), ("kpi", "KPI"), ("sql", "SQL"), ("usb", "USB"),
    ("cpu", "CPU"), ("gpu", "GPU"), ("ram", "RAM"), ("sms", "SMS"), ("vip", "VIP"),
    ("ceo", "CEO"), ("cto", "CTO"), ("cfo", "CFO"), ("pr", "PR"), ("id", "ID"),
    ("ai", "AI"), ("ui", "UI"), ("ux", "UX"), ("pc", "PC"), ("tv", "TV"),
    ("it", "IT"), ("ip", "IP"), ("vpn", "VPN"), ("dns", "DNS"), ("http", "HTTP"),
    ("https", "HTTPS"), ("html", "HTML"), ("css", "CSS"), ("json", "JSON"),
    ("xml", "XML"), ("sdk", "SDK"), ("ide", "IDE"), ("git", "Git"), ("qq", "QQ"),
    // 品牌 / 产品（混合大小写）
    ("wifi", "WiFi"), ("iphone", "iPhone"), ("ipad", "iPad"), ("macbook", "MacBook"),
    ("mac", "Mac"), ("ios", "iOS"), ("macos", "macOS"), ("windows", "Windows"),
    ("chrome", "Chrome"), ("edge", "Edge"), ("excel", "Excel"), ("word", "Word"),
    ("powerpoint", "PowerPoint"), ("onenote", "OneNote"), ("outlook", "Outlook"),
    ("teams", "Teams"), ("github", "GitHub"), ("zoom", "Zoom"), ("wechat", "WeChat"),
    ("alipay", "Alipay"), ("taobao", "Taobao"), ("baidu", "Baidu"), ("tencent", "Tencent"),
    ("google", "Google"), ("apple", "Apple"), ("microsoft", "Microsoft"),
    ("openai", "OpenAI"), ("chatgpt", "ChatGPT"), ("copilot", "Copilot"),
    ("docker", "Docker"), ("linux", "Linux"), ("python", "Python"), ("java", "Java"),
    ("rust", "Rust"), ("javascript", "JavaScript"), ("typescript", "TypeScript"),
    ("react", "React"), ("vue", "Vue"), ("android", "Android"), ("bilibili", "Bilibili"),
    ("youtube", "YouTube"), ("tiktok", "TikTok"), ("notion", "Notion"), ("figma", "Figma"),
    // 普通英文词（小写展示）
    ("order", "order"), ("client", "client"), ("report", "report"), ("delivery", "delivery"),
    ("bug", "bug"), ("meeting", "meeting"), ("room", "room"), ("meeting room", "meeting room"),
    ("email", "email"), ("file", "file"), ("phone", "phone"), ("code", "code"),
    ("test", "test"), ("design", "design"), ("review", "review"), ("demo", "demo"),
    ("plan", "plan"), ("list", "list"), ("todo", "todo"), ("link", "link"),
];

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F
        | 0x3040..=0x30FF | 0xAC00..=0xD7AF)
}

fn is_latin_digit(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// 去掉中文与拉丁/数字之间的空格（保留拉丁词之间、数字之间的空格）。
fn squeeze_cjk_latin_spaces(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == ' ' {
            // 找前一个非空格字符与后一个非空格字符
            let prev = out.chars().rev().find(|x| *x != ' ');
            let next = chars[i..].iter().find(|x| **x != ' ');
            if let (Some(p), Some(n)) = (prev, next) {
                let near_cjk = is_cjk(p) || is_cjk(*n);
                let pair_latin = is_latin_digit(p) && is_latin_digit(*n);
                if near_cjk && !pair_latin {
                    i += 1;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// 合并被空格拆开的单字母大写缩写：`P P T` → `PPT`、`A P I` → `API`、`U R L` → `URL`。
/// X-ASR 等逐字母输出的模型会把缩写拆成单字母（SenseVoice 原文 `PPT`、X-ASR 输出 `P P T`），
/// 展示层统一收成整词后才走大小写规范化。
fn collapse_spaced_letters(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < chars.len() {
        // 只认「独立单字母大写」：前后都不能紧邻字母/数字，避免把 MEETING ROOM 这类整词并起来
        let single = chars[i].is_ascii_uppercase()
            && (i == 0 || !chars[i - 1].is_ascii_alphanumeric())
            && (i + 1 >= chars.len() || !chars[i + 1].is_ascii_alphanumeric());
        if single {
            let mut j = i;
            let mut count = 1usize;
            while j + 2 < chars.len()
                && chars[j + 1] == ' '
                && chars[j + 2].is_ascii_uppercase()
                && (j + 3 >= chars.len() || !chars[j + 3].is_ascii_alphanumeric())
            {
                j += 2;
                count += 1;
            }
            if count >= 2 {
                let mut k = i;
                while k <= j {
                    if chars[k] != ' ' {
                        out.push(chars[k]);
                    }
                    k += 1;
                }
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// 把文本切成「拉丁词（含内部单空格多词）」与其它片段。
/// 返回 (token_lower, start_idx, end_idx)（按 char 下标）。
fn latin_tokens(chars: &[char]) -> Vec<(String, usize, usize)> {
    let mut out: Vec<(String, usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_ascii_alphabetic() {
            let start = i;
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '-') {
                j += 1;
            }
            // 尝试吞掉「单空格 + 字母词」组成多词条（meeting room）
            loop {
                if j < chars.len() && chars[j] == ' ' {
                    let mut k = j + 1;
                    let ws = k;
                    while k < chars.len() && chars[k].is_ascii_alphabetic() {
                        k += 1;
                    }
                    if k > ws {
                        let mut probe: String = chars[start..j].iter().collect();
                        probe.push(' ');
                        probe.extend(chars[ws..k].iter());
                        let low = probe.to_ascii_lowercase();
                        if CANON.iter().any(|(key, _)| *key == low) {
                            // 只在多词条命中时扩展
                            let mut end = k;
                            while end < chars.len() && chars[end].is_ascii_alphanumeric() {
                                end += 1;
                            }
                            // 返回整段（含空格），跳出
                            let text: String = chars[start..end].iter().collect();
                            out.push((text.to_ascii_lowercase(), start, end));
                            i = end;
                            break;
                        }
                    }
                }
                let text: String = chars[start..j].iter().collect();
                out.push((text.to_ascii_lowercase(), start, j));
                i = j;
                break;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn canon_token(low: &str) -> String {
    if let Some((_, v)) = CANON.iter().find(|(k, _)| *k == low) {
        return (*v).to_string();
    }
    // 未收录：很短的全大写更像缩写（保留大写），长单词按小写展示（SenseVoice 拉丁字母恒大写）
    if low.chars().count() <= 4 {
        low.to_ascii_uppercase()
    } else {
        low.to_string()
    }
}

/// 规范化英文词大小写与中英空格。
pub fn normalize_display(text: &str) -> String {
    let collapsed = collapse_spaced_letters(text);
    let chars: Vec<char> = collapsed.chars().collect();
    let toks = latin_tokens(&chars);
    let mut out = String::with_capacity(collapsed.len());
    let mut pos = 0usize;
    for (low, s, e) in toks {
        out.extend(chars[pos..s].iter());
        out.push_str(&canon_token(&low));
        pos = e;
    }
    out.extend(chars[pos..].iter());
    squeeze_cjk_latin_spaces(out.trim())
}

/// 加载用户词典（同音替换表）：`from<TAB>to`，`#` 开头为注释；按 from 长度降序。
pub fn load_lexicon(text: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let l = line.trim_end_matches(['\r', '\n']);
        if l.trim().is_empty() || l.trim_start().starts_with('#') {
            continue;
        }
        let mut it = l.splitn(2, '\t');
        let from = it.next().unwrap_or("").trim();
        let to = it.next().unwrap_or("").trim();
        if !from.is_empty() && !to.is_empty() && from != to {
            v.push((from.to_string(), to.to_string()));
        }
    }
    v.sort_by(|a, b| b.0.chars().count().cmp(&a.0.chars().count()));
    v
}

/// 读取用户词典文件（不存在返回空表）。
pub fn load_lexicon_file(path: &std::path::Path) -> Vec<(String, String)> {
    std::fs::read_to_string(path).map(|t| load_lexicon(&t)).unwrap_or_default()
}

/// 按最长匹配做一次字面替换。
pub fn apply_lexicon(text: &str, lex: &[(String, String)]) -> String {
    let mut s = text.to_string();
    for (from, to) in lex {
        if s.contains(from.as_str()) {
            s = s.replace(from.as_str(), to.as_str());
        }
    }
    s
}

/// 整句展示定稿：用户词典 → 展示规范化。
pub fn finalize_with(text: &str, lex: &[(String, String)]) -> String {
    let t = apply_lexicon(text.trim(), lex);
    normalize_display(&t)
}

/// 整句展示定稿（无用户词典）。
pub fn finalize(text: &str) -> String {
    normalize_display(text.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spcaes_between_cjk_and_latin_removed() {
        assert_eq!(normalize_display("这个 PPT 我明天上午再改一版"), "这个PPT我明天上午再改一版");
        assert_eq!(normalize_display("帮我订一个明天早上八点的 MEETING ROOM"), "帮我订一个明天早上八点的meeting room");
        assert_eq!(normalize_display("会议在 2025 年召开"), "会议在2025年召开");
    }

    #[test]
    fn casing_canonical() {
        assert_eq!(normalize_display("你把 WIFI 的密码发到我微信上吧"), "你把WiFi的密码发到我微信上吧");
        assert_eq!(normalize_display("我把文件上传到 GITHUB 上了"), "我把文件上传到GitHub上了");
        assert_eq!(normalize_display("我在 ZOOM 上开了一个视频会议"), "我在Zoom上开了一个视频会议");
        assert_eq!(normalize_display("注意这个 BUG 已经修了"), "注意这个bug已经修了");
        assert_eq!(normalize_display("他的 IPHONE 昨天摔坏了"), "他的iPhone昨天摔坏了");
    }

    #[test]
    fn lexicon_longest_first() {
        let lex = load_lexicon("# 注释\n沉静\t陈静\n沉浸\t陈静\n沉\t沉\n");
        assert_eq!(lex[0].0, "沉静");
        assert_eq!(finalize_with("沉静在浙江大学读研究生", &lex), "陈静在浙江大学读研究生");
    }

    #[test]
    fn collapse_spaced_acronyms_and_xasr_style() {
        // X-ASR 输出形态：缩写被拆成单字母、英文小写、中文与英文间有空格、逗号后带空格
        assert_eq!(normalize_display("这个 P P T 我明天上午再改一版"), "这个PPT我明天上午再改一版");
        assert_eq!(normalize_display("我们的 A P I 接口文档已经更新了"), "我们的API接口文档已经更新了");
        assert_eq!(normalize_display("这个 O K R 需要和团队再对齐一次"), "这个OKR需要和团队再对齐一次");
        assert_eq!(normalize_display("这个视频的 U R L 好像打不开了"), "这个视频的URL好像打不开了");
        assert_eq!(normalize_display("你把 wifi 的密码发到我微信上吧"), "你把WiFi的密码发到我微信上吧");
        assert_eq!(normalize_display("我把文件上传到 github 上了"), "我把文件上传到GitHub上了");
        assert_eq!(normalize_display("今天天气不错， 我们出去走走吧"), "今天天气不错，我们出去走走吧");
        // 单词不被拆散、单个大写字母不误并
        assert_eq!(normalize_display("帮我订一个明天早上八点的 meeting room"), "帮我订一个明天早上八点的meeting room");
        assert_eq!(normalize_display("A 方案更好"), "A方案更好");
    }
}
