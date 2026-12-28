//! `engine-compiler` 端到端测试：最小词库 fixture → build → inspect/verify → 引擎排序验证。
//!
//! 不依赖真实 rime 词库与外部数据目录；fixture 写入系统临时目录，测试结束清理。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use engine_core::types::{Effect, Event, FuzzyMask, SchemaId, SessionOptions};
use engine_core::{syllable_id, Session, Workspace};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_engine-compiler")
}

/// 每个测试用独立的临时根目录（按测试名区分，避免并行冲突）。
fn temp_root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zime-compiler-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("创建临时目录失败");
    dir
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("创建父目录失败");
    }
    fs::write(path, text).expect("写入 fixture 失败");
}

/// 最小 rime-ice 风格词库：8105 单字读音表 + base 词 + ext 占位权重短语 + tencent 无注音短语。
fn write_fixture(source: &Path) {
    write(
        &source.join("rime_ice.dict.yaml"),
        "---\nname: rime_ice\nimport_tables:\n  - cn_dicts/8105\n  - cn_dicts/base\n  - cn_dicts/ext\n  - cn_dicts/tencent\n...\n",
    );
    write(
        &source.join("cn_dicts/8105.dict.yaml"),
        "---\nname: 8105\ncolumns:\n  - text\n  - pinyin\n  - weight\n...\n\
         去\tqu\t5000000\n公\tgong\t1000000\n园\tyuan\t900000\n玩\twan\t658958\n\
         完\twan\t1623350\n万\twan\t1201402\n晚\twan\t904532\n\
         真\tzhen\t1000000\n好\thao\t2000000\n棒\tbang\t800000\n\
         中\tzhong\t3000000\n国\tguo\t2000000\n总\tzong\t500000\n过\tguo\t900000\n\
         上\tshang\t3000000\n海\thai\t2000000\n桑\tsang\t300000\n\
         心\txin\t1500000\n新\txin\t2000000\n行\txing\t800000\n",
    );
    write(
        &source.join("cn_dicts/base.dict.yaml"),
        "---\nname: base\n...\n公园\tgong yuan\t490000\n中国\tzhong guo\t5000000\n\
         总过\tzong guo\t1000\n上海\tshang hai\t4000000\n",
    );
    write(
        &source.join("cn_dicts/ext.dict.yaml"),
        "---\nname: ext\n...\n真好棒\tzhen hao bang\t100\n",
    );
    // 与真实 tencent 词库同构：只有 text/weight 两列，不注音（靠 8105 字表自动注音），权重统一占位 100。
    write(
        &source.join("cn_dicts/tencent.dict.yaml"),
        "---\nname: tencent\ncolumns:\n  - text\n  - weight\n...\n去公园玩\t100\n",
    );
}

fn run(args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .output()
        .expect("启动 engine-compiler 失败")
}

