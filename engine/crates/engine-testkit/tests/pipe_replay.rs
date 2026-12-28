//! `engine-replay --old pipe` 集成测试：用本进程内的假命名管道服务端模拟现网 `zime-server`。
//!
//! 验证：查询用 live 旧端结果参与对拍；不支持的选项计入 skipped；开始时快照 CONF，
//! 结束时逐项还原并校验；全程不发送 COMMIT（不触发学习/不污染用户词库）；
//! 管道不可达 / 配置还原失败时退出码 20 且写出结构化产物。
#![cfg(windows)]

use std::collections::BTreeMap;
use std::ffi::{c_void, OsStr};
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

type Handle = *mut c_void;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const PIPE_ACCESS_DUPLEX: u32 = 0x3;
const PIPE_UNLIMITED_INSTANCES: u32 = 255;

#[link(name = "kernel32")]
extern "system" {
    fn CreateNamedPipeW(
        lpname: *const u16,
        open_mode: u32,
        pipe_mode: u32,
        max_instances: u32,
        out_buf: u32,
        in_buf: u32,
        timeout: u32,
        sa: *mut c_void,
    ) -> Handle;
    fn ConnectNamedPipe(h: Handle, ov: *mut c_void) -> i32;
    fn DisconnectNamedPipe(h: Handle) -> i32;
    fn ReadFile(h: Handle, buf: *mut u8, n: u32, read: *mut u32, ov: *mut c_void) -> i32;
    fn WriteFile(h: Handle, buf: *const u8, n: u32, written: *mut u32, ov: *mut u32) -> i32;
    fn CloseHandle(h: Handle) -> i32;
}

fn win_write_all(h: Handle, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let mut written: u32 = 0;
        let ok = unsafe { WriteFile(h, bytes.as_ptr(), bytes.len() as u32, &mut written, std::ptr::null_mut()) };
        if ok == 0 || written == 0 {
            break;
        }
        bytes = &bytes[written as usize..];
    }
}

fn hex_encode(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(h: &str) -> Option<String> {
    let b = h.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks(2) {
        let s = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(s, 16).ok()?);
    }
    String::from_utf8(out).ok()
}

struct FakePipe {
    name: String,
    log: Arc<Mutex<Vec<String>>>,
    state: Arc<Mutex<BTreeMap<String, String>>>,
}

fn initial_state() -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for (k, v) in [
        ("schema", "double_pinyin"),
        ("emoji", "0"),
        ("layout", "horizontal"),
        ("page", "7"),
        ("fuzzy", "zcs,nl"),
        ("trad", "0"),
        ("learn", "1"),
        ("ascii", "0"),
        ("full", "0"),
        ("punct", "0"),
    ] {
        m.insert(k.to_string(), v.to_string());
    }
    m
}

