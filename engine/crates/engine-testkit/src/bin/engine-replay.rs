//! 对拍与回放（acceptance.md §8）。
//!
//! ```
//! engine-replay --cases docs/engine/cases \
//!               --old snapshot docs/engine/baseline/quality-v1.6.7.json \
//!               --new "engine-cli --data E:/test/engine/data" \
//!               --modes query,session --out E:/test/engine/accept-xxx \
//!               [--baseline docs/engine/baseline/quality-v1.6.7.json]
//! ```
//!
//! 退出码：0 全部通过；10 质量门槛不过；20 旧端不可用/配置恢复失败；30 新端异常/输出格式坏。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use engine_core::Workspace;
use engine_testkit::pipe::{
    pipe_name_from_env, ConfSnapshot, Pipe, StatSnapshot, HOST_FULL_SCHEMA,
};
use engine_testkit::script::run_script_dir;
use serde_json::{json, Value};

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

fn split_command(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    for ch in s.chars() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    cur.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    has = true;
                } else if ch.is_whitespace() {
                    if has || !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                        has = false;
                    }
                } else {
                    cur.push(ch);
                }
            }
        }
    }
    if quote.is_some() {
        return Err("--new 命令引号未闭合".to_string());
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

#[derive(Clone, Debug, Default)]
struct CatStat {
    n: usize,
    with_expect: usize,
    top1_hit: usize,
    top7_hit: usize,
}

impl CatStat {
    fn top1_pct(&self) -> f64 {
        if self.with_expect == 0 {
            0.0
        } else {
            100.0 * self.top1_hit as f64 / self.with_expect as f64
        }
    }
    fn top7_pct(&self) -> f64 {
        if self.with_expect == 0 {
            0.0
        } else {
            100.0 * self.top7_hit as f64 / self.with_expect as f64
        }
    }
}

fn parse_summary(v: &Value) -> Result<BTreeMap<String, CatStat>, String> {
    let mut out = BTreeMap::new();
    let Some(map) = v.as_object() else {
        return Err("summary 不是对象".to_string());
    };
    for (cat, item) in map {
        let n = item.get("n").and_then(Value::as_u64).unwrap_or(0) as usize;
        let with_expect = item
            .get("with_expect")
            .and_then(Value::as_u64)
            .unwrap_or(n as u64) as usize;
        let top1_hit = item.get("top1_hit").and_then(Value::as_u64).unwrap_or(0) as usize;
        let top7_hit = item.get("top7_hit").and_then(Value::as_u64).unwrap_or(0) as usize;
        out.insert(
            cat.clone(),
            CatStat {
                n,
                with_expect,
                top1_hit,
                top7_hit,
            },
        );
    }
    Ok(out)
}

fn total_stat(cats: &BTreeMap<String, CatStat>) -> CatStat {
    let mut t = CatStat::default();
    for s in cats.values() {
        t.n += s.n;
        t.with_expect += s.with_expect;
        t.top1_hit += s.top1_hit;
        t.top7_hit += s.top7_hit;
    }
    t
}

fn stat_json(s: &CatStat) -> Value {
    json!({
        "n": s.n,
        "with_expect": s.with_expect,
        "top1_hit": s.top1_hit,
        "top1_pct": (s.top1_pct() * 100.0).round() / 100.0,
        "top7_hit": s.top7_hit,
        "top7_pct": (s.top7_pct() * 100.0).round() / 100.0,
    })
}

#[derive(Clone, Debug)]
struct OldRec {
    #[allow(dead_code)]
    cat: String,
    page: Vec<String>,
    require: String,
    top1_hit: bool,
    top7_hit: bool,
    /// 旧端/基线该用例是否带人工期望（`expect` 非空）。
    has_expect: bool,
}

impl OldRec {
    fn require_violation(&self) -> bool {
        if self.require == "top1" {
            !self.top1_hit
        } else {
            !self.top7_hit
        }
    }
}

fn load_old_snapshot(path: &Path) -> Result<(BTreeMap<String, OldRec>, Option<BTreeMap<String, CatStat>>), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读旧快照 {} 失败：{e}", path.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
    let cases = v
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{} 缺少 cases 数组", path.display()))?;
    let mut map = BTreeMap::new();
    for c in cases {
        let Some(id) = c.get("id").and_then(Value::as_str) else {
            continue;
        };
        let page = c
            .get("page")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let top1_hit = c.get("top1_hit").and_then(Value::as_bool).unwrap_or(false);
        let top7_hit = c.get("top7_hit").and_then(Value::as_bool).unwrap_or(false);
        let cat = c.get("cat").and_then(Value::as_str).unwrap_or("").to_string();
        let require = c
            .get("require")
            .and_then(Value::as_str)
            .unwrap_or("top7")
            .to_string();
        let has_expect = c
            .get("expect")
            .and_then(Value::as_array)
            .map_or(false, |a| !a.is_empty());
        map.insert(
            id.to_string(),
            OldRec {
                cat,
                page,
                require,
                top1_hit,
                top7_hit,
                has_expect,
            },
        );
    }
    let summary = v.get("summary").map(parse_summary).transpose()?;
    Ok((map, summary))
}

fn load_baseline_summary(path: &Path) -> Result<BTreeMap<String, CatStat>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读基线 {} 失败：{e}", path.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
    if let Some(s) = v.get("summary") {
        parse_summary(s)
    } else if let Some(s) = v.get("baseline").and_then(|b| b.get("summary")) {
        parse_summary(s)
    } else {
        Err(format!("{} 缺少 summary", path.display()))
    }
}

#[derive(Clone, Debug)]
struct NewCase {
    id: String,
    cat: String,
    expect: Vec<String>,
    require: String,
    texts: Vec<String>,
    select0: Value,
    top1_hit: bool,
    top7_hit: bool,
    require_violation: bool,
}

