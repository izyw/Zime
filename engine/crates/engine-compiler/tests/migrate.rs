//! `engine-compiler migrate` 端到端测试（acceptance.md §5）。
//!
//! - 使用 `docs/engine/cases/fixtures/migrate/` 下的旧数据 fixture（由
//!   `docs/engine/cases/gen/gen_migrate_fixtures.py` 生成），复制到隔离测试目录后再运行，
//!   不修改 fixture 与任何真实用户目录；
//! - 隔离根目录默认取系统临时目录；设置环境变量 `ZIME_MIGRATE_TEST_ROOT` 可指定
//!   （验收时设为 `E:\test\engine\migrate`）；
//! - 覆盖：userdb 多快照合并规则与计数校验、userfreq/phrases/pinned/custom/learned/suppressed
//!   语义、墓碑优先与重学恢复、`--data` 词典读音映射、空/损坏/超大文件结构化错误与退出码、
//!   输入文件只读不破坏、重复运行幂等、迁移产物可被 `Session::import_user_tsv` 导入并生效。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use engine_core::syllable_id;
use engine_core::types::{
    CandidateSource, CivilTime, Effect, Event, ExternalContext, SchemaId, SessionOptions,
    StepOutput,
};
use engine_core::user::UserOverlay;
use engine_core::{Session, Workspace};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_engine-compiler")
}

/// 每个测试用独立的隔离目录（按进程 + 测试名区分，避免并行冲突）。
fn test_root(name: &str) -> PathBuf {
    let base = match std::env::var("ZIME_MIGRATE_TEST_ROOT") {
        Ok(v) if !v.trim().is_empty() => PathBuf::from(v.trim()),
        _ => std::env::temp_dir().join("zime-migrate-tests"),
    };
    let dir = base.join(format!("{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("创建隔离测试目录失败");
    dir
}

fn fixtures_dir() -> PathBuf {
    // `CARGO_MANIFEST_DIR` = `<仓库>/crates/engine-compiler`；向上两级为 `engine/`（宿主仓库）或独立仓库根。
    // 宿主仓库：fixture 在 `<repo>/docs/engine/cases/fixtures/migrate`；
    // 独立仓库（拆仓后）：fixture 在 `<root>/docs/cases/fixtures/migrate`。两处自动探测。
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let host = root
        .join("..")
        .join("docs")
        .join("engine")
        .join("cases")
        .join("fixtures")
        .join("migrate");
    if host.is_dir() {
        return host;
    }
    root.join("docs")
        .join("cases")
        .join("fixtures")
        .join("migrate")
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("创建目标目录失败");
    for ent in fs::read_dir(src).expect("读取 fixture 目录失败") {
        let ent = ent.expect("读取目录项失败");
        let from = ent.path();
        let to = dst.join(ent.file_name());
        if from.is_dir() {
            copy_dir(&from, &to);
        } else {
            fs::copy(&from, &to).expect("复制 fixture 文件失败");
        }
    }
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("创建父目录失败");
    }
    fs::write(path, text).expect("写入文件失败");
}

fn run(args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .output()
        .expect("启动 engine-compiler 失败")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

fn assert_ok(out: &Output, what: &str) {
    if !out.status.success() {
        panic!(
            "{what} 失败：status={:?}\nstdout:\n{}\nstderr:\n{}",
            out.status.code(),
            stdout(out),
            stderr(out)
        );
    }
}

/// 读取目录下所有文件的相对路径与字节（用于“只读导入不破坏原文件”比对）。
fn snapshot_tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, acc: &mut Vec<(String, Vec<u8>)>) {
        let mut ents: Vec<_> = fs::read_dir(dir)
            .expect("读取目录失败")
            .flatten()
            .map(|e| e.path())
            .collect();
        ents.sort();
        for p in ents {
            if p.is_dir() {
                walk(root, &p, acc);
            } else {
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                acc.push((rel, fs::read(&p).expect("读取文件失败")));
            }
        }
    }
    let mut acc = Vec::new();
    walk(root, root, &mut acc);
    acc
}

// ---- 报告 JSON 读取辅助（不引入额外依赖：按已知格式切片）----

fn slice<'a>(s: &'a str, start: &str, end: &str) -> &'a str {
    let i = s
        .find(start)
        .unwrap_or_else(|| panic!("报告中缺少片段 {start:?}：\n{s}"));
    let rest = &s[i + start.len()..];
    let j = rest
        .find(end)
        .unwrap_or_else(|| panic!("报告中缺少结束标记 {end:?}：\n{s}"));
    &rest[..j]
}

fn field_raw<'a>(s: &'a str, key: &str) -> &'a str {
    let pat = format!("\"{key}\": ");
    let i = s
        .find(&pat)
        .unwrap_or_else(|| panic!("缺少字段 {key}：\n{s}"));
    let rest = &s[i + pat.len()..];
    let end = rest
        .find(|c: char| c == ',' || c == '\n')
        .unwrap_or(rest.len());
    rest[..end].trim()
}

