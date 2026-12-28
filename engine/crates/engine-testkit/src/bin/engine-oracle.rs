//! engine-oracle（P0 基线工具）：把 docs/engine/cases/query.tsv 的查询逐条发给现网
//! Zime 宿主服务（旧版实现），收集候选首页并写 JSON 基线（docs/engine/baseline/）。
//!
//! 只依赖标准库；管道协议与 `zime-bench` 相同（HELLO 5 / SET schema / CAND / HIDE）。
//! 会临时把服务方案切到用例方案，结束时还原对原方案快照。学习类/会话脚本不在此工具范围。
//!
//! 用法：engine-oracle --cases <query.tsv> --out <quality.json> [--stamp <文本>] [--max-top <n>]

use std::collections::BTreeMap;
use std::path::PathBuf;

use engine_testkit::pipe::{pipe_name_from_env, Pipe, HOST_FULL_SCHEMA};

fn host_schema(schema: &str) -> Option<&'static str> {
    match schema {
        "pinyin.full" => Some(HOST_FULL_SCHEMA),
        "pinyin.double.ziran" => Some("double_pinyin"),
        "pinyin.double.ms" => Some("double_pinyin_mspy"),
        "pinyin.double.xiaohe" => Some("double_pinyin_flypy"),
        _ => None,
    }
}

struct Case {
    id: String,
    cat: String,
    schema: String,
    options: String,
    input: String,
    expect: Vec<String>,
    require: String,
}

struct Rec {
    case: Case,
    page: Vec<String>,
    top1_hit: bool,
    top7_hit: bool,
}

