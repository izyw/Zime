//! 用户词库的导入导出（TSV）与少量宿主辅助：安装标识读取、目录修改时间。
//!
//! 用户词的实际存储、学习计数与同步快照由自研引擎（`native.rs` → `engine-core`）负责；
//! 这里只保留宿主界面与协议（DICTEXPORT / DICTIMPORT）需要的文本格式：
//! ```text
//! # Zime 用户词库导出（pinyin.full）
//! 词	编码	次数	权重	时间
//! 你好	ni hao	24	21.7562	39
//! ```

use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// 编码（音节以空格分隔）
    pub code: String,
    pub word: String,
    pub commits: i64,
    pub dee: f64,
    pub tick: i64,
}

/// TSV 字段转义：`\t` `\n` `\r` `\\`，中文词条通常用不到，但要保证往返一致。
fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unescape_field(s: &str) -> String {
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

fn fmt_dee(d: f64) -> String {
    format!("{}", d)
}

/// 面向用户的 TSV 导出：表头注释 + 「词 编码 次数 权重 时间」五列（Tab 分隔）。
pub fn to_tsv(schema: &str, entries: &[Entry]) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Zime 用户词库导出（{}）\n", schema));
    out.push_str("# 每行：词<Tab>编码<Tab>次数<Tab>权重<Tab>时间；只保留 # 开头的注释行，可自行编辑后再导入\n");
    out.push_str("# 导入合并规则：同一词条取次数较大者，权重与时间取较大者；次数为 0 或负数表示删除\n");
    out.push_str("词\t编码\t次数\t权重\t时间\n");
    for e in entries {
        if e.commits <= 0 {
            continue;
        }
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            escape_field(&e.word),
            e.code,
            e.commits,
            fmt_dee(e.dee),
            e.tick
        ));
    }
    out
}

/// 解析导入的 TSV/文本：每行 Tab 分隔，至少「词\t编码」两列，后三列（次数/权重/时间）可选。
/// 也接受与本程序导出一致的 5 列格式；`#` 开头与空行忽略；BOM 自动去掉。
pub fn from_tsv(text: &str) -> Result<Vec<Entry>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out: Vec<Entry> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 2 {
            continue;
        }
        // 跳过表头行（第一行「词 编码 …」）
        let c0 = cols[0].trim();
        let c1 = cols[1].trim();
        if c0 == "词" && c1 == "编码" {
            continue;
        }
        let word = unescape_field(c0);
        let code = c1.trim_end();
        if word.is_empty() || code.is_empty() {
            continue;
        }
        let commits: i64 = cols
            .get(2)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let dee: f64 = cols
            .get(3)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| commits.unsigned_abs() as f64);
        let tick: i64 = cols
            .get(4)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        out.push(Entry { code: code.to_string(), word, commits, dee: dee.max(0.0), tick: tick.max(0) });
    }
    if out.is_empty() {
        return Err("没有可导入的词条（每行需要「词<Tab>编码」两列）".to_string());
    }
    Ok(out)
}

/// 读 `<user>/installation.yaml` 里的 `installation_id`（去引号）；没有返回 None。
pub fn installation_id(user: &Path) -> Option<String> {
    let s = std::fs::read_to_string(user.join("installation.yaml")).ok()?;
    for line in s.lines() {
        if let Some(v) = line.trim().strip_prefix("installation_id:") {
            let id = v.trim().trim_matches('"').trim_matches('\'').trim();
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
    }
    None
}

/// 目录（或文件）最近修改时间，Unix 秒；不存在返回 0。
pub fn mtime_secs(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        let mut best = 0u64;
        if let Ok(rd) = std::fs::read_dir(path) {
            for ent in rd.flatten() {
                if let Ok(m) = ent.metadata() {
                    if let Ok(t) = m.modified() {
                        if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                            best = best.max(d.as_secs());
                        }
                    }
                }
            }
        }
        best
    } else {
        meta.modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_roundtrip_and_header() {
        let entries = vec![
            Entry { code: "nan ren".into(), word: "男人".into(), commits: 50, dee: 50.0, tick: 39 },
            Entry { code: "ni hao".into(), word: "你好".into(), commits: 24, dee: 21.7562, tick: 39 },
            Entry { code: "huai ci".into(), word: "坏词".into(), commits: -100, dee: 13.8, tick: 39 },
        ];
        let tsv = to_tsv("pinyin.full", &entries);
        assert!(tsv.contains("词\t编码\t次数\t权重\t时间"));
        assert!(!tsv.contains("坏词"), "负次数（删除标记）不导出");
        let inc = from_tsv(&tsv).unwrap();
        assert_eq!(inc.len(), 2);
        assert_eq!(inc[0].word, "男人");
        assert_eq!(inc[1].commits, 24);
        assert!((inc[1].dee - 21.7562).abs() < 1e-6);
        // 只有两列的极简输入
        let inc2 = from_tsv("\u{feff}自定义\tzi ding yi\n").unwrap();
        assert_eq!(inc2.len(), 1);
        assert_eq!(inc2[0].commits, 1);
        assert_eq!(inc2[0].code, "zi ding yi");
        assert!(from_tsv("# 只有注释\n\n").is_err());
    }

    #[test]
    fn tsv_escape_roundtrip() {
        let entries = vec![Entry { code: "a".into(), word: "x\ty\\z".into(), commits: 2, dee: 2.0, tick: 1 }];
        let tsv = to_tsv("pinyin.full", &entries);
        assert!(tsv.contains("x\\ty\\\\z"));
        let back = from_tsv(&tsv).unwrap();
        assert_eq!(back[0].word, "x\ty\\z");
    }

    #[test]
    fn installation_id_parsing() {
        let dir = std::env::temp_dir().join(format!("zime-dict-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        assert_eq!(installation_id(&dir), None);
        std::fs::write(dir.join("installation.yaml"), "installation_id: \"abc-123\"\nsync_dir: 'D:\\\\x'\n").unwrap();
        assert_eq!(installation_id(&dir).as_deref(), Some("abc-123"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