fn assert_ok(out: &Output, what: &str) {
    if !out.status.success() {
        panic!(
            "{what} 失败：status={:?}\nstdout:\n{}\nstderr:\n{}",
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn build_is_deterministic_and_verifies() {
    let root = temp_root("deterministic");
    let src = root.join("source");
    let a = root.join("out-a");
    let b = root.join("out-b");
    write_fixture(&src);

    let out = run(&[
        "build",
        "--source",
        src.to_str().unwrap(),
        "--out",
        a.to_str().unwrap(),
    ]);
    assert_ok(&out, "build(a)");
    let out = run(&[
        "build",
        "--source",
        src.to_str().unwrap(),
        "--out",
        b.to_str().unwrap(),
    ]);
    assert_ok(&out, "build(b)");

    for f in ["pinyin.full.lex", "manifest.bin"] {
        let ba = fs::read(a.join(f)).expect("读取产物 a");
        let bb = fs::read(b.join(f)).expect("读取产物 b");
        assert_eq!(ba, bb, "两次构建 {f} 应逐字节一致");
    }

    let inspect = run(&["inspect", "--out", a.to_str().unwrap()]);
    assert_ok(&inspect, "inspect");
    let text = String::from_utf8_lossy(&inspect.stdout);
    assert!(text.contains("pinyin.full"), "inspect 输出应列出 pinyin.full：{text}");

    // verify --source：重编两次并与 out-a 逐字节比较（可复现性）
    let verify = run(&[
        "verify",
        "--out",
        a.to_str().unwrap(),
        "--source",
        src.to_str().unwrap(),
    ]);
    assert_ok(&verify, "verify");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn phrase_prior_calibration_beats_split_path() {
    let root = temp_root("calibration");
    let src = root.join("source");
    let out_dir = root.join("out");
    write_fixture(&src);
    let out = run(&[
        "build",
        "--source",
        src.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_ok(&out, "build");

    let ws = Workspace::open(&out_dir).expect("打开编译产物失败");

    let first = |input: &str| -> String {
        let mut session = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            SessionOptions::default(),
            None,
        )
        .expect("创建会话失败");
        let mut last = None;
        for ch in input.chars() {
            let s = ch.to_string();
            last = Some(session.step(Event::Text(Arc::from(s.as_str()))));
        }
        let last = last.expect("输入不能为空");
        assert!(last.error.is_none(), "输入 {input} 出错：{:?}", last.error);
        last.page
            .first()
            .map(|c| c.text.clone())
            .unwrap_or_default()
    };

    // tencent 无注音短语（权重占位 100）经校准后应胜出：
    // 未校准：整词边 ln(100) − 11 ≈ −6.39；拆分 去+公园+完 ≈ −0.17 → “去公园完”排第一。
    // 校准后：整词边 ln(100000) − 11 ≈ +0.51 → “去公园玩”排第一。
    assert_eq!(first("qugongyuanwan"), "去公园玩");
    // ext 占位权重短语同理（拆成三个高频单字 + 纯单字整句惩罚，未校准也会输）。
    assert_eq!(first("zhenhaobang"), "真好棒");

    let _ = fs::remove_dir_all(&root);
}

/// 模糊音：不匹配的读音按等价类命中；开关关闭或其他组未开时不得越权；
/// 模糊选词后学习记录的是词典侧规范码（zhong+guo）而不是输入侧读音（zong+guo）。
#[test]
fn fuzzy_option_expands_equivalent_syllables() {
    let root = temp_root("fuzzy");
    let src = root.join("source");
    let out_dir = root.join("out");
    write_fixture(&src);
    let out = run(&[
        "build",
        "--source",
        src.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_ok(&out, "build");
    let ws = Workspace::open(&out_dir).expect("打开编译产物失败");

    let with_fuzzy = |bits: u16| SessionOptions {
        fuzzy: FuzzyMask::from_bits(bits),
        ..SessionOptions::default()
    };
    let page_of = |input: &str, opts: SessionOptions| -> Vec<String> {
        let mut session = Session::new(&ws, SchemaId::new("pinyin.full"), opts, None)
            .expect("创建会话失败");
        let mut last = None;
        for ch in input.chars() {
            last = Some(session.step(Event::Text(Arc::from(ch.to_string().as_str()))));
        }
        last.expect("输入不能为空")
            .page
            .iter()
            .map(|c| c.text.clone())
            .collect()
    };

    // 开 zh-z：zong 与 zhong 等价，“中国”压过精确但低频的“总过”
    let zh_z = with_fuzzy(FuzzyMask::ZH_Z);
    let page = page_of("zongguo", zh_z);
    assert_eq!(page.first().map(|s| s.as_str()), Some("中国"), "page={page:?}");
    // 关闭模糊：不得命中“中国”
    let page_off = page_of("zongguo", SessionOptions::default());
    assert!(page_off.iter().all(|t| t != "中国"), "关闭模糊不应命中：{page_off:?}");
    // 只开 zh-z 时 sh-s 不越权
    let page_zh = page_of("sanghai", zh_z);
    assert!(page_zh.iter().all(|t| t != "上海"), "未开 sh-s 不应命中：{page_zh:?}");
    // 开 sh-s：sang 与 shang 等价，“上海”首候选
    let page_sh = page_of("sanghai", with_fuzzy(FuzzyMask::SH_S));
    assert_eq!(page_sh.first().map(|s| s.as_str()), Some("上海"), "page={page_sh:?}");

    // 模糊选词后的学习码是词典侧规范读音 zhong+guo
    let mut session = Session::new(&ws, SchemaId::new("pinyin.full"), zh_z, None)
        .expect("创建会话失败");
    for ch in "zongguo".chars() {
        let _ = session.step(Event::Text(Arc::from(ch.to_string().as_str())));
    }
    let out = session.step(Event::Select { index: 0 });
    let mut learned = None;
    for e in &out.effects {
        if let Effect::Persist(batch) = e {
            for entry in batch.entries() {
                if entry.text == "中国" {
                    learned = Some(entry.syllables.clone());
                }
            }
        }
    }
    assert_eq!(
        learned,
        Some(vec![syllable_id("zhong").unwrap(), syllable_id("guo").unwrap()]),
        "模糊选词应记词典侧规范码"
    );

    let _ = fs::remove_dir_all(&root);
}
