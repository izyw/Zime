//! 用户词库（词库二期）：librime 纯文本用户词典快照（`<sync>/<user_id>/<词典>.userdb.txt`）的
//! 解析、生成、合并，面向用户的 TSV 导入导出，以及主词库规模统计。
//!
//! 快照是 librime 自己维护的格式（TextDb）：
//! ```text
//! # Rime user dictionary
//! #@/db_name	rime_ice
//! #@/db_type	userdb
//! #@/rime_version	1.18.0
//! #@/tick	39
//! #@/user_id	<uid>
//! ni hao 	你好	c=24 d=21.7562 t=39
//! ```
//! 第一列是编码（音节以空格分隔、末尾带一个空格），第二列是词，第三列是 `c=次数 d=权重 t=逻辑时钟`。
//! `c<0` 表示该词被删除（UserDbMerger 合并时按 `|c|` 取较大者，所以删除要把负数写得比本地次数更大）。
//!
//! 合并规则与 librime `UserDbMerger` 一致：同一 (编码, 词) 键，`|commits|` 大者胜；
//! `dee`（权重）取两者较大；`tick` 取两者较大。

use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// 编码（不带尾部空格）
    pub code: String,
    pub word: String,
    pub commits: i64,
    pub dee: f64,
    pub tick: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// `#` 开头的头行（`#@/...` 元信息），原样保留
    pub head: Vec<String>,
    pub entries: Vec<Entry>,
}

const DEFAULT_HEAD: [&str; 6] = [
    "# Rime user dictionary",
    "#@/db_name\trime_ice",
    "#@/db_type\tuserdb",
    "#@/rime_version\t1.18.0",
    "#@/tick\t0",
    "#@/user_id\tunknown",
];

/// TextDb 的 TSV 字段转义（librime 用 `\t` `\n` `\r` `\\` 转义；中文词条通常用不到，但要保证往返一致）。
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