fn handle_fake_line(
    line: &str,
    state: &Arc<Mutex<BTreeMap<String, String>>>,
    deny: Option<&str>,
) -> String {
    if let Some(d) = deny {
        if line.starts_with(d) {
            return "ERR forced\n".to_string();
        }
    }
    let mut it = line.split_whitespace();
    match it.next().unwrap_or("") {
        "HELLO" => "OK 5 zime-server-fake\n".to_string(),
        "PING" => "PONG\n".to_string(),
        "CONF" => {
            let s = state.lock().unwrap();
            let mut out = String::from("CONF");
            for (k, v) in s.iter() {
                // 与现网一致：CONF 不含 trad（需用 STAT 查询）
                if k == "trad" {
                    continue;
                }
                out.push_str(&format!(" {k}={v}"));
            }
            out.push('\n');
            out
        }
        "STAT" | "STATUS" => {
            let s = state.lock().unwrap();
            let trad = s.get("trad").map(|v| v.as_str()).unwrap_or("0");
            format!("STAT ascii=0 full=0 punct=0 trad={trad}\n")
        }
        "SET" => {
            let key = it.next().unwrap_or("");
            let val = it.next().unwrap_or("");
            match key {
                "schema" => {
                    state
                        .lock()
                        .unwrap()
                        .insert("schema".to_string(), val.to_string());
                    format!("OK schema {val}\n")
                }
                "emoji" => {
                    state
                        .lock()
                        .unwrap()
                        .insert("emoji".to_string(), val.to_string());
                    format!("OK emoji {val}\n")
                }
                "trad" => {
                    state
                        .lock()
                        .unwrap()
                        .insert("trad".to_string(), val.to_string());
                    format!("STAT ascii=0 full=0 punct=0 trad={val}\n")
                }
                "fuzzy" => {
                    state
                        .lock()
                        .unwrap()
                        .insert("fuzzy".to_string(), val.to_string());
                    format!("OK fuzzy {val}\n")
                }
                other => format!("ERR badarg {other}\n"),
            }
        }
        "CAND" => {
            let spelling = hex_decode(it.next().unwrap_or("")).unwrap_or_default();
            let words: Vec<&str> = match spelling.as_str() {
                "nihao" => vec!["你好", "拟好", "你"],
                "ni" => vec!["你", "尼", "泥"],
                "shijie" => vec!["世界", "时节", "师姐"],
                "zongguo" => vec!["中国", "总过"],
                _ => vec!["结果", "解果", "姐果"],
            };
            let mut resp = format!("LIST {}", words.len());
            for w in words {
                resp.push(' ');
                resp.push_str(&hex_encode(w));
            }
            resp.push('\n');
            resp
        }
        "FLIP" => "OK\n".to_string(),
        "HIDE" => "OK\n".to_string(),
        "COMMIT" => "ERR unexpected-commit\n".to_string(),
        _ => "ERR unknown\n".to_string(),
    }
}

fn unique_suffix() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{}", std::process::id(), nanos)
}

fn spawn_fake_pipe(prefix: &str, deny: Option<&str>) -> FakePipe {
    let name = format!(r"\\.\pipe\{prefix}-{}", unique_suffix());
    let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let state: Arc<Mutex<BTreeMap<String, String>>> = Arc::new(Mutex::new(initial_state()));
    let log_t = Arc::clone(&log);
    let state_t = Arc::clone(&state);
    let name_w: Vec<u16> = OsStr::new(&name).encode_wide().chain(Some(0)).collect();
    let deny_t = deny.map(|s| s.to_string());
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    thread::spawn(move || {
        let h = unsafe {
            CreateNamedPipeW(
                name_w.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                0,
                PIPE_UNLIMITED_INSTANCES,
                65536,
                65536,
                0,
                std::ptr::null_mut(),
            )
        };
        // 管道创建后即可通知测试继续（Connect 待客户端连上才返回）
        let _ = tx.send(());
        if h == INVALID_HANDLE_VALUE {
            return;
        }
        unsafe {
            ConnectNamedPipe(h, std::ptr::null_mut());
        }
        let mut pending: Vec<u8> = Vec::new();
        loop {
            let mut buf = [0u8; 4096];
            let mut n: u32 = 0;
            let ok = unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut()) };
            if ok == 0 || n == 0 {
                break;
            }
            pending.extend_from_slice(&buf[..n as usize]);
            while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
                let raw: Vec<u8> = pending.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&raw)
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                log_t.lock().unwrap().push(line.clone());
                let resp = handle_fake_line(&line, &state_t, deny_t.as_deref());
                win_write_all(h, resp.as_bytes());
            }
        }
        unsafe {
            DisconnectNamedPipe(h);
            CloseHandle(h);
        }
    });
    // 服务端线程已创建管道（即使客户端随后连不上也会很快返回）
    let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
    FakePipe { name, log, state }
}

const QUERY_TSV: &str = "id\tcat\tschema\toptions\tinput\texpect\trequire\tnote\n\
q-c1-0001\tC1\tpinyin.full\tdefault\tnihao\t你好\ttop1\t基础词\n\
q-c1-0002\tC1\tpinyin.full\temoji=1\tnihao\t你好\ttop1\tEmoji 开关（旧端可表达）\n\
q-c1-0003\tC1\tpinyin.full\ttraditional=1\tnihao\t你好\ttop1\t简繁开关（旧端可表达）\n\
q-c1-0004\tC1\tpinyin.double.ziran\tdefault\tni\t你\ttop1\t双拼方案\n\
q-c5-0001\tC5\tpinyin.full\tfuzzy=zh-z\tzongguo\t中国\ttop1\t细项模糊音（旧端原样透传）\n\
q-c12-0001\tC12\tpinyin.full\tnow=2026-12-28T13:45\trq\t日期\ttop1\t旧端无时间上下文\n";