fn field_int(s: &str, key: &str) -> i64 {
    let raw = field_raw(s, key);
    raw.parse::<i64>()
        .unwrap_or_else(|_| panic!("字段 {key} 不是整数：{raw:?}"))
}

fn field_bool(s: &str, key: &str) -> bool {
    match field_raw(s, key) {
        "true" => true,
        "false" => false,
        other => panic!("字段 {key} 不是布尔值：{other:?}"),
    }
}

/// 返回所有 `"kind": "<kind>"` 所属来源对象（从 kind 行到对象结束 `\n    }`）的切片。
fn source_slices<'a>(report: &'a str, kind: &str) -> Vec<&'a str> {
    let head = format!("\"kind\": \"{kind}\"");
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(i) = report[pos..].find(&head) {
        let abs = pos + i;
        let rest = &report[abs..];
        let end = rest.find("\n    }").unwrap_or(rest.len());
        out.push(&rest[..end]);
        pos = abs + end.max(1);
    }
    out
}

fn counts_slice(report: &str) -> &str {
    slice(report, "\"counts\": {", "\"self_check\":")
}

fn self_check_slice(report: &str) -> &str {
    slice(report, "\"self_check\": {", "\"userdb_merge\":")
}

fn userdb_merge_slice(report: &str) -> &str {
    slice(report, "\"userdb_merge\": {", "\"sources\": [")
}

fn outputs_slice(report: &str) -> &str {
    slice(report, "\"outputs\": {", "\"counts\":")
}

// ---- 引擎侧辅助 ----

fn feed(session: &mut Session, input: &str) -> StepOutput {
    let mut last = None;
    for ch in input.chars() {
        last = Some(session.step(Event::Text(Arc::from(ch.to_string().as_str()))));
    }
    last.expect("输入不能为空")
}

fn texts(out: &StepOutput) -> Vec<&str> {
    out.page.iter().map(|c| c.text.as_str()).collect()
}