/// 解析 `c=.. d=.. t=..`。
fn parse_value(v: &str) -> (i64, f64, i64) {
    let (mut c, mut d, mut t) = (0i64, 0f64, 0i64);
    for part in v.split_whitespace() {
        let Some((k, val)) = part.split_once('=') else { continue };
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

fn fmt_dee(d: f64) -> String {
    // 与 librime 的 ostringstream 输出一致：50 -> "50"，13.8 -> "13.8"
    format!("{}", d)
}

/// 解析 librime 纯文本用户词典快照。无效行忽略；不是快照时返回空内容。
pub fn parse_snapshot(text: &str) -> Snapshot {
    let mut head: Vec<String> = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            if entries.is_empty() {
                head.push(line.to_string());
            }
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 3 {
            continue;
        }
        let code = cols[0].trim_end();
        let word = unescape_field(cols[1].trim_end());
        if code.is_empty() || word.is_empty() {
            continue;
        }
        let (commits, dee, tick) = parse_value(cols[2]);
        if commits == 0 && dee == 0.0 {
            continue;
        }
        entries.push(Entry {
            code: code.to_string(),
            word,
            commits,
            dee,
            tick,
        });
    }
    if head.is_empty() {
        head = DEFAULT_HEAD.iter().map(|s| s.to_string()).collect();
    }
    Snapshot { head, entries }
}

/// 生成 lxml 快照文本（头行 + 按原顺序排的数据行），并把 `#@/tick` 对齐到最大 tick。
pub fn render_snapshot(snap: &Snapshot) -> String {
    let max_tick = snap
        .entries
        .iter()
        .map(|e| e.tick)
        .chain(head_tick(&snap.head))
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    let mut tick_written = false;
    for h in &snap.head {
        if let Some(rest) = h.strip_prefix("#@/tick") {
            if rest.starts_with('\t') {
                out.push_str(&format!("#@/tick\t{}", max_tick));
                tick_written = true;
            } else {
                out.push_str(h);
            }
        } else {
            out.push_str(h);
        }
        out.push('\n');
    }
    if !tick_written {
        out.push_str(&format!("#@/tick\t{}\n", max_tick));
    }
    for e in &snap.entries {
        out.push_str(&format!(
            "{} \t{}\tc={} d={} t={}\n",
            e.code,
            escape_field(&e.word),
            e.commits,
            fmt_dee(e.dee),
            e.tick
        ));
    }
    out
}

fn head_tick(head: &[String]) -> Option<i64> {
    for h in head {
        if let Some(rest) = h.strip_prefix("#@/tick\t") {
            if let Ok(n) = rest.trim().parse::<i64>() {
                return Some(n);
            }
        }
    }
    None
}

/// 有效（未被删除）的词条：commits > 0。
pub fn active_entries(snap: &Snapshot) -> Vec<Entry> {
    let mut v: Vec<Entry> = snap.entries.iter().filter(|e| e.commits > 0).cloned().collect();
    // 最近使用优先；同一 tick 按次数降序
    v.sort_by(|a, b| b.tick.cmp(&a.tick).then(b.commits.cmp(&a.commits)).then(a.code.cmp(&b.code)));
    v
}

/// 把 `incoming` 合并进 `local`（规则同 UserDbMerger）。返回 (新增条数, 变更条数)。
pub fn merge(local: &mut Snapshot, incoming: &[Entry]) -> (usize, usize) {
    let mut added = 0usize;
    let mut updated = 0usize;
    for inc in incoming {
        if inc.code.is_empty() || inc.word.is_empty() {
            continue;
        }
        match local
            .entries
            .iter_mut()
            .find(|e| e.code == inc.code && e.word == inc.word)
        {
            Some(loc) => {
                let mut changed = false;
                // 双方的删除标记（负频）也要按绝对值比较，避免导入把已删除的词复活
                if inc.commits.abs() > loc.commits.abs() {
                    loc.commits = inc.commits;
                    changed = true;
                }
                if inc.dee > loc.dee {
                    loc.dee = inc.dee;
                    changed = true;
                }
                if inc.tick > loc.tick {
                    loc.tick = inc.tick;
                    changed = true;
                }
                if changed {
                    updated += 1;
                }
            }
            None => {
                // 新词：负频没有意义，忽略
                if inc.commits > 0 {
                    local.entries.push(inc.clone());
                    added += 1;
                }
            }
        }
    }
    (added, updated)
}

/// 标记删除一条：写一个比本地 `|commits|` 更大的负数，合并后该词在 userdb 里按删除处理。
pub fn mark_deleted(snap: &mut Snapshot, word: &str, code: &str) -> bool {
    if let Some(e) = snap.entries.iter_mut().find(|e| e.word == word && e.code == code) {
        if e.commits > 0 {
            e.commits = -(e.commits.abs() + 1).max(1);
        }
        return true;
    }
    false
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

/// 从 `<schema>.dict.yaml` 的 `import_tables` 统计主词库条目数（词表在 `...` 行之后，一行一条）。
pub fn main_dict_count(shared: &Path, schema: &str) -> u64 {
    let main = shared.join(format!("{}.dict.yaml", schema));
    let Ok(src) = std::fs::read_to_string(&main) else {
        return 0;
    };
    let mut tables: Vec<String> = Vec::new();
    let mut in_imports = false;
    for line in src.lines() {
        let t = line.trim_end();
        let tt = t.trim_start();
        if tt.starts_with("import_tables:") {
            in_imports = true;
            continue;
        }
        if in_imports {
            if let Some(item) = tt.strip_prefix("- ") {
                let name = item
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'');
                if !name.is_empty() {
                    tables.push(name.to_string());
                }
            } else if !tt.is_empty() && !tt.starts_with('#') {
                in_imports = false;
            }
        }
    }
    let mut total = count_dict_lines(&main);
    for name in tables {
        let p = shared.join(format!("{}.dict.yaml", name));
        let p = if p.is_file() { p } else { shared.join(format!("{}.yaml", name)) };
        total += count_dict_lines(&p);
    }
    total
}

fn count_dict_lines(path: &Path) -> u64 {
    let Ok(src) = std::fs::read_to_string(path) else {
        return 0;
    };
    let mut body = false;
    let mut n = 0u64;
    for line in src.lines() {
        let t = line.trim();
        if !body {
            if t == "..." {
                body = true;
            }
            continue;
        }
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        n += 1;
    }
    n
}

/// 从 `<schema>.schema.yaml` 的 `translator:` 段读 `dictionary:` 名（即用户词典库名，通常 rime_ice）。
pub fn translator_dict_name(shared: &Path, schema: &str) -> String {
    let p = shared.join(format!("{}.schema.yaml", schema));
    let Ok(src) = std::fs::read_to_string(&p) else {
        return "rime_ice".to_string();
    };
    let mut in_tr = false;
    for raw in src.lines() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = line.len() - t.len();
        if indent == 0 {
            in_tr = t.starts_with("translator:");
            continue;
        }
        if in_tr {
            if let Some(rest) = t.strip_prefix("dictionary:") {
                let v = rest.split('#').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'');
                if !v.is_empty() {
                    return v.to_string();
                }
            }
        }
    }
    "rime_ice".to_string()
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

/// 快照文件路径：`<sync_dir>/<user_id>/<dict>.userdb.txt`。
pub fn snapshot_path(sync_dir: &Path, user_id: &str, dict: &str) -> std::path::PathBuf {
    sync_dir.join(user_id).join(format!("{}.userdb.txt", dict))
}

pub fn read_snapshot(path: &Path) -> Option<Snapshot> {
    let s = std::fs::read_to_string(path).ok()?;
    Some(parse_snapshot(&s))
}

pub fn write_snapshot(path: &Path, snap: &Snapshot) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    std::fs::write(path, render_snapshot(snap)).map_err(|e| format!("写快照失败: {}", e))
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