fn parse_new_batch(path: &Path) -> Result<Vec<NewCase>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读新版对拍输出 {} 失败：{e}", path.display()))?;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(line)
            .map_err(|e| format!("新版 jsonl 第 {} 行解析失败：{e}", i + 1))?;
        let id = v
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("第 {} 行缺少 id", i + 1))?
            .to_string();
        let cat = v.get("cat").and_then(Value::as_str).unwrap_or("").to_string();
        let expect: Vec<String> = v
            .get("expect")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let require = v
            .get("require")
            .and_then(Value::as_str)
            .unwrap_or("top7")
            .to_string();
        let texts: Vec<String> = v
            .get("texts")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if texts.is_empty() && v.get("texts").is_none() {
            return Err(format!("新版输出 {} 缺少 texts", id));
        }
        // expect 项：`!词` 为负向（top1/top7 不得出现）；其余为正向（命中任一即可）。
        // 只有负向项时，“命中”定义为不踩任何禁止词（用于模糊关闭/纠错负例）。
        let negatives: Vec<&str> = expect
            .iter()
            .filter_map(|e| e.strip_prefix('!'))
            .collect();
        let positives: Vec<&str> = expect
            .iter()
            .filter(|e| !e.starts_with('!'))
            .map(|e| e.as_str())
            .collect();
        let has_expect = !expect.is_empty();
        let clean_top1 = !texts
            .first()
            .map(|t| negatives.iter().any(|n| n == t))
            .unwrap_or(false);
        let clean_top7 = !texts
            .iter()
            .take(7)
            .any(|t| negatives.iter().any(|n| n == t));
        let top1_hit = has_expect
            && clean_top1
            && (positives.is_empty()
                || texts
                    .first()
                    .map(|t| positives.iter().any(|p| p == t))
                    .unwrap_or(false));
        let top7_hit = has_expect
            && clean_top7
            && (positives.is_empty()
                || texts
                    .iter()
                    .take(7)
                    .any(|t| positives.iter().any(|p| p == t)));
        let require_violation = !expect.is_empty()
            && ((require == "top1" && !top1_hit) || (require != "top1" && !top7_hit));
        out.push(NewCase {
            id,
            cat,
            expect,
            require,
            texts,
            select0: v.get("select0").cloned().unwrap_or(Value::Null),
            top1_hit,
            top7_hit,
            require_violation,
        });
    }
    Ok(out)
}

fn write_json(path: &Path, v: &Value) -> Result<(), String> {
    let s = serde_json::to_string_pretty(v).map_err(|e| format!("序列化 JSON 失败：{e}"))?;
    fs::write(path, s).map_err(|e| format!("写 {} 失败：{e}", path.display()))
}

// ---------------------------------------------------------------------------
// --old pipe：现网 Zime 服务（旧实现）实时对拍
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct QueryCase {
    id: String,
    cat: String,
    schema: String,
    options: String,
    input: String,
    expect: Vec<String>,
    require: String,
}

fn read_query_tsv(path: &Path) -> Result<Vec<QueryCase>, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("读 {} 失败：{e}", path.display()))?;
    let mut cases = Vec::new();
    let mut header_seen = false;
    for (ln, raw) in text.lines().enumerate() {
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if !header_seen {
            header_seen = true;
            if !line.starts_with("id\tcat\tschema\toptions\tinput\texpect\trequire") {
                return Err(format!("{}:{} 首行不是 query.tsv 表头", path.display(), ln + 1));
            }
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 8 {
            return Err(format!(
                "{}:{} 需要 8 列（含末尾 note 可为空），实际 {} 列",
                path.display(),
                ln + 1,
                cols.len()
            ));
        }
        let expect = if cols[5].trim().is_empty() {
            Vec::new()
        } else {
            cols[5].split('|').map(|s| s.to_string()).collect()
        };
        let require = if cols[6].trim().is_empty() {
            "top7".to_string()
        } else {
            cols[6].trim().to_string()
        };
        cases.push(QueryCase {
            id: cols[0].to_string(),
            cat: cols[1].to_string(),
            schema: cols[2].to_string(),
            options: cols[3].to_string(),
            input: cols[4].to_string(),
            expect,
            require,
        });
    }
    Ok(cases)
}

fn host_schema_of(schema: &str) -> Option<&'static str> {
    match schema {
        "pinyin.full" => Some(HOST_FULL_SCHEMA),
        "pinyin.double.ziran" => Some("double_pinyin"),
        "pinyin.double.ms" => Some("double_pinyin_mspy"),
        "pinyin.double.xiaohe" => Some("double_pinyin_flypy"),
        _ => None,
    }
}

fn parse_option_bool(v: &str) -> Result<bool, String> {
    match v.trim() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        other => Err(format!("非法布尔值：{other}")),
    }
}

/// 新引擎 8 组模糊音 → 旧服务 `SET fuzzy` 的细项代码。
/// 旧版 Zime 宿主（≥V1.6.7）逐项支持这 8 个细项代码，直接透传；
/// 未知代码或旧档位代码（`zcs`/`nl`/`fh`/`ng`）不在此列，按跳过处理。
fn old_fuzzy_csv(spec: &str) -> Result<String, String> {
    let s = spec.trim().to_ascii_lowercase();
    if s.is_empty() || s == "none" || s == "0" {
        return Ok(String::new());
    }
    let mut out: Vec<&str> = Vec::new();
    for part in s.split(',') {
        let p = part.trim();
        let norm = match p {
            "zh-z" => "zh-z",
            "ch-c" => "ch-c",
            "sh-s" => "sh-s",
            "an-ang" => "an-ang",
            "en-eng" => "en-eng",
            "in-ing" => "in-ing",
            "n-l" => "n-l",
            "f-h" => "f-h",
            other => return Err(format!("旧端无此模糊音组：{other}")),
        };
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    Ok(out.join(","))
}

#[derive(Debug, Clone)]
struct OldPlan {
    host_schema: &'static str,
    emoji: bool,
    traditional: bool,
    fuzzy: String,
}

/// 旧服务支持的选项子集：schema / emoji / traditional / fuzzy（细项代码直接透传）。
/// 其余（now/tz/abbrev/correction/page 等）记为跳过原因，不猜旧端行为。
fn old_query_plan(c: &QueryCase) -> Result<OldPlan, String> {
    // C16 标点走引擎 `punct()`（方案标点表 + 成对补全）；现网服务无对应管道协议，不猜行为。
    if c.cat == "C16" {
        return Err("旧端无 punct() 对接".to_string());
    }
    let Some(host_schema) = host_schema_of(&c.schema) else {
        return Err(format!("未知方案 {}", c.schema));
    };
    let mut emoji = false;
    let mut traditional = false;
    let mut fuzzy = String::new();
    let spec = c.options.trim();
    if !spec.is_empty() && spec != "default" {
        for part in spec.split(';') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let Some((k, v)) = p.split_once('=') else {
                return Err(format!("选项缺少 '='：{p}"));
            };
            match k.trim() {
                "emoji" => emoji = parse_option_bool(v)?,
                "traditional" => traditional = parse_option_bool(v)?,
                "fuzzy" => fuzzy = old_fuzzy_csv(v)?,
                // 不影响候选流，旧端无对应开关时忽略
                "learn" | "show_raw" => {}
                other => return Err(format!("旧端不支持选项 {other}")),
            }
        }
    }
    Ok(OldPlan {
        host_schema,
        emoji,
        traditional,
        fuzzy,
    })
}