fn read_cases(path: &PathBuf) -> Result<Vec<Case>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("读 {} 失败：{e}", path.display()))?;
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
                return Err(format!(
                    "{}:{} 首行不是 query.tsv 表头：{line}",
                    path.display(),
                    ln + 1
                ));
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
        cases.push(Case {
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

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_str_list(xs: &[String]) -> String {
    let body: Vec<String> = xs.iter().map(|s| json_escape(s)).collect();
    format!("[{}]", body.join(", "))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cases_path: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut stamp = String::new();
    let mut max_top: usize = 7;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cases" => {
                cases_path = args.get(i + 1).map(PathBuf::from);
                i += 2;
            }
            "--out" => {
                out_path = args.get(i + 1).map(PathBuf::from);
                i += 2;
            }
            "--stamp" => {
                stamp = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--max-top" => {
                max_top = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(7)
                    .clamp(1, 9);
                i += 2;
            }
            "--version" => {
                println!("engine-oracle {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            other => {
                eprintln!("未知参数：{other}");
                std::process::exit(2);
            }
        }
        let _ = i;
    }
    let (Some(cases_path), Some(out_path)) = (cases_path, out_path) else {
        eprintln!("用法：engine-oracle --cases <query.tsv> --out <quality.json> [--stamp <文本>]");
        std::process::exit(2);
    };
    let cases = match read_cases(&cases_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    // P0 只支持 default 选项；含其它选项的用例不能拿旧服务默认态冒充基线。
    for c in &cases {
        if c.options.trim() != "default" {
            eprintln!("{}: engine-oracle 仅支持 options=default（遇到 {}）", c.id, c.options);
            std::process::exit(2);
        }
        if host_schema(&c.schema).is_none() {
            eprintln!("{}: 未知方案 {}", c.id, c.schema);
            std::process::exit(2);
        }
    }

    let pipe_name = pipe_name_from_env();
    let (mut pipe, handshake) = match Pipe::connect(&pipe_name) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let conf0 = match pipe.conf() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let old_schema = conf0
        .get("schema")
        .unwrap_or(HOST_FULL_SCHEMA)
        .to_string();

    let mut recs: Vec<Rec> = Vec::with_capacity(cases.len());
    let mut cur_schema: Option<&'static str> = None;
    let mut failed = false;
    for case in cases {
        let rs = host_schema(&case.schema).unwrap();
        if cur_schema != Some(rs) {
            let resp = pipe.set("schema", rs).unwrap_or_default();
            if !resp.starts_with("OK") {
                eprintln!("{}: SET schema {rs} 失败：{resp}", case.id);
                failed = true;
                break;
            }
            cur_schema = Some(rs);
        }
        pipe.hide();
        let page = match pipe.cand(&case.input) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("{}: {e}", case.id);
                failed = true;
                break;
            }
        };
        let top1_hit = !case.expect.is_empty()
            && page
                .first()
                .map(|first| case.expect.iter().any(|e| e == first))
                .unwrap_or(false);
        let top7_hit = !case.expect.is_empty()
            && page
                .iter()
                .take(max_top)
                .any(|w| case.expect.iter().any(|e| e == w));
        recs.push(Rec {
            case,
            page,
            top1_hit,
            top7_hit,
        });
    }
    pipe.hide();
    let _ = pipe.set("schema", &old_schema);
    if failed {
        eprintln!("采集中途失败；已尝试还原方案 {old_schema}");
        std::process::exit(2);
    }

    // 汇总
    let mut cats: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new();
    for r in &recs {
        let e = cats.entry(r.case.cat.clone()).or_insert((0, 0, 0, 0));
        e.0 += 1;
        if r.case.expect.is_empty() {
            continue;
        }
        e.1 += 1;
        e.2 += r.top1_hit as usize;
        e.3 += r.top7_hit as usize;
    }

    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"tool\": \"engine-oracle {}\",\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!("  \"stamp\": {},\n", json_escape(&stamp)));
    out.push_str(&format!("  \"server\": {},\n", json_escape(&handshake)));
    out.push_str(&format!("  \"cases_file\": {},\n", json_escape(&cases_path.display().to_string())));
    out.push_str(&format!("  \"old_schema_restored\": {},\n", json_escape(&old_schema)));
    out.push_str("  \"note\": \"旧版宿主服务（Zime V1.6.7）候选首页基线；page 为引擎原始首页项，top7_hit 取前 7 项\",\n");
    out.push_str("  \"summary\": {");
    let summary: Vec<String> = cats
        .iter()
        .map(|(cat, (n, we, t1, t7))| {
            let pct = |a: usize| {
                if *we == 0 {
                    0.0
                } else {
                    (a as f64) * 100.0 / (*we as f64)
                }
            };
            format!(
                "{}: {{\"n\": {}, \"with_expect\": {}, \"top1_hit\": {}, \"top1_pct\": {:.2}, \"top7_hit\": {}, \"top7_pct\": {:.2}}}",
                json_escape(cat),
                n,
                we,
                t1,
                pct(*t1),
                t7,
                pct(*t7)
            )
        })
        .collect();
    out.push_str(&summary.join(", "));
    out.push_str("},\n  \"cases\": [\n");
    for (i, r) in recs.iter().enumerate() {
        let comma = if i + 1 == recs.len() { "" } else { "," };
        out.push_str(&format!(
            "    {{\"id\": {}, \"cat\": {}, \"schema\": {}, \"input\": {}, \"expect\": {}, \"require\": {}, \"top1_hit\": {}, \"top7_hit\": {}, \"page\": {}}}{}\n",
            json_escape(&r.case.id),
            json_escape(&r.case.cat),
            json_escape(&r.case.schema),
            json_escape(&r.case.input),
            json_str_list(&r.case.expect),
            json_escape(&r.case.require),
            r.top1_hit,
            r.top7_hit,
            json_str_list(&r.page),
            comma
        ));
    }
    out.push_str("  ]\n}\n");

    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = std::fs::write(&out_path, out) {
        eprintln!("写 {} 失败：{e}", out_path.display());
        std::process::exit(2);
    }
    for (cat, (n, we, t1, t7)) in &cats {
        println!("{cat}: n={n} with_expect={we} top1={t1} top7={t7}");
    }
    println!("已写 {}（{} 条）", out_path.display(), recs.len());
}