/// 取用户词典条数（从快照读，只计有效词条）。快照不存在返回 0。
pub fn user_entry_count(path: &Path) -> usize {
    read_snapshot(path).map(|s| active_entries(&s).len()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Rime user dictionary\n#@/db_name\trime_ice\n#@/db_type\tuserdb\n#@/rime_version\t1.18.0\n#@/tick\t39\n#@/user_id\tuid-1\nnan ren \t男人\tc=50 d=50 t=39\nni hao \t你好\tc=24 d=21.7562 t=39\nni hao \t拟好\tc=15 d=13.8345 t=38\nni hao \t坏词\tc=-100 d=13.8 t=39\n";

    #[test]
    fn snapshot_roundtrip() {
        let s = parse_snapshot(SAMPLE);
        assert_eq!(s.entries.len(), 4);
        assert_eq!(s.entries[1].code, "ni hao");
        assert_eq!(s.entries[1].word, "你好");
        assert_eq!(s.entries[1].commits, 24);
        assert!((s.entries[1].dee - 21.7562).abs() < 1e-6);
        let txt = render_snapshot(&s);
        let s2 = parse_snapshot(&txt);
        assert_eq!(s2.entries, s.entries);
        assert_eq!(active_entries(&s).len(), 3);
        // 头行 tick 对齐到最大 tick
        assert!(txt.contains("#@/tick\t39"));
        // 删除标记（负频）也被保留
        assert!(s.entries.iter().any(|e| e.commits == -100));
    }

    #[test]
    fn snapshot_escape() {
        let mut s = Snapshot::default();
        s.entries.push(Entry { code: "a".into(), word: "x\ty".into(), commits: 2, dee: 2.0, tick: 1 });
        let txt = render_snapshot(&s);
        assert!(txt.contains("x\\ty"));
        let back = parse_snapshot(&txt);
        assert_eq!(back.entries[0].word, "x\ty");
    }

    #[test]
    fn merge_rules() {
        let mut local = parse_snapshot(SAMPLE);
        let inc = from_tsv("词\t编码\t次数\t权重\t时间\n你好\tni hao\t30\t30\t40\n新词\txin ci\t5\t5\t41\n男人\tnan ren\t10\t99\t1\n").unwrap();
        assert_eq!(inc.len(), 3);
        let (added, updated) = merge(&mut local, &inc);
        assert_eq!((added, updated), (1, 2));
        let e = |w: &str| local.entries.iter().find(|e| e.word == w).unwrap().clone();
        assert_eq!(e("你好").commits, 30);
        assert!((e("你好").dee - 30.0).abs() < 1e-9);
        assert_eq!(e("你好").tick, 40);
        // 次数较小的不动，但权重取大
        assert_eq!(e("男人").commits, 50);
        assert!((e("男人").dee - 99.0).abs() < 1e-9);
        // 已删除（负数绝对值 100）的词，导入正频 5 不会复活
        assert_eq!(e("坏词").commits, -100);
    }

    #[test]
    fn mark_deleted_makes_bigger_negative() {
        let mut local = parse_snapshot(SAMPLE);
        assert!(mark_deleted(&mut local, "你好", "ni hao"));
        assert_eq!(local.entries.iter().find(|e| e.word == "你好").unwrap().commits, -25);
        assert!(!mark_deleted(&mut local, "没有词", "mei you"));
    }

    #[test]
    fn tsv_roundtrip_and_header() {
        let s = parse_snapshot(SAMPLE);
        let act = active_entries(&s);
        let tsv = to_tsv("rime_ice", &act);
        assert!(tsv.contains("词\t编码\t次数\t权重\t时间"));
        let inc = from_tsv(&tsv).unwrap();
        assert_eq!(inc.len(), 3);
        assert_eq!(inc[0].word, "男人");
        // 只有两列的极简输入
        let inc2 = from_tsv("\u{feff}自定义\tzi ding yi\n").unwrap();
        assert_eq!(inc2.len(), 1);
        assert_eq!(inc2[0].commits, 1);
        assert_eq!(inc2[0].code, "zi ding yi");
        assert!(from_tsv("# 只有注释\n\n").is_err());
    }

    #[test]
    fn translator_name_parsing() {
        let dir = std::env::temp_dir().join(format!("zime-dict-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(
            dir.join("demo.schema.yaml"),
            "schema:\n  schema_id: demo\n\nspeller:\n  algebra:\n    - x\n\ntranslator:\n  dictionary: \"rime_ice\"   # 挂载\n  enable_user_dict: true\n\nmelt_eng:\n  dictionary: melt_eng\n",
        )
        .unwrap();
        assert_eq!(translator_dict_name(&dir, "demo"), "rime_ice");
        assert_eq!(translator_dict_name(&dir, "missing"), "rime_ice");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dict_count_skips_header_and_comments() {
        let dir = std::env::temp_dir().join(format!("zime-dict-count-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(
            dir.join("demo.dict.yaml"),
            "---\nname: demo\nimport_tables:\n  - sub/a   # 注释\n...\n# 注释\n词条一\tci tiao yi\t5\n词条二\tci tiao er\t3\n",
        )
        .unwrap();
        std::fs::write(dir.join("sub.a.yaml"), "").ok();
        let _ = std::fs::create_dir_all(dir.join("sub"));
        std::fs::write(dir.join("sub").join("a.yaml"), "---\nname: a\n...\n甲\tjia\t1\n乙\tyi\t1\n丙\tbing\t1\n").unwrap();
        assert_eq!(main_dict_count(&dir, "demo"), 5);
        assert_eq!(main_dict_count(&dir, "nope"), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