/// 与 `parse_new_batch` 相同的期望判定：`!词` 为负向项。
fn eval_hits(expect: &[String], texts: &[String]) -> (bool, bool) {
    let negatives: Vec<&str> = expect
        .iter()
        .filter_map(|e| e.strip_prefix('!'))
        .collect();
    let positives: Vec<&str> = expect
        .iter()
        .filter(|e| !e.starts_with('!'))
        .map(|e| e.as_str())
        .collect();
    let has_expect = !expect.is_empty();
    let clean_top1 = !texts
        .first()
        .map(|t| negatives.iter().any(|n| n == t))
        .unwrap_or(false);
    let clean_top7 = !texts
        .iter()
        .take(7)
        .any(|t| negatives.iter().any(|n| n == t));
    let top1_hit = has_expect
        && clean_top1
        && (positives.is_empty()
            || texts
                .first()
                .map(|t| positives.iter().any(|p| p == t))
                .unwrap_or(false));
    let top7_hit = has_expect
        && clean_top7
        && (positives.is_empty()
            || texts
                .iter()
                .take(7)
                .any(|t| positives.iter().any(|p| p == t)));
    (top1_hit, top7_hit)
}

struct LiveOld {
    recs: BTreeMap<String, OldRec>,
    summary: BTreeMap<String, CatStat>,
    skipped: Vec<Value>,
    server: String,
    restored: bool,
}

/// 需要快照/还原的引擎相关状态。
/// 现网 `CONF` 只给 `schema` / `emoji` / `fuzzy`；`trad` 须由 `STAT` 读取（`CONF` 无此字段）。
#[derive(Debug, Clone)]
struct RestoreState {
    schema: String,
    emoji: String,
    trad: String,
    fuzzy: String,
}

impl RestoreState {
    fn capture(conf: &ConfSnapshot, stat: &StatSnapshot) -> RestoreState {
        RestoreState {
            schema: conf.get("schema").unwrap_or(HOST_FULL_SCHEMA).to_string(),
            emoji: conf.get("emoji").unwrap_or("0").to_string(),
            trad: stat.get("trad").unwrap_or("0").to_string(),
            fuzzy: conf.get("fuzzy").unwrap_or("").to_string(),
        }
    }
}

fn write_conf_snapshot(
    out_dir: &Path,
    pipe_name: &str,
    server: &str,
    conf: &ConfSnapshot,
    stat: &StatSnapshot,
) -> Result<(), String> {
    let v = json!({
        "format": "zime-old-conf-snapshot-v1",
        "pipe": pipe_name,
        "server": server,
        "raw": conf.raw,
        "fields": conf.fields,
        "stat_raw": stat.raw,
        "stat": stat.fields,
    });
    write_json(&out_dir.join("old-conf-snapshot.json"), &v)
}

fn write_live_old(
    out_dir: &Path,
    pipe_name: &str,
    server: &str,
    conf: &ConfSnapshot,
    cases: &[QueryCase],
    recs: &BTreeMap<String, OldRec>,
    summary: &BTreeMap<String, CatStat>,
    skipped: &[Value],
    restored: bool,
    error: Option<&str>,
) -> Result<(), String> {
    let mut out_cases = Vec::new();
    for c in cases {
        let Some(r) = recs.get(&c.id) else {
            continue;
        };
        out_cases.push(json!({
            "id": c.id,
            "cat": c.cat,
            "schema": c.schema,
            "options": c.options,
            "input": c.input,
            "expect": c.expect,
            "require": c.require,
            "top1_hit": r.top1_hit,
            "top7_hit": r.top7_hit,
            "page": r.page,
        }));
    }
    let mut sum = serde_json::Map::new();
    for (cat, st) in summary {
        sum.insert(cat.clone(), stat_json(st));
    }
    let v = json!({
        "format": "zime-old-live-v1",
        "tool": format!("engine-replay {}", env!("CARGO_PKG_VERSION")),
        "old": "pipe",
        "pipe": pipe_name,
        "server": server,
        "conf_before": conf.fields,
        "restored": restored,
        "error": error,
        "summary": Value::Object(sum),
        "cases": out_cases,
        "skipped": skipped,
    });
    write_json(&out_dir.join("old-live.json"), &v)
}

/// 逐项还原被修改的方案/引擎选项，并回读 `CONF`（schema/emoji/fuzzy）与 `STAT`（trad）校验。
fn restore_old_conf(
    pipe: &mut Pipe,
    orig: &RestoreState,
    cur: &RestoreState,
) -> Result<(), String> {
    let mut errs = Vec::new();
    // 先方案、再引擎开关：宿主 SET schema 会按配置重新灌 emoji/状态，故方案必须在最前；
    // SET fuzzy 会重载引擎并按配置重灌输入状态，故 fuzzy 放在 trad 之后。
    if cur.schema != orig.schema {
        if let Err(e) = pipe.set_checked("schema", &orig.schema) {
            errs.push(e);
        }
    }
    if cur.emoji != orig.emoji {
        if let Err(e) = pipe.set_checked("emoji", &orig.emoji) {
            errs.push(e);
        }
    }
    if cur.trad != orig.trad {
        if let Err(e) = pipe.set_checked("trad", &orig.trad) {
            errs.push(e);
        }
    }
    if cur.fuzzy != orig.fuzzy {
        if let Err(e) = pipe.set_checked("fuzzy", &orig.fuzzy) {
            errs.push(e);
        }
    }
    if !errs.is_empty() {
        return Err(format!("配置还原失败：{}", errs.join("；")));
    }
    let after = pipe.conf()?;
    for (k, want) in [
        ("schema", orig.schema.as_str()),
        ("emoji", orig.emoji.as_str()),
        ("fuzzy", orig.fuzzy.as_str()),
    ] {
        let got = after.get(k).unwrap_or("");
        if got != want {
            return Err(format!("配置还原校验失败：{k} 期望 {want:?}，实际 {got:?}"));
        }
    }
    let stat = pipe.stat()?;
    let got = stat.get("trad").unwrap_or("");
    if got != orig.trad {
        return Err(format!(
            "配置还原校验失败：trad 期望 {:?}，实际 {got:?}",
            orig.trad
        ));
    }
    Ok(())
}

fn same_plan(a: &OldPlan, b: &OldPlan) -> bool {
    a.host_schema == b.host_schema
        && a.emoji == b.emoji
        && a.traditional == b.traditional
        && a.fuzzy == b.fuzzy
}