const FAKE_NEW_PY: &str = r#"
import sys, json
out = sys.argv[sys.argv.index('--out') + 1]
rows = [
    ("q-c1-0001", "C1", ["你好"], "top1", ["你好", "拟好", "你"]),
    ("q-c1-0002", "C1", ["你好"], "top1", ["你好", "拟好", "你"]),
    ("q-c1-0003", "C1", ["你好"], "top1", ["你好", "拟好", "你"]),
    ("q-c1-0004", "C1", ["你"], "top1", ["你", "尼", "泥"]),
    ("q-c5-0001", "C5", ["中国"], "top1", ["中国", "总过"]),
    ("q-c12-0001", "C12", ["日期"], "top1", ["日期"]),
]
with open(out, "r+" if False else "w", encoding="utf-8") as f:
    for cid, cat, expect, require, texts in rows:
        f.write(json.dumps({"id": cid, "cat": cat, "expect": expect,
                            "require": require, "texts": texts, "select0": None},
                           ensure_ascii=False) + "\n")
"#;

fn python_exe() -> String {
    std::env::var("ZIME_PYTHON")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "python".to_string())
}

fn make_case_dir(root: &Path) -> PathBuf {
    let cases = root.join("cases");
    fs::create_dir_all(&cases).unwrap();
    fs::write(cases.join("query.tsv"), QUERY_TSV).unwrap();
    let script = root.join("fake_new.py");
    fs::write(&script, FAKE_NEW_PY).unwrap();
    cases
}