fn commits(out: &StepOutput) -> Vec<String> {
    out.effects
        .iter()
        .filter_map(|e| match e {
            Effect::Commit { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn new_session(ws: &Workspace, user: Option<UserOverlay>) -> Session {
    Session::new(
        ws,
        SchemaId::new("pinyin.full"),
        SessionOptions::default(),
        user,
    )
    .expect("创建会话失败")
}

const EXPECTED_USER_TSV: &str = "\
# Zime 引擎用户层 TSV v1（kind=word 已学词 / pin 置顶 / erase 删除墓碑 / phrase 自定义短语）
# 列：kind<TAB>text<TAB>code<TAB>count；word/pin/erase 的 code 为空格分隔的规范音节；text 中 \\t \\n \\r \\\\ 转义
kind\ttext\tcode\tcount
word\t你好\tni hao\t8
word\t上海\tshang hai\t12
word\t我喜欢你\two xi huan ni\t1
word\t真好棒\tzhen hao bang\t9
pin\t上海\tshang hai\t0
pin\t总过\tzong guo\t0
erase\t公园\tgong yuan\t0
erase\t国家\tguo jia\t0
erase\t中国\tzhong guo\t0
phrase\t时间\\n第二行\tsj\t0
phrase\t今天是 {date}\trq\t0
phrase\t北京市朝阳区\\n100000\tdz\t0
";

const EXPECTED_MERGED_TSV: &str = "\
# 旧 userdb 快照合并结果（engine-compiler migrate 审计用，不直接导入引擎）
# 列：code<TAB>word<TAB>commits<TAB>dee<TAB>tick；commits<0 为旧版删除墓碑
# 合并规则同旧版 UserDbMerger：同键 |commits| 大者胜、dee（权重）/tick（时钟）取较大
code\tword\tcommits\tdee\ttick
guo jia\t国家\t-2\t3\t30
ni hao\t你好\t8\t10\t100
shang hai\t上海\t4\t7\t300
zhong guo\t中国\t3\t9\t500
";

#[test]
fn migrate_fixture_merges_imports_and_drives_session() {
    let root = test_root("fixture");
    let legacy = root.join("legacy");
    copy_dir(&fixtures_dir(), &legacy);
    let data_src = legacy.join("dict_source");
    let data = root.join("data");

    // 先用 fixture 词典源编译出引擎数据产物（供 migrate --data 建立词文本 → 读音索引）
    let build = run(&[
        "build",
        "--source",
        data_src.to_str().unwrap(),
        "--out",
        data.to_str().unwrap(),
    ]);
    assert_ok(&build, "build(dict_source)");

    // 运行前记录旧数据目录全部文件字节，验证迁移全程只读
    let before = snapshot_tree(&legacy);

    let out1 = root.join("out1");
    let run1 = run(&[
        "migrate",
        "--legacy-user",
        legacy.to_str().unwrap(),
        "--out",
        out1.to_str().unwrap(),
        "--data",
        data.to_str().unwrap(),
    ]);
    assert_ok(&run1, "migrate(run1)");
    let text = stdout(&run1);
    assert!(
        text.starts_with("OK migrate words=4 pins=2 erases=3 phrases=3 bad_lines=10 skipped=5 unmapped=1 out="),
        "stdout 摘要不符：{text:?}"
    );
    assert!(stderr(&run1).is_empty(), "stderr 应为空：{:?}", stderr(&run1));

    // 只读导入：旧数据目录逐字节未变
    assert_eq!(snapshot_tree(&legacy), before, "迁移不得修改旧数据文件");

    let report = fs::read_to_string(out1.join("migrate-report.json")).expect("读取报告失败");
    assert!(report.contains("\"format\": \"zime-migrate-report-v1\""));
    assert!(report.contains("\"status\": \"ok\""));
    // 每个旧数据来源路径（相对旧数据根）
    assert!(report.contains("\"path\": \"user-a/pinyin.userdb.txt\""));
    assert!(report.contains("\"path\": \"user-b/pinyin.userdb.txt\""));

    // ---- 顶层计数 ----
    let counts = counts_slice(&report);
    assert_eq!(field_int(counts, "words"), 4);
    assert_eq!(field_int(counts, "pins"), 2);
    assert_eq!(field_int(counts, "erases"), 3);
    assert_eq!(field_int(counts, "phrases"), 3);
    assert_eq!(field_int(counts, "imported"), 12);
    assert_eq!(field_int(counts, "bad_lines"), 10);
    assert_eq!(field_int(counts, "skipped"), 5);
    assert_eq!(field_int(counts, "unmapped"), 1);
    assert_eq!(field_int(counts, "duplicates"), 4);
    // 墓碑优先：中国（word+pin）、公园（word+pin）
    assert_eq!(field_int(counts, "words_overridden_by_erase"), 2);
    assert_eq!(field_int(counts, "pins_overridden_by_erase"), 1);
    assert_eq!(field_int(counts, "sources_total"), 8);
    assert_eq!(field_int(counts, "sources_ok"), 8);
    assert_eq!(field_int(counts, "sources_empty"), 0);
    assert_eq!(field_int(counts, "sources_missing"), 0);
    assert_eq!(field_int(counts, "sources_error"), 0);

    // ---- 自检：迁移产物可被同实现导入且往返逐字节一致 ----
    let sc = self_check_slice(&report);
    assert_eq!(field_int(sc, "words"), 4);
    assert_eq!(field_int(sc, "pins"), 2);
    assert_eq!(field_int(sc, "erased"), 3);
    assert_eq!(field_int(sc, "phrases"), 3);
    assert_eq!(field_int(sc, "skipped"), 0);
    assert!(field_bool(sc, "roundtrip"));
    assert!(field_bool(sc, "ok"));

    // ---- userdb 多快照合并：|commits| 大者胜、dee/tick 取大、新负频忽略 ----
    let merge = userdb_merge_slice(&report);
    assert_eq!(field_int(merge, "files"), 2);
    assert_eq!(field_int(merge, "parsed"), 12);
    assert_eq!(field_int(merge, "bad"), 4);
    assert_eq!(field_int(merge, "valid_entries"), 8);
    assert_eq!(
        field_int(merge, "parsed"),
        field_int(merge, "valid_entries") + field_int(merge, "bad"),
        "解析条目数 = 导入成功数 + 坏行数"
    );
    assert_eq!(field_int(merge, "unique"), 4);
    assert_eq!(field_int(merge, "merged_rows"), 3);
    assert_eq!(field_int(merge, "ignored_new_negative"), 1);
    assert_eq!(field_int(merge, "invalid_code"), 0);
    assert_eq!(field_int(merge, "mapped_words"), 3);
    assert_eq!(field_int(merge, "mapped_erases"), 1);

    // ---- 各来源解析/坏行计数 ----
    let snaps = source_slices(&report, "userdb_snapshot");
    assert_eq!(snaps.len(), 2, "应有 2 个 userdb 快照来源");
    assert_eq!(field_int(snaps[0], "parsed"), 7);
    assert_eq!(field_int(snaps[0], "imported"), 3);
    assert_eq!(field_int(snaps[0], "bad"), 4);
    for reason in ["columns<3", "empty-code", "empty-word", "zero-value"] {
        assert!(snaps[0].contains(reason), "快照坏行原因缺少 {reason}");
    }
    assert_eq!(field_int(snaps[1], "parsed"), 5);
    assert_eq!(field_int(snaps[1], "imported"), 5);
    assert_eq!(field_int(snaps[1], "bad"), 0);

    let pinned = &source_slices(&report, "pinned")[0];
    assert_eq!(field_int(pinned, "parsed"), 3);
    assert_eq!(field_int(pinned, "imported"), 3);
    let custom = &source_slices(&report, "custom_words")[0];
    assert_eq!(field_int(custom, "imported"), 0);
    assert_eq!(field_int(custom, "skipped"), 1);
    assert_eq!(field_int(custom, "duplicates"), 1, "与置顶重复的应计 duplicates");
    let learned = &source_slices(&report, "learned_words")[0];
    assert_eq!(field_int(learned, "parsed"), 2);
    assert_eq!(field_int(learned, "imported"), 1);
    assert_eq!(field_int(learned, "duplicates"), 1);

    let phrases = &source_slices(&report, "phrases")[0];
    assert_eq!(field_int(phrases, "parsed"), 8);
    assert_eq!(field_int(phrases, "imported"), 3);
    assert_eq!(field_int(phrases, "bad"), 4);
    assert_eq!(field_int(phrases, "skipped"), 1);
    assert_eq!(field_int(phrases, "duplicates"), 1);
    assert!(phrases.contains("invalid-code"));
    assert!(phrases.contains("invalid-text"));

    let freq = &source_slices(&report, "userfreq")[0];
    assert_eq!(field_int(freq, "parsed"), 9);
    assert_eq!(field_int(freq, "imported"), 4);
    assert_eq!(field_int(freq, "bad"), 2);
    assert_eq!(field_int(freq, "skipped"), 2);
    assert_eq!(field_int(freq, "unmapped"), 1);
    assert_eq!(field_int(freq, "duplicates"), 1);
    assert_eq!(field_int(freq, "zero_count"), 1);
    assert_eq!(field_int(freq, "unique_words"), 5);
    assert!(
        freq.contains("\"unmapped_samples\": [{\"word\": \"未映射词\", \"count\": 7}]"),
        "未映射样本应列出：{freq}"
    );
    assert!(freq.contains("bad-count"));
    assert!(freq.contains("missing-tab"));

    let suppressed = &source_slices(&report, "suppressed")[0];
    assert_eq!(field_int(suppressed, "parsed"), 2);
    assert_eq!(field_int(suppressed, "imported"), 2);

    // ---- 产物：user.tsv 精确字节、审计合并 TSV、报告输出字段 ----
    let outputs = outputs_slice(&report);
    assert!(outputs.contains("\"user_tsv\": \"user.tsv\""));
    let user_tsv = fs::read_to_string(out1.join("user.tsv")).expect("读取 user.tsv 失败");
    assert_eq!(user_tsv, EXPECTED_USER_TSV, "user.tsv 内容/顺序/转义不符");
    let merged_tsv =
        fs::read_to_string(out1.join("userdb-merged.tsv")).expect("读取 userdb-merged.tsv 失败");
    assert_eq!(merged_tsv, EXPECTED_MERGED_TSV, "userdb 合并审计文件不符");
    assert!(!report.contains("\"errors\": [{\"code\""), "正常输入不应有顶层错误");

    // ---- 另一入口路径：--legacy-user 指向旧版 user 目录，靠布局解析找到数据根与默认 syncdir ----
    let out2 = root.join("out2");
    let legacy_user_entry = legacy.join(concat!("r", "ime")).join("user");
    let run2 = run(&[
        "migrate",
        "--legacy-user",
        legacy_user_entry.to_str().unwrap(),
        "--out",
        out2.to_str().unwrap(),
        "--data",
        data.to_str().unwrap(),
    ]);
    assert_ok(&run2, "migrate(from legacy user dir)");
    assert!(
        report_path_eq(&out1.join("user.tsv"), &out2.join("user.tsv")),
        "从旧版 user 目录进入应得到同一 user.tsv"
    );
    let report2 = fs::read_to_string(out2.join("migrate-report.json")).expect("读取报告失败");
    let inputs2 = slice(&report2, "\"inputs\": {", "\"outputs\":");
    assert!(
        inputs2.contains("legacy_syncdir_explicit\": false"),
        "默认 syncdir 不应标记为显式：{inputs2}"
    );

    // ---- 重复运行幂等：同输入再跑一次，产物字节一致 ----
    let out3 = root.join("out3");
    let run3 = run(&[
        "migrate",
        "--legacy-user",
        legacy.to_str().unwrap(),
        "--out",
        out3.to_str().unwrap(),
        "--data",
        data.to_str().unwrap(),
    ]);
    assert_ok(&run3, "migrate(run3 idempotent)");
    for f in ["user.tsv", "userdb-merged.tsv", "migrate-report.json"] {
        assert_eq!(
            fs::read(out1.join(f)).unwrap(),
            fs::read(out3.join(f)).unwrap(),
            "重复运行 {f} 应逐字节一致"
        );
    }

    // ---- 迁移产物导入引擎：置顶/删除/短语/已学词行为 ----
    let ws = Workspace::open(&data).expect("打开编译产物失败");
    let mut s = new_session(&ws, None);
    let rep = s.import_user_tsv(&user_tsv).expect("导入迁移产物失败");
    assert_eq!(
        (rep.words, rep.pins, rep.erased, rep.phrases, rep.skipped),
        (4, 2, 3, 3, 0),
        "导入计数应与迁移自检一致"
    );
    assert_eq!(s.export_user_tsv(), user_tsv, "导入后再导出应逐字节一致");

    // 置顶仍置顶：总过 压过词典高频词 中国（后者已被删除）
    let out = feed(&mut s, "zongguo");
    assert_eq!(texts(&out)[0], "总过", "置顶词应排最前：{:?}", texts(&out));
    // 删除墓碑不复活：中国（删除词 + 词典词）不出现
    s.reset();
    let out = feed(&mut s, "zhongguo");
    assert!(
        !texts(&out).iter().any(|t| *t == "中国"),
        "已删除词不得复活：{:?}",
        texts(&out)
    );
    // 公园：置顶被墓碑覆盖并移除，不出现
    s.reset();
    let out = feed(&mut s, "gongyuan");
    assert!(
        !texts(&out).iter().any(|t| *t == "公园"),
        "被删除的置顶词不得复活：{:?}",
        texts(&out)
    );
    // 上海：留存置顶，仍排最前
    s.reset();
    let out = feed(&mut s, "shanghai");
    assert_eq!(texts(&out)[0], "上海", "留存置顶应排最前：{:?}", texts(&out));

    // 自造词（learned_words）：按拼写切分迁移为已学词，可出候选并上屏
    s.reset();
    let out = feed(&mut s, "woxihuanni");
    assert_eq!(texts(&out)[0], "我喜欢你", "自造词应可出候选：{:?}", texts(&out));
    assert_eq!(out.page[0].source, CandidateSource::UserLearned);
    let sel = s.step(Event::Select { index: 0 });
    assert_eq!(commits(&sel), vec!["我喜欢你".to_string()]);

    // 自定义短语：字面 \n 还原为真实换行；上屏展开多行、不学习
    s.reset();
    let out = feed(&mut s, "dz");
    assert_eq!(out.page[0].text, "北京市朝阳区");
    assert_eq!(out.page[0].source, CandidateSource::UserPhrase);
    let sel = s.step(Event::Select { index: 0 });
    assert_eq!(commits(&sel), vec!["北京市朝阳区\n100000".to_string()]);

    // 自定义短语：{date} 占位符保留，注入 now 后上屏展开
    s.reset();
    s.set_context(ExternalContext {
        now: Some(CivilTime {
            year: 2026,
            month: 12,
            day: 28,
            hour: 9,
            minute: 5,
            second: 0,
            weekday: 1,
        }),
        utc_offset_minutes: 480,
    });
    let out = feed(&mut s, "rq");
    assert_eq!(out.page[0].text, "今天是 {date}", "候选窗展示原标题（含占位符）");
    assert_eq!(out.page[0].source, CandidateSource::UserPhrase);
    let sel = s.step(Event::Select { index: 0 });
    assert_eq!(commits(&sel), vec!["今天是 2026-12-28".to_string()]);

    // ---- 重学可恢复：对删除墓碑同键 record 一次即清墓碑并恢复候选 ----
    let user = UserOverlay::new();
    let rep = user.import_tsv(&user_tsv).expect("导入覆盖层失败");
    assert_eq!((rep.words, rep.pins, rep.erased, rep.phrases, rep.skipped), (4, 2, 3, 3, 0));
    let zhong_guo = vec![
        syllable_id("zhong").expect("zhong"),
        syllable_id("guo").expect("guo"),
    ];
    assert!(user.is_erased(&zhong_guo, "中国"), "迁移后墓碑应存在");
    // 同一覆盖层的会话：删除词不复活
    let mut s_re = new_session(&ws, Some(user.clone()));
    let out = feed(&mut s_re, "zhongguo");
    assert!(!texts(&out).iter().any(|t| *t == "中国"));
    // 重新学习（record）清墓碑，候选恢复
    assert!(user.record(&zhong_guo, "中国", 3) >= 1);
    assert!(!user.is_erased(&zhong_guo, "中国"), "重学应清除墓碑");
    let out = s_re.user_changed();
    assert!(
        texts(&out).iter().any(|t| *t == "中国"),
        "重学后应恢复候选：{:?}",
        texts(&out)
    );
    // 新会话同样恢复
    let mut s_re2 = new_session(&ws, Some(user));
    let out = feed(&mut s_re2, "zhongguo");
    assert!(
        texts(&out).iter().any(|t| *t == "中国"),
        "新会话应看到恢复后的候选：{:?}",
        texts(&out)
    );

    let _ = fs::remove_dir_all(&root);
}

fn report_path_eq(a: &Path, b: &Path) -> bool {
    fs::read(a).ok() == fs::read(b).ok()
}

#[test]
fn migrate_error_sources_are_structured_and_nonfatal() {
    let root = test_root("errors");
    let legacy = root.join("legacy");
    fs::create_dir_all(&legacy).expect("创建旧数据目录失败");

    // 非 UTF-8：userfreq.tsv
    fs::write(legacy.join("userfreq.tsv"), [0xffu8, 0xfe, b'a', b'\t', b'1']).unwrap();
    // 全部坏行：phrases.tsv（缺 TAB + 非法代码）
    write(&legacy.join("phrases.tsv"), "no-tab\nbad!\tx\n");
    // 空文件：pinned.tsv
    write(&legacy.join("pinned.tsv"), "");
    // 超大文件（> 16 MiB，用稀疏长度即可触发 file-too-large，不实际写入）：custom_words.tsv
    {
        let f = fs::File::create(legacy.join("custom_words.tsv")).unwrap();
        f.set_len(16 * 1024 * 1024 + 1).unwrap();
    }
    // suppressed.tsv / learned_words.tsv 缺失
    // 本地 LevelDB userdb 目录：只提示 warning，不试图读取
    fs::create_dir_all(legacy.join("pinyin.userdb")).unwrap();

    let out_dir = root.join("out");
    let out = run(&[
        "migrate",
        "--legacy-user",
        legacy.to_str().unwrap(),
        "--legacy-syncdir",
        root.join("no-such-sync").to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--data",
        root.join("no-such-data").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(3), "有来源错误且无可迁移条目应返回 3");
    assert!(
        stdout(&out).starts_with("ERROR migrate errors=3 out="),
        "stdout: {:?}",
        stdout(&out)
    );
    assert!(
        stderr(&out).contains("engine-compiler: file-too-large:"),
        "stderr 应给出首个错误码（按来源顺序 custom_words 的 file-too-large）：{:?}",
        stderr(&out)
    );
    assert!(!out_dir.join("user.tsv").exists(), "error 时不得产出 user.tsv");

    let report = fs::read_to_string(out_dir.join("migrate-report.json")).expect("应写出报告");
    assert!(report.contains("\"status\": \"error\""));
    let outputs = outputs_slice(&report);
    assert!(outputs.contains("\"user_tsv\": null"), "error 时 outputs.user_tsv 应为 null");

    // 三个坏来源：userfreq（invalid-utf8）、phrases（no-valid-entries）、custom_words（file-too-large）
    let errors = slice(&report, "\"errors\": [", "\"warnings\":");
    assert!(errors.contains("\"code\": \"invalid-utf8\""), "errors: {errors}");
    assert!(errors.contains("\"code\": \"no-valid-entries\""), "errors: {errors}");
    assert!(errors.contains("\"code\": \"file-too-large\""), "errors: {errors}");

    let counts = counts_slice(&report);
    assert_eq!(field_int(counts, "imported"), 0);
    assert_eq!(field_int(counts, "sources_total"), 6);
    assert_eq!(field_int(counts, "sources_ok"), 0);
    assert_eq!(field_int(counts, "sources_empty"), 1, "空 pinned 应记 empty");
    assert_eq!(field_int(counts, "sources_missing"), 2, "两个缺失来源");
    assert_eq!(field_int(counts, "sources_error"), 3);

    let freq = &source_slices(&report, "userfreq")[0];
    assert!(freq.contains("\"status\": \"corrupt\""));
    assert!(freq.contains("\"code\": \"invalid-utf8\""));
    let phrases = &source_slices(&report, "phrases")[0];
    assert!(phrases.contains("\"status\": \"corrupt\""));
    assert!(phrases.contains("\"code\": \"no-valid-entries\""));
    assert_eq!(field_int(phrases, "parsed"), 2);
    assert_eq!(field_int(phrases, "bad"), 2);
    let custom = &source_slices(&report, "custom_words")[0];
    assert!(custom.contains("\"status\": \"too_large\""));
    assert!(custom.contains("\"code\": \"file-too-large\""));
    let pinned = &source_slices(&report, "pinned")[0];
    assert!(pinned.contains("\"status\": \"empty\""));
    let learned = &source_slices(&report, "learned_words")[0];
    assert!(learned.contains("\"status\": \"missing\""));
    let suppressed = &source_slices(&report, "suppressed")[0];
    assert!(suppressed.contains("\"status\": \"missing\""));

    // 警告：本地 userdb 目录跳过、显式 syncdir 缺失、词典索引不可用
    let warnings = &report[report.find("\"warnings\": [").unwrap()..];
    assert!(warnings.contains("\"code\": \"local-userdb-skipped\""), "warnings: {warnings}");
    assert!(warnings.contains("\"code\": \"sync-dir-missing\""), "warnings: {warnings}");
    assert!(warnings.contains("\"code\": \"data-lex-unavailable\""), "warnings: {warnings}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migrate_empty_input_is_structured_with_exit_2() {
    let root = test_root("empty");
    let empty = root.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let out_dir = root.join("out");
    let out = run(&[
        "migrate",
        "--legacy-user",
        empty.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2), "空输入应返回退出码 2");
    assert!(
        stdout(&out).starts_with("EMPTY migrate out="),
        "stdout: {:?}",
        stdout(&out)
    );
    assert!(stderr(&out).contains("empty-input"), "stderr: {:?}", stderr(&out));
    assert!(!out_dir.join("user.tsv").exists());

    let report = fs::read_to_string(out_dir.join("migrate-report.json")).expect("应写出报告");
    assert!(report.contains("\"status\": \"empty\""));
    assert!(report.contains("\"code\": \"empty-input\""));
    let counts = counts_slice(&report);
    assert_eq!(field_int(counts, "imported"), 0);
    assert_eq!(field_int(counts, "sources_missing"), 6);
    let outputs = outputs_slice(&report);
    assert!(outputs.contains("\"user_tsv\": null"));
    assert!(report.contains("\"self_check\": null"), "无条目时 self_check 为 null");

    // 只有注释/空行的文件：每个来源 empty，仍整体 empty
    let only_comments = root.join("only-comments");
    write(&only_comments.join("pinned.tsv"), "# comment\n\n");
    write(&only_comments.join("phrases.tsv"), "\n# only\n");
    let out_dir2 = root.join("out2");
    let out = run(&[
        "migrate",
        "--legacy-user",
        only_comments.to_str().unwrap(),
        "--out",
        out_dir2.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2));
    let report2 = fs::read_to_string(out_dir2.join("migrate-report.json")).unwrap();
    let counts2 = counts_slice(&report2);
    assert_eq!(field_int(counts2, "sources_empty"), 2);
    assert_eq!(field_int(counts2, "sources_missing"), 4);
    assert_eq!(field_int(counts2, "sources_error"), 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migrate_rejects_missing_or_invalid_args() {
    let root = test_root("args");
    let data_root = root.join("data");
    fs::create_dir_all(&data_root).unwrap();

    // 缺 --out
    let out = run(&["migrate", "--legacy-user", data_root.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("--out"), "stderr: {}", stderr(&out));

    // 缺 --legacy-user
    let out = run(&["migrate", "--out", root.join("o").to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("--legacy-user"), "stderr: {}", stderr(&out));

    // --legacy-user 不存在
    let out = run(&[
        "migrate",
        "--legacy-user",
        root.join("nope").to_str().unwrap(),
        "--out",
        root.join("o").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("legacy-user-dir-missing"), "stderr: {}", stderr(&out));

    // --out 是已存在文件
    let file = root.join("file-not-dir");
    write(&file, "x");
    let out = run(&[
        "migrate",
        "--legacy-user",
        data_root.to_str().unwrap(),
        "--out",
        file.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("out-not-dir"), "stderr: {}", stderr(&out));

    // 未知子命令
    let out = run(&["migrate-bogus"]);
    assert_eq!(out.status.code(), Some(1));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migrate_phrases_cap_500_and_max_text_1000() {
    let root = test_root("phrases-cap");
    let legacy = root.join("legacy");
    fs::create_dir_all(&legacy).unwrap();
    let mut phrases = String::new();
    for i in 0..505 {
        phrases.push_str(&format!("p{i}\t短语{i}\n"));
    }
    // 恰好 1000 字符的正文应接受（不被截断），排在最后（最新）
    let big = "字".repeat(1000);
    phrases.push_str(&format!("big\t{big}\n"));
    write(&legacy.join("phrases.tsv"), &phrases);

    let out_dir = root.join("out");
    let out = run(&[
        "migrate",
        "--legacy-user",
        legacy.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_ok(&out, "migrate(phrases-cap)");
    assert!(stdout(&out).contains("phrases=500"));

    let report = fs::read_to_string(out_dir.join("migrate-report.json")).unwrap();
    let counts = counts_slice(&report);
    assert_eq!(field_int(counts, "phrases"), 500);
    assert_eq!(field_int(counts, "imported"), 500);
    assert_eq!(field_int(counts, "skipped"), 6, "超 500 条应丢最旧 6 条并计 skipped");
    let src = &source_slices(&report, "phrases")[0];
    assert_eq!(field_int(src, "parsed"), 506);
    assert_eq!(field_int(src, "imported"), 500);
    assert_eq!(field_int(src, "bad"), 0);
    assert_eq!(field_int(src, "skipped"), 6);
    assert_eq!(field_int(src, "over_limit"), 6);

    let tsv = fs::read_to_string(out_dir.join("user.tsv")).unwrap();
    for i in 0..6 {
        assert!(
            !tsv.contains(&format!("\tp{i}\t")),
            "最旧的 p{i} 应被丢弃"
        );
    }
    for i in [6usize, 7, 250, 504] {
        assert!(
            tsv.contains(&format!("phrase\t短语{i}\tp{i}\t0\n")),
            "p{i} 应保留"
        );
    }
    let overlays = UserOverlay::new();
    let rep = overlays.import_tsv(&tsv).expect("导入失败");
    assert_eq!(rep.phrases, 500);
    assert_eq!(rep.skipped, 0);
    let big_body = overlays.phrases_for("big");
    assert_eq!(big_body.len(), 1);
    assert_eq!(big_body[0].chars().count(), 1000, "1000 字正文应原样保留");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migrate_bad_lines_listing_is_truncated_at_200() {
    let root = test_root("badlines");
    let legacy = root.join("legacy");
    fs::create_dir_all(&legacy).unwrap();
    let mut text = String::new();
    for _ in 0..205 {
        text.push_str("bad line without tab\n");
    }
    text.push_str("ok\t正文\n");
    write(&legacy.join("phrases.tsv"), &text);

    let out_dir = root.join("out");
    let out = run(&[
        "migrate",
        "--legacy-user",
        legacy.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_ok(&out, "migrate(badlines)");
    let report = fs::read_to_string(out_dir.join("migrate-report.json")).unwrap();
    let src = &source_slices(&report, "phrases")[0];
    assert_eq!(field_int(src, "parsed"), 206);
    assert_eq!(field_int(src, "imported"), 1);
    assert_eq!(field_int(src, "bad"), 205);
    assert!(
        src.contains("\"bad_lines_truncated\": true"),
        "超过 200 条坏行应标记截断"
    );
    let listed = src.matches("\"line\": ").count();
    assert_eq!(listed, 200, "bad_lines 明细最多列出 200 条，实际 {listed}");
    assert_eq!(field_int(counts_slice(&report), "bad_lines"), 205);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migrate_userfreq_single_char_is_demoted_weak() {
    let root = test_root("freq-single");
    let legacy = root.join("legacy");
    copy_dir(&fixtures_dir(), &legacy);
    let data_src = legacy.join("dict_source");
    let data = root.join("data");
    let build = run(&[
        "build",
        "--source",
        data_src.to_str().unwrap(),
        "--out",
        data.to_str().unwrap(),
    ]);
    assert_ok(&build, "build(dict_source)");
    let ws = Workspace::open(&data).expect("打开编译产物失败");

    // 默认（无用户层）输入 xin 的词典首位与一个非首位单字候选。
    let base_first;
    let second;
    {
        let mut s0 = new_session(&ws, None);
        let out = feed(&mut s0, "xin");
        base_first = out.page[0].text.clone();
        second = out
            .page
            .iter()
            .find(|c| c.text.chars().count() == 1 && c.text != base_first)
            .map(|c| c.text.clone())
            .expect("xin 候选里应有非首位的单字");
    }
    // 旧 userfreq.tsv：单字给 800 次（降权后 1 + (800-1)/16 = 50），另加一个多字词保持正常导入。
    write(
        &legacy.join("userfreq.tsv"),
        &format!("{second}\t800\n上海\t12\n"),
    );

    let out1 = root.join("out1");
    let r1 = run(&[
        "migrate",
        "--legacy-user",
        legacy.to_str().unwrap(),
        "--out",
        out1.to_str().unwrap(),
        "--data",
        data.to_str().unwrap(),
    ]);
    assert_ok(&r1, "migrate(single)");
    let report = fs::read_to_string(out1.join("migrate-report.json")).unwrap();
    let freq = &source_slices(&report, "userfreq")[0];
    assert_eq!(field_int(freq, "single_char_words"), 1, "{freq}");
    assert_eq!(field_int(freq, "single_char_demoted"), 1, "{freq}");
    let ts = fs::read_to_string(out1.join("user.tsv")).unwrap();
    let weak_line = ts
        .lines()
        .find(|l| l.starts_with(&format!("word\t{second}\t")))
        .unwrap_or_else(|| panic!("user.tsv 缺少弱单字行：{ts}"));
    let cols: Vec<&str> = weak_line.split('\t').collect();
    assert_eq!(cols.len(), 7, "弱记录应带 7 列（含 weak 标记）：{weak_line}");
    assert_eq!(cols[3], "50", "单字计数降权 16 倍：{weak_line}");
    assert_eq!(cols[6], "1", "第 7 列 weak=1：{weak_line}");
    // 非单字行保持 4 列普通 word 行
    assert!(
        ts.lines().any(|l| l == "word\t上海\tshang hai\t12"),
        "多字词应正常导入：{ts}"
    );

    // 导入引擎后：弱单字不压过词典默认首位。
    let user = UserOverlay::new();
    let rep = user.import_tsv(&ts).expect("导入 user.tsv 失败");
    assert!(rep.words >= 2, "至少导入单字+多字两行：{rep:?}");
    let mut sw = new_session(&ws, Some(user));
    let out = feed(&mut sw, "xin");
    assert_eq!(
        out.page[0].text,
        base_first,
        "弱单字不应压过词典默认首位（second={second}）：{:?}",
        texts(&out)
    );
    let _ = fs::remove_dir_all(&root);
}