/// 连接现网旧服务，对可表达选项的 query 用例逐条取候选并评测；结束时还原配置。
/// 只发 `CONF/SET/CAND/FLIP/HIDE`，不发 `COMMIT`（不触发学习、不污染用户词库）。
fn collect_live_old(
    query_tsv: &Path,
    pipe_name: &str,
    out_dir: &Path,
) -> Result<LiveOld, String> {
    let cases = read_query_tsv(query_tsv)?;
    let (mut pipe, server) = Pipe::connect(pipe_name)?;
    let conf = pipe.conf()?;
    let stat0 = pipe.stat()?;
    write_conf_snapshot(out_dir, pipe_name, &server, &conf, &stat0)?;
    let orig = RestoreState::capture(&conf, &stat0);
    let mut cur = orig.clone();
    let mut recs: BTreeMap<String, OldRec> = BTreeMap::new();
    let mut summary: BTreeMap<String, CatStat> = BTreeMap::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut fail: Option<String> = None;

    // 按输入序判定每个用例能否在旧端精确表达（skipped 保持 query.tsv 原序），
    // 再按方案/选项分组执行：同组只切一次 schema/emoji/trad/fuzzy，避免反复重载引擎。
    let mut groups: Vec<(OldPlan, Vec<usize>)> = Vec::new();
    for (i, c) in cases.iter().enumerate() {
        let plan = match old_query_plan(c) {
            Ok(p) => p,
            Err(reason) => {
                skipped.push(json!({
                    "id": c.id,
                    "cat": c.cat,
                    "options": c.options,
                    "reason": reason,
                }));
                continue;
            }
        };
        match groups.iter_mut().find(|(p, _)| same_plan(p, &plan)) {
            Some((_, ids)) => ids.push(i),
            None => groups.push((plan, vec![i])),
        }
    }

    'groups: for (plan, ids) in &groups {
        let apply = (|| -> Result<(), String> {
            let _ = pipe.hide();
            if cur.schema != plan.host_schema {
                pipe.set_checked("schema", plan.host_schema)?;
                cur.schema = plan.host_schema.to_string();
            }
            let emoji = if plan.emoji { "1" } else { "0" };
            if cur.emoji != emoji {
                pipe.set_checked("emoji", emoji)?;
                cur.emoji = emoji.to_string();
            }
            let trad = if plan.traditional { "1" } else { "0" };
            if cur.trad != trad {
                pipe.set_checked("trad", trad)?;
                cur.trad = trad.to_string();
            }
            if cur.fuzzy != plan.fuzzy {
                pipe.set_checked("fuzzy", &plan.fuzzy)?;
                cur.fuzzy = plan.fuzzy.clone();
            }
            Ok(())
        })();
        if let Err(e) = apply {
            fail = Some(format!("{}: {e}", cases[ids[0]].id));
            break;
        }
        for &i in ids {
            let c = &cases[i];
            let res = (|| -> Result<Vec<String>, String> {
                let _ = pipe.hide();
                let mut page = pipe.cand(&c.input)?;
                // 旧服务一页可能少于 7 条：向前翻页补齐 top7 判定所需条数（最多翻 8 次，防异常服务）
                let mut flips = 0;
                while page.len() < 7 && flips < 8 {
                    flips += 1;
                    let more = pipe.flip(true)?;
                    if more.is_empty() {
                        break;
                    }
                    page.extend(more);
                }
                let _ = pipe.hide();
                Ok(page)
            })();
            match res {
                Ok(page) => {
                    let (top1_hit, top7_hit) = eval_hits(&c.expect, &page);
                    let st = summary.entry(c.cat.clone()).or_default();
                    st.n += 1;
                    if !c.expect.is_empty() {
                        st.with_expect += 1;
                        if top1_hit {
                            st.top1_hit += 1;
                        }
                        if top7_hit {
                            st.top7_hit += 1;
                        }
                    }
                    recs.insert(
                        c.id.clone(),
                        OldRec {
                            cat: c.cat.clone(),
                            page,
                            require: c.require.clone(),
                            top1_hit,
                            top7_hit,
                            has_expect: !c.expect.is_empty(),
                        },
                    );
                }
                Err(e) => {
                    fail = Some(format!("{}: {e}", c.id));
                    break 'groups;
                }
            }
        }
    }
    let _ = pipe.hide();
    let restore_res = restore_old_conf(&mut pipe, &orig, &cur);
    let restored = restore_res.is_ok();
    let error = match (fail, restore_res) {
        (Some(f), Ok(())) => Some(f),
        (None, Err(r)) => Some(r),
        (Some(f), Err(r)) => Some(format!("{f}；{r}")),
        (None, Ok(())) => None,
    };
    let _ = write_live_old(
        out_dir,
        pipe_name,
        &server,
        &conf,
        &cases,
        &recs,
        &summary,
        &skipped,
        restored,
        error.as_deref(),
    );
    if let Some(e) = error {
        return Err(e);
    }
    Ok(LiveOld {
        recs,
        summary,
        skipped,
        server,
        restored,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "engine-replay --cases <cases_dir> [--old snapshot <json> | --old pipe [--pipe-name <name>]] \
             --new \"engine-cli --data <dir>\" [--modes query,session] --out <dir> \
             [--baseline <quality-baseline.json>]\n\
             --old pipe：现网旧服务实时对拍（快照/还原配置，不发送 COMMIT；管道名默认 \\\\.\\pipe\\zime-server，可用 --pipe-name 或 ZIME_PIPE_NAME 指向隔离实例；\
             只评测旧端可精确表达选项的查询，其余记入 old-live.json.skipped）"
        );
        std::process::exit(0);
    }
    let code = run(&args);
    std::process::exit(code);
}