fn new_cmd(script: &Path, data: &Path) -> String {
    format!("{} \"{}\" batch --data \"{}\"", python_exe(), script.display(), data.display())
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn old_pipe_live_query_snapshots_and_restores_config() {
    let root = std::env::temp_dir().join(format!("zime-replay-pipe-ok-{}", unique_suffix()));
    let cases = make_case_dir(&root);
    let out = root.join("out");
    let script = root.join("fake_new.py");
    let fake = spawn_fake_pipe("zime-replay-ok", None);
    let initial = fake.state.lock().unwrap().clone();

    let output = Command::new(env!("CARGO_BIN_EXE_engine-replay"))
        .args([
            "--cases",
            cases.to_str().unwrap(),
            "--old",
            "pipe",
            "--pipe-name",
            &fake.name,
            "--new",
            &new_cmd(&script, &root.join("data")),
            "--modes",
            "query",
            "--out",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "status={:?}\nstdout={}\nstderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let q = read_json(&out.join("quality.json"));
    assert_eq!(q["old"]["kind"], "pipe");
    assert_eq!(q["old"]["cases"], 5);
    assert_eq!(q["old"]["pipe"]["restored"], true);
    assert_eq!(q["old"]["pipe"]["skipped"], 1);
    assert!(q["old"]["pipe"]["server"]
        .as_str()
        .unwrap()
        .contains("zime-server-fake"));
    assert_eq!(q["passed"], true);
    assert!(q["gates"]
        .as_array()
        .unwrap()
        .iter()
        .all(|g| g["pass"].as_bool() != Some(false)));

    let live = read_json(&out.join("old-live.json"));
    assert_eq!(live["format"], "zime-old-live-v1");
    assert_eq!(live["restored"], true);
    assert!(live["error"].is_null());
    assert_eq!(live["cases"].as_array().unwrap().len(), 5);
    let skipped: Vec<&str> = live["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(skipped, vec!["q-c12-0001"]);
    assert!(live["skipped"][0]["reason"]
        .as_str()
        .unwrap()
        .contains("now"));

    let snap = read_json(&out.join("old-conf-snapshot.json"));
    assert_eq!(snap["format"], "zime-old-conf-snapshot-v1");
    assert_eq!(snap["fields"]["schema"], "double_pinyin");
    assert_eq!(snap["fields"]["fuzzy"], "zcs,nl");
    // 现网 CONF 不含 trad：快照从 STAT 读取，不能把 STAT 字段混进 CONF 表
    assert!(snap["fields"]["trad"].is_null());
    assert_eq!(snap["stat"]["trad"], "0");
    assert!(snap["stat_raw"].as_str().unwrap().starts_with("STAT "));

    // 配置逐项还原：最终状态与初始完全一致
    let after = fake.state.lock().unwrap().clone();
    assert_eq!(after, initial, "配置未完整还原：{after:?}");

    let log = fake.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l == "HELLO 5"));
    assert!(log.iter().any(|l| l == "CONF"));
    assert!(log.iter().any(|l| l == "STAT"));
    assert!(log
        .iter()
        .any(|l| l == &format!("CAND {} 0 0 0", hex_encode("nihao"))));
    assert!(log
        .iter()
        .any(|l| l == &format!("CAND {} 0 0 0", hex_encode("zongguo"))));
    assert!(log.iter().any(|l| l == "SET schema double_pinyin"));
    assert!(log.iter().any(|l| l == "SET emoji 0"));
    assert!(log.iter().any(|l| l == "SET trad 0"));
    assert!(log.iter().any(|l| l == "SET fuzzy zcs,nl"));
    assert!(log.iter().any(|l| l == "SET fuzzy zh-z"));
    // 同选项分组合并：schema 的切换次数应远少于用例数（不因每例重复 SET）
    let schema_sets = log
        .iter()
        .filter(|l| l.starts_with("SET schema "))
        .count();
    assert!(schema_sets <= 6, "SET schema 次数过多：{schema_sets}，{log:?}");
    assert!(
        !log.iter().any(|l| l.starts_with("COMMIT")),
        "查询对拍不应发送 COMMIT：{log:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn old_pipe_unavailable_exits_20() {
    let root = std::env::temp_dir().join(format!("zime-replay-pipe-miss-{}", unique_suffix()));
    let cases = make_case_dir(&root);
    let out = root.join("out");
    let script = root.join("fake_new.py");
    let missing = format!(r"\\.\pipe\zime-replay-missing-{}", unique_suffix());
    let output = Command::new(env!("CARGO_BIN_EXE_engine-replay"))
        .args([
            "--cases",
            cases.to_str().unwrap(),
            "--old",
            "pipe",
            "--pipe-name",
            &missing,
            "--new",
            &new_cmd(&script, &root.join("data")),
            "--modes",
            "query",
            "--out",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(20));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("旧端管道不可用") || stderr.contains("打开管道"),
        "stderr={stderr}"
    );
    assert!(!out.join("old-live.json").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn old_pipe_restore_failure_exits_20_and_writes_report() {
    let root = std::env::temp_dir().join(format!("zime-replay-pipe-restore-{}", unique_suffix()));
    let cases = make_case_dir(&root);
    let out = root.join("out");
    let script = root.join("fake_new.py");
    // 初始方案 double_pinyin_mspy；用例切到 rime_ice 后，还原 SET schema double_pinyin_mspy 被拒
    let fake = spawn_fake_pipe("zime-replay-restore", Some("SET schema double_pinyin_mspy"));
    fake.state
        .lock()
        .unwrap()
        .insert("schema".to_string(), "double_pinyin_mspy".to_string());
    let output = Command::new(env!("CARGO_BIN_EXE_engine-replay"))
        .args([
            "--cases",
            cases.to_str().unwrap(),
            "--old",
            "pipe",
            "--pipe-name",
            &fake.name,
            "--new",
            &new_cmd(&script, &root.join("data")),
            "--modes",
            "query",
            "--out",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(20));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("配置恢复失败"), "stderr={stderr}");
    let live = read_json(&out.join("old-live.json"));
    assert_eq!(live["restored"], false);
    assert!(live["error"]
        .as_str()
        .unwrap()
        .contains("配置还原失败"));
    assert!(!out.join("quality.json").exists());
    let log = fake.log.lock().unwrap().clone();
    assert!(!log.iter().any(|l| l.starts_with("COMMIT")));
    let _ = fs::remove_dir_all(&root);
}