fn run(args: &[String]) -> i32 {
    let Some(cases_dir) = flag(args, "--cases") else {
        eprintln!("engine-replay: 缺少 --cases <dir>");
        return 30;
    };
    let cases_dir = PathBuf::from(cases_dir);
    let Some(new_cmd) = flag(args, "--new") else {
        eprintln!("engine-replay: 缺少 --new \"engine-cli --data <dir>\"");
        return 30;
    };
    let Some(out_dir) = flag(args, "--out") else {
        eprintln!("engine-replay: 缺少 --out <dir>");
        return 30;
    };
    let out_dir = PathBuf::from(out_dir);
    if let Err(e) = fs::create_dir_all(&out_dir) {
        eprintln!("engine-replay: 创建输出目录失败：{e}");
        return 30;
    }
    let modes_spec = flag(args, "--modes").unwrap_or("query,session");
    let modes: Vec<String> = modes_spec
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let do_query = modes.iter().any(|m| m == "query");
    let do_session = modes.iter().any(|m| m == "session");
    if !do_query && !do_session {
        eprintln!("engine-replay: --modes 未指定有效模式（query/session）");
        return 30;
    }

    // 旧端
    let mut old_kind = String::from("none");
    let mut old_file: Option<String> = None;
    let mut old_cases: BTreeMap<String, OldRec> = BTreeMap::new();
    let mut old_summary: Option<BTreeMap<String, CatStat>> = None;
    let mut old_pipe_info: Option<Value> = None;
    let pipe_name = flag(args, "--pipe-name")
        .map(|s| s.to_string())
        .unwrap_or_else(pipe_name_from_env);
    let old_pos = args.iter().position(|a| a == "--old");
    if let Some(pos) = old_pos {
        match args.get(pos + 1).map(|s| s.as_str()) {
            Some("snapshot") => {
                let Some(p) = args.get(pos + 2) else {
                    eprintln!("engine-replay: --old snapshot 缺少 JSON 路径");
                    return 20;
                };
                old_kind = "snapshot".to_string();
                old_file = Some(p.clone());
                match load_old_snapshot(Path::new(p)) {
                    Ok((m, s)) => {
                        old_cases = m;
                        old_summary = s;
                    }
                    Err(e) => {
                        eprintln!("engine-replay: 旧端快照不可用：{e}");
                        return 20;
                    }
                }
            }
            Some("pipe") => {
                old_kind = "pipe".to_string();
                if do_query {
                    let query_tsv = cases_dir.join("query.tsv");
                    if !query_tsv.is_file() {
                        eprintln!(
                            "engine-replay: 找不到 {}（--old pipe 需要 query.tsv）",
                            query_tsv.display()
                        );
                        return 30;
                    }
                    match collect_live_old(&query_tsv, &pipe_name, &out_dir) {
                        Ok(live) => {
                            let live_file = out_dir.join("old-live.json");
                            old_file = Some(live_file.display().to_string());
                            old_cases = live.recs;
                            old_summary = Some(live.summary);
                            let skipped = live.skipped.len();
                            old_pipe_info = Some(json!({
                                "pipe": pipe_name,
                                "server": live.server,
                                "restored": live.restored,
                                "skipped": skipped,
                                "skipped_cases": live.skipped,
                            }));
                        }
                        Err(e) => {
                            eprintln!("engine-replay: 旧端管道不可用或配置恢复失败：{e}");
                            return 20;
                        }
                    }
                } else {
                    // 仅 session 模式：旧端不参与（脚本状态机由新端执行），不连接实时服务
                    old_pipe_info = Some(json!({
                        "pipe": pipe_name,
                        "connected": false,
                        "skipped": 0,
                        "note": "session 模式旧端不参与，未连接服务",
                    }));
                }
            }
            _ => {
                eprintln!("engine-replay: --old 需要 pipe 或 snapshot <json>");
                return 20;
            }
        }
    } else if do_query {
        eprintln!("engine-replay: query 模式需要 --old snapshot <json> 或 --old pipe");
        return 20;
    }

    // 新端命令与数据目录
    let tokens = match split_command(new_cmd) {
        Ok(t) if !t.is_empty() => t,
        Ok(_) => {
            eprintln!("engine-replay: --new 为空");
            return 30;
        }
        Err(e) => {
            eprintln!("engine-replay: {e}");
            return 30;
        }
    };
    let data_dir = {
        let mut found: Option<String> = None;
        for (i, t) in tokens.iter().enumerate() {
            if t == "--data" {
                found = tokens.get(i + 1).cloned();
            } else if let Some(v) = t.strip_prefix("--data=") {
                found = Some(v.to_string());
            }
        }
        found
    };

    // 基线与门禁
    let baseline_path = flag(args, "--baseline").map(PathBuf::from);
    let mut baseline_summary: Option<BTreeMap<String, CatStat>> = None;
    let mut baseline_file = String::new();
    if let Some(bp) = &baseline_path {
        match load_baseline_summary(bp) {
            Ok(s) => {
                baseline_summary = Some(s);
                baseline_file = bp.display().to_string();
            }
            Err(e) => {
                eprintln!("engine-replay: 基线不可用：{e}");
                return 20;
            }
        }
    } else if let Some(s) = old_summary.clone() {
        baseline_summary = Some(s);
        baseline_file = old_file.clone().unwrap_or_default();
    }

    let mut gates: Vec<Value> = Vec::new();
    let mut gate_failed = false;
    let mut write_fail = false;

    // ---------------- query 模式 ----------------
    let mut new_cases: Vec<NewCase> = Vec::new();
    let mut query_summary: Option<BTreeMap<String, CatStat>> = None;
    let mut overall_stat: Option<CatStat> = None;
    let mut diff_rows: Vec<String> = Vec::new();

    if do_query {
        let query_tsv = cases_dir.join("query.tsv");
        if !query_tsv.is_file() {
            eprintln!("engine-replay: 找不到 {}", query_tsv.display());
            return 30;
        }
        let batch_out = out_dir.join("new-batch.jsonl");
        let mut cmd_tokens = tokens.clone();
        if !cmd_tokens.iter().skip(1).any(|t| t == "batch") {
            cmd_tokens.insert(1, "batch".to_string());
        }
        cmd_tokens.push("--cases".to_string());
        cmd_tokens.push(query_tsv.display().to_string());
        cmd_tokens.push("--out".to_string());
        cmd_tokens.push(batch_out.display().to_string());
        cmd_tokens.push("--max-page".to_string());
        cmd_tokens.push("8".to_string());
        let output = match Command::new(&cmd_tokens[0]).args(&cmd_tokens[1..]).output() {
            Ok(o) => o,
            Err(e) => {
                eprintln!("engine-replay: 启动新端 {} 失败：{e}", cmd_tokens[0]);
                return 30;
            }
        };
        if !output.status.success() {
            eprintln!(
                "engine-replay: 新端 batch 失败（退出码 {:?}）\nstdout: {}\nstderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return 30;
        }
        new_cases = match parse_new_batch(&batch_out) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("engine-replay: {e}");
                return 30;
            }
        };
        if new_cases.is_empty() {
            eprintln!("engine-replay: 新版对拍输出没有任何用例");
            return 30;
        }
        let mut summary: BTreeMap<String, CatStat> = BTreeMap::new();
        for c in &new_cases {
            let st = summary.entry(c.cat.clone()).or_default();
            st.n += 1;
            if !c.expect.is_empty() {
                st.with_expect += 1;
                if c.top1_hit {
                    st.top1_hit += 1;
                }
                if c.top7_hit {
                    st.top7_hit += 1;
                }
            }
            // 与旧版比较生成 diff 行
            if let Some(old) = old_cases.get(&c.id) {
                let new7: Vec<&str> = c.texts.iter().take(7).map(|s| s.as_str()).collect();
                let old7: Vec<&str> = old.page.iter().take(7).map(|s| s.as_str()).collect();
                let first_diff = (0..7)
                    .find(|&i| old7.get(i) != new7.get(i))
                    .map(|i| {
                        format!(
                            "{}\t{}\t{}",
                            i,
                            old7.get(i).copied().unwrap_or(""),
                            new7.get(i).copied().unwrap_or("")
                        )
                    })
                    .unwrap_or_else(|| "-\t-\t-".to_string());
                let hit_changed = old.top1_hit != c.top1_hit || old.top7_hit != c.top7_hit;
                let order_changed = old7 != new7;
                if hit_changed || order_changed {
                    let kind = if hit_changed {
                        "hit+order"
                    } else {
                        "order"
                    };
                    diff_rows.push(format!(
                        "{}\t{}\t{}\t{}/{}\t{}/{}\t{}",
                        c.id,
                        c.cat,
                        kind,
                        old.top1_hit,
                        c.top1_hit,
                        old.top7_hit,
                        c.top7_hit,
                        first_diff
                    ));
                }
            }
        }
        let total = total_stat(&summary);
        // 门禁：require 违规——P2 起收紧为“新版 0 条”（旧基线违规数仅作参考列出；
        // P1 的“不高于基线”口径已随 P1 验收结束废止，见 acceptance.md §3）。
        let mut new_violation_ids: Vec<&str> = new_cases
            .iter()
            .filter(|c| c.require_violation)
            .map(|c| c.id.as_str())
            .collect();
        new_violation_ids.sort_unstable();
        let mut old_violation_ids: Vec<&str> = old_cases
            .iter()
            .filter(|(_, o)| o.require_violation())
            .map(|(id, _)| id.as_str())
            .collect();
        old_violation_ids.sort_unstable();
        let require_ok = new_violation_ids.is_empty();
        gates.push(json!({
            "id": "quality.require_violation",
            "pass": require_ok,
            "detail": format!(
                "require 未满足：新版 {} 条 [{}]（门槛：0 条）；旧版基线 {} 条 [{}]（仅参考）",
                new_violation_ids.len(),
                new_violation_ids.join(","),
                old_violation_ids.len(),
                old_violation_ids.join(","),
            ),
        }));
        if !require_ok {
            gate_failed = true;
        }
        // 门禁：分类别相对基线
        if let Some(base) = &baseline_summary {
            let mut evaluated = 0usize;
            for (cat, st) in &summary {
                if st.with_expect == 0 {
                    continue;
                }
                let Some(b) = base.get(cat) else {
                    gates.push(json!({
                        "id": format!("quality.{cat}.vs_baseline"),
                        "pass": true,
                        "evaluated": false,
                        "detail": format!("基线无 {} 类别，未评估相对门槛（n={}）", cat, st.n),
                    }));
                    continue;
                };
                if b.with_expect == 0 {
                    continue;
                }
                evaluated += 1;
                let d1 = st.top1_pct() - b.top1_pct();
                let d7 = st.top7_pct() - b.top7_pct();
                let ok = d1 >= -1.0 - 1e-9 && d7 >= -0.5 - 1e-9;
                if !ok {
                    gate_failed = true;
                }
                gates.push(json!({
                    "id": format!("quality.{cat}.pp"),
                    "pass": ok,
                    "detail": format!(
                        "{cat} top1 {:.2}% vs 基线 {:.2}%（Δ{:+.2}pp，门槛 ≥ -1.0）；top7 {:.2}% vs {:.2}%（Δ{:+.2}pp，门槛 ≥ -0.5）",
                        st.top1_pct(), b.top1_pct(), d1, st.top7_pct(), b.top7_pct(), d7
                    ),
                }));
            }
            if evaluated == 0 {
                gates.push(json!({
                    "id": "quality.vs_baseline",
                    "pass": true,
                    "evaluated": false,
                    "detail": "基线 summary 与本次类别无交集，未评估相对门槛",
                }));
            }
            // 整体相对门禁只在“基线覆盖的同一批用例”上比较（同语料口径）：
            // 新类别与语料扩充用例在旧基线里没有结果，逐类已按 evaluated=false 处理，
            // 不能把新用例的分子分母混进整体后与旧基线百分比直接相减。
            // 全量整体 top1 仍输出到 `overall` 字段/报告作为诊断指标。
            let mut matched_new = CatStat::default();
            let mut matched_old = CatStat::default();
            for c in &new_cases {
                if c.expect.is_empty() {
                    continue;
                }
                let Some(o) = old_cases.get(&c.id) else {
                    continue;
                };
                if !o.has_expect {
                    continue;
                }
                matched_new.n += 1;
                matched_new.with_expect += 1;
                if c.top1_hit {
                    matched_new.top1_hit += 1;
                }
                if c.top7_hit {
                    matched_new.top7_hit += 1;
                }
                matched_old.n += 1;
                matched_old.with_expect += 1;
                if o.top1_hit {
                    matched_old.top1_hit += 1;
                }
                if o.top7_hit {
                    matched_old.top7_hit += 1;
                }
            }
            let base_total = total_stat(base);
            let (base_txt, gate_old) = if matched_new.with_expect > 0 {
                (
                    format!(
                        "基线覆盖 {} 例：{}（{}/{}）",
                        matched_new.with_expect,
                        matched_old.with_expect,
                        matched_old.top1_hit,
                        matched_old.with_expect
                    ),
                    matched_old,
                )
            } else {
                (
                    format!("基线 {} 例", base_total.with_expect),
                    base_total,
                )
            };
            let _ = base_txt;
            if gate_old.with_expect > 0 && total.with_expect > 0 {
                let cmp_new = if matched_new.with_expect > 0 {
                    &matched_new
                } else {
                    &total
                };
                let d1 = cmp_new.top1_pct() - gate_old.top1_pct();
                let ok = d1 >= -1e-9;
                if !ok {
                    gate_failed = true;
                }
                gates.push(json!({
                    "id": "quality.overall.top1",
                    "pass": ok,
                    "detail": format!(
                        "整体 top1（基线覆盖同批 {} 例）{:.2}%（{}/{}）vs 基线 {:.2}%（{}/{}），Δ{:+.2}pp（门槛 ≥ 0）；全量整体 {:.2}%（{}/{}，含基线未覆盖的新类别/扩充用例，仅诊断）",
                        cmp_new.with_expect,
                        cmp_new.top1_pct(), cmp_new.top1_hit, cmp_new.with_expect,
                        gate_old.top1_pct(), gate_old.top1_hit, gate_old.with_expect,
                        d1,
                        total.top1_pct(), total.top1_hit, total.with_expect,
                    ),
                }));
            }
        } else {
            gates.push(json!({
                "id": "quality.vs_baseline",
                "pass": true,
                "evaluated": false,
                "detail": "未提供 --baseline 且旧快照无 summary，仅检查 require 与脚本断言",
            }));
        }
        query_summary = Some(summary);
        overall_stat = Some(total);
    }

    // ---------------- session 模式 ----------------
    let mut session_json: Option<Value> = None;
    let mut session_failed = false;
    if do_session {
        let sess_dir = cases_dir.join("session");
        if !sess_dir.is_dir() {
            eprintln!("engine-replay: 找不到会话脚本目录 {}", sess_dir.display());
            return 30;
        }
        let Some(data) = &data_dir else {
            eprintln!("engine-replay: session 模式需要 --new 中带 --data <dir>");
            return 30;
        };
        let ws = match Workspace::open(Path::new(data)) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("engine-replay: 打开数据失败：{e}");
                return 30;
            }
        };
        let reports = match run_script_dir(&ws, &sess_dir) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("engine-replay: 执行脚本失败：{e}");
                return 30;
            }
        };
        let total = reports.len();
        let passed = reports.iter().filter(|r| r.passed).count();
        let commit_total: usize = reports.iter().map(|r| r.commit_total).sum();
        let commit_ok: usize = reports.iter().map(|r| r.commit_ok).sum();
        let scripts: Vec<Value> = reports
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "file": r.file,
                    "passed": r.passed,
                    "steps": r.steps,
                    "commit_total": r.commit_total,
                    "commit_ok": r.commit_ok,
                    "error": r.error,
                })
            })
            .collect();
        let ok = passed == total && commit_ok == commit_total;
        if !ok {
            session_failed = true;
        }
        gates.push(json!({
            "id": "session.scripts",
            "pass": ok,
            "detail": format!(
                "会话脚本 {}/{} 通过；EXPECT_COMMIT {}/{} 匹配",
                passed, total, commit_ok, commit_total
            ),
        }));
        session_json = Some(json!({
            "dir": sess_dir.display().to_string(),
            "total": total,
            "passed": passed,
            "commit_total": commit_total,
            "commit_ok": commit_ok,
            "scripts": scripts,
        }));
    }

    let passed = !gate_failed && !session_failed;
    let exit_code = if passed { 0 } else { 10 };
    for g in &gates {
        if g.get("pass").and_then(Value::as_bool) == Some(false) {
            gate_failed = true;
        }
    }
    let _ = gate_failed;

    // 写 diff-cases.tsv
    let diff_path = out_dir.join("diff-cases.tsv");
    let mut diff_text = String::from(
        "id\tcat\tkind\told_top1/new_top1\told_top7/new_top7\tfirst_diff_idx\told_text\tnew_text\n",
    );
    for row in &diff_rows {
        diff_text.push_str(row);
        diff_text.push('\n');
    }
    if let Err(e) = fs::write(&diff_path, diff_text) {
        eprintln!("engine-replay: 写 diff-cases.tsv 失败：{e}");
        write_fail = true;
    }
    let _ = write_fail;

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cases_json: Vec<Value> = new_cases
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "cat": c.cat,
                "expect": c.expect,
                "require": c.require,
                "texts": c.texts.iter().take(7).collect::<Vec<_>>(),
                "top1_hit": c.top1_hit,
                "top7_hit": c.top7_hit,
                "require_violation": c.require_violation,
                "select0": c.select0,
            })
        })
        .collect();
    let summary_json: Value = query_summary
        .as_ref()
        .map(|s| {
            let mut m = serde_json::Map::new();
            for (k, v) in s {
                m.insert(k.clone(), stat_json(v));
            }
            Value::Object(m)
        })
        .unwrap_or(Value::Null);
    let overall_json = overall_stat.as_ref().map(stat_json).unwrap_or(Value::Null);
    let baseline_json = baseline_summary
        .as_ref()
        .map(|b| {
            let mut m = serde_json::Map::new();
            for (k, v) in b {
                m.insert(k.clone(), stat_json(v));
            }
            json!({
                "file": baseline_file,
                "summary": Value::Object(m),
                "overall": stat_json(&total_stat(b)),
            })
        })
        .unwrap_or(json!({"file": baseline_file, "summary": Value::Null}));

    let report = json!({
        "schema": "zime-engine-replay-v1",
        "tool": format!("engine-replay {}", env!("CARGO_PKG_VERSION")),
        "stamp_unix": stamp,
        "cases_dir": cases_dir.display().to_string(),
        "modes": modes,
        "old": {
            "kind": old_kind,
            "file": old_file,
            "cases": old_cases.len(),
            "pipe": old_pipe_info,
        },
        "new": {"cmd": new_cmd, "cases": new_cases.len()},
        "summary": summary_json,
        "overall": overall_json,
        "baseline": baseline_json,
        "gates": gates,
        "cases": cases_json,
        "session": session_json.clone().unwrap_or(Value::Null),
        "passed": passed,
        "exit_code": exit_code,
    });
    if let Err(e) = write_json(&out_dir.join("quality.json"), &report) {
        eprintln!("engine-replay: {e}");
        return 30;
    }

    // quality.md
    let mut md = String::new();
    md.push_str("# engine-replay 对拍报告\n\n");
    md.push_str(&format!("- 工具：engine-replay {}\n", env!("CARGO_PKG_VERSION")));
    md.push_str(&format!("- 用例目录：`{}`\n", cases_dir.display()));
    md.push_str(&format!("- 模式：{}\n", modes.join(",")));
    md.push_str(&format!("- 旧端：{}（{} 条）\n", old_kind, old_cases.len()));
    if let Some(info) = &old_pipe_info {
        if let Some(server) = info.get("server").and_then(Value::as_str) {
            md.push_str(&format!(
                "- 旧服务：`{}`（{}；配置已还原：{}）\n",
                server,
                info.get("pipe").and_then(Value::as_str).unwrap_or(""),
                if info.get("restored").and_then(Value::as_bool) == Some(true) {
                    "是"
                } else {
                    "否"
                }
            ));
        }
        if info.get("skipped").and_then(Value::as_u64).unwrap_or(0) > 0 {
            md.push_str(&format!(
                "- 旧端跳过：{} 条（选项无法在旧服务精确表达，详见 `old-live.json` 的 `skipped`）\n",
                info["skipped"]
            ));
        }
    }
    md.push_str(&format!("- 新端：`{new_cmd}`（{} 条）\n", new_cases.len()));
    if let Some(s) = &session_json {
        md.push_str(&format!(
            "- 会话脚本：{}/{} 通过，EXPECT_COMMIT {}/{} 匹配\n",
            s["passed"], s["total"], s["commit_ok"], s["commit_total"]
        ));
    }
    md.push_str("\n## 查询质量（分类别）\n\n");
    if let Some(s) = &query_summary {
        md.push_str("| 类别 | n | 带期望 | top1 新 | top1 基线 | Δtop1 | top7 新 | top7 基线 | Δtop7 |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for (cat, st) in s {
            let (b1, b7) = baseline_summary
                .as_ref()
                .and_then(|b| b.get(cat))
                .map(|b| (format!("{:.2}%", b.top1_pct()), format!("{:.2}%", b.top7_pct())))
                .unwrap_or_else(|| ("-".to_string(), "-".to_string()));
            let (d1, d7) = baseline_summary
                .as_ref()
                .and_then(|b| b.get(cat))
                .map(|b| {
                    (
                        format!("{:+.2}pp", st.top1_pct() - b.top1_pct()),
                        format!("{:+.2}pp", st.top7_pct() - b.top7_pct()),
                    )
                })
                .unwrap_or_else(|| ("-".to_string(), "-".to_string()));
            md.push_str(&format!(
                "| {} | {} | {} | {:.2}%（{}/{}） | {} | {} | {:.2}%（{}/{}） | {} | {} |\n",
                cat,
                st.n,
                st.with_expect,
                st.top1_pct(),
                st.top1_hit,
                st.with_expect,
                b1,
                d1,
                st.top7_pct(),
                st.top7_hit,
                st.with_expect,
                b7,
                d7
            ));
        }
        let t = overall_stat.as_ref().unwrap();
        md.push_str(&format!(
            "\n整体：top1 {:.2}%（{}/{}），top7 {:.2}%（{}/{}）。\n",
            t.top1_pct(),
            t.top1_hit,
            t.with_expect,
            t.top7_pct(),
            t.top7_hit,
            t.with_expect
        ));
    } else {
        md.push_str("（未运行 query 模式）\n");
    }
    md.push_str("\n## 门禁判定\n\n| 检查项 | 结果 | 说明 |\n|---|---|---|\n");
    for g in &gates {
        let pass = g.get("pass").and_then(Value::as_bool).unwrap_or(false);
        let evaluated = g.get("evaluated").and_then(Value::as_bool).unwrap_or(true);
        let res = if !evaluated {
            "未评估"
        } else if pass {
            "通过"
        } else {
            "不通过"
        };
        md.push_str(&format!(
            "| {} | {} | {} |\n",
            g.get("id").and_then(Value::as_str).unwrap_or(""),
            res,
            g.get("detail").and_then(Value::as_str).unwrap_or("").replace('|', "\\|")
        ));
    }
    if let Some(sess) = &session_json {
        md.push_str("\n## 会话脚本\n\n");
        if let Some(arr) = sess["scripts"].as_array() {
            let mut failed = 0;
            for r in arr {
                if r["passed"].as_bool() == Some(false) {
                    failed += 1;
                    md.push_str(&format!(
                        "- 失败 `{}`（{}）：\n```\n{}\n```\n",
                        r["id"].as_str().unwrap_or(""),
                        r["file"].as_str().unwrap_or(""),
                        r["error"].as_str().unwrap_or("")
                    ));
                }
            }
            if failed == 0 {
                md.push_str(&format!("全部 {} 条脚本通过。\n", arr.len()));
            }
        }
    }
    md.push_str(&format!(
        "\n差异用例（与旧版首页/命中差异）：{} 条，详见 `diff-cases.tsv`。\n",
        diff_rows.len()
    ));
    md.push_str(&format!(
        "\n**结论：{}（退出码 {}）。**\n",
        if passed { "通过" } else { "不通过" },
        exit_code
    ));
    if let Err(e) = fs::write(out_dir.join("quality.md"), md) {
        eprintln!("engine-replay: 写 quality.md 失败：{e}");
        return 30;
    }
    println!(
        "engine-replay 完成：{}（退出码 {}），输出 {}/quality.json、quality.md、diff-cases.tsv",
        if passed { "通过" } else { "不通过" },
        exit_code,
        out_dir.display()
    );
    exit_code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(schema: &str, options: &str) -> QueryCase {
        QueryCase {
            id: "q-test".to_string(),
            cat: "C1".to_string(),
            schema: schema.to_string(),
            options: options.to_string(),
            input: "nihao".to_string(),
            expect: vec!["你好".to_string()],
            require: "top1".to_string(),
        }
    }

    #[test]
    fn old_fuzzy_passes_through_fine_groups() {
        assert_eq!(old_fuzzy_csv("").unwrap(), "");
        assert_eq!(old_fuzzy_csv("none").unwrap(), "");
        assert_eq!(old_fuzzy_csv("0").unwrap(), "");
        assert_eq!(old_fuzzy_csv("n-l").unwrap(), "n-l");
        assert_eq!(old_fuzzy_csv("f-h,n-l").unwrap(), "f-h,n-l");
        assert_eq!(old_fuzzy_csv("zh-z,ch-c,sh-s").unwrap(), "zh-z,ch-c,sh-s");
        assert_eq!(
            old_fuzzy_csv("zh-z,ch-c,sh-s,an-ang,en-eng,in-ing,n-l,f-h").unwrap(),
            "zh-z,ch-c,sh-s,an-ang,en-eng,in-ing,n-l,f-h"
        );
        // 去重并保留首次出现顺序
        assert_eq!(old_fuzzy_csv("n-l,f-h,n-l").unwrap(), "n-l,f-h");
        // 旧档位代码与未知组不在新引擎选项规格内，按不支持跳过
        assert!(old_fuzzy_csv("zcs").is_err());
        assert!(old_fuzzy_csv("zh=z").is_err());
        assert!(old_fuzzy_csv("x-y").is_err());
    }

    #[test]
    fn old_query_plan_supports_subset_and_skips_rest() {
        let p = old_query_plan(&q("pinyin.full", "default")).unwrap();
        assert_eq!(p.host_schema, HOST_FULL_SCHEMA);
        assert!(!p.emoji && !p.traditional && p.fuzzy.is_empty());

        let p = old_query_plan(&q(
            "pinyin.double.xiaohe",
            "emoji=1;traditional=1;learn=0;show_raw=1",
        ))
        .unwrap();
        assert_eq!(p.host_schema, "double_pinyin_flypy");
        assert!(p.emoji && p.traditional);

        let p = old_query_plan(&q("pinyin.full", "fuzzy=zh-z")).unwrap();
        assert_eq!(p.fuzzy, "zh-z");
        let p = old_query_plan(&q("pinyin.full", "fuzzy=zh-z,ch-c,sh-s")).unwrap();
        assert_eq!(p.fuzzy, "zh-z,ch-c,sh-s");

        for opt in [
            "now=2026-12-28T13:45",
            "tz=Z",
            "abbrev=0",
            "correction=0",
            "correction=1",
            "page=5",
            "fuzzy=zcs",
        ] {
            assert!(old_query_plan(&q("pinyin.full", opt)).is_err(), "{opt}");
        }
        assert!(old_query_plan(&q("unknown.schema", "default")).is_err());
    }

    #[test]
    fn eval_hits_matches_new_semantics() {
        let texts: Vec<String> = ["你好", "拟好", "你", "尼", "泥", "逆", "拟"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            eval_hits(&["你好".to_string()], &texts),
            (true, true)
        );
        assert_eq!(eval_hits(&["你".to_string()], &texts), (false, true));
        // 负向项：不得出现在范围内；只有负向项时“命中”= 不踩禁止词
        assert_eq!(eval_hits(&["!拟好".to_string()], &texts), (true, false));
        assert_eq!(eval_hits(&["!苹果".to_string()], &texts), (true, true));
        assert_eq!(
            eval_hits(&["你好".to_string(), "!拟好".to_string()], &texts),
            (true, false)
        );
        assert_eq!(eval_hits(&[], &texts), (false, false));
    }
}
