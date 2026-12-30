//! 引擎契约与不变量集成测试（acceptance.md §6、api-v0 §8）。
//!
//! 需要编译产物目录：设置环境变量 `ZIME_ENGINE_DATA` 指向 `engine-compiler build` 的产物目录；
//! 未设置时各数据相关测试打印提示并跳过（离线构建/无数据目录也可跑通单测）。

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use engine_core::rank::cmp_candidates;
use engine_core::types::{
    CandidateKind, CandidateSource, CivilTime, CodecKind, CommitOrigin, Effect, Event,
    ExternalContext, FuzzyMask, MoveUnit, OptionChange, PunctContext, SchemaId, SessionOptions,
    Span, StepOutput,
};
use engine_core::{syllable_id, PhraseError, Session, UserClear, UserOverlay, Workspace};

fn data_dir() -> Option<PathBuf> {
    match std::env::var("ZIME_ENGINE_DATA") {
        Ok(p) if !p.trim().is_empty() => Some(PathBuf::from(p)),
        _ => None,
    }
}

fn open_ws() -> Option<Workspace> {
    let Some(dir) = data_dir() else {
        eprintln!("跳过：未设置 ZIME_ENGINE_DATA（需要 engine-compiler build 产物目录）");
        return None;
    };
    Some(Workspace::open(&dir).expect("打开编译产物失败"))
}

fn feed(session: &mut Session, text: &str) -> StepOutput {
    let mut last = StepOutput::idle();
    for ch in text.chars() {
        last = session.step(Event::Text(Arc::from(ch.to_string().as_str())));
    }
    last
}

fn texts(out: &StepOutput) -> Vec<&str> {
    out.page.iter().map(|c| c.text.as_str()).collect()
}

fn commits(out: &StepOutput) -> Vec<(&str, CommitOrigin)> {
    out.effects
        .iter()
        .filter_map(|e| match e {
            Effect::Commit { text, origin } => Some((text.as_str(), *origin)),
            _ => None,
        })
        .collect()
}

fn persist_count(out: &StepOutput) -> usize {
    out.effects
        .iter()
        .filter(|e| matches!(e, Effect::Persist(_)))
        .count()
}

fn new_session(ws: &Workspace, page_size: u16) -> Session {
    let mut opts = SessionOptions::default();
    opts.page_size = page_size;
    Session::new(ws, SchemaId::new("pinyin.full"), opts, None).unwrap()
}

/// 在当前组字会话中逐页找到目标候选并选中；`single` 为真时要求词典单字且 span 为 0..1。
fn select_in(session: &mut Session, out: &mut StepOutput, target: &str, single: bool) -> StepOutput {
    loop {
        let off = out.page.iter().position(|c| {
            c.text == target
                && (!single
                    || (c.kind == CandidateKind::SingleChar
                        && c.source == CandidateSource::Dictionary
                        && c.span.start == 0
                        && c.span.end == 1))
        });
        if let Some(i) = off {
            return session.step(Event::Select { index: i as u16 });
        }
        assert!(out.page_info.has_next, "未找到候选 {target:?}");
        let next_index = out.page_info.index + 1;
        *out = session.step(Event::Page { delta: 1 });
        assert_eq!(out.page_info.index, next_index);
    }
}

fn select_from(ws: &Workspace, raw: &str, page_size: u16, target: &str, single: bool) -> StepOutput {
    let mut s = new_session(ws, page_size);
    let mut out = feed(&mut s, raw);
    select_in(&mut s, &mut out, target, single)
}

#[test]
fn workspace_metadata() {
    let Some(ws) = open_ws() else { return };
    let dv = ws.data_version();
    assert!(dv.format >= 1);
    assert!(dv.hash.iter().any(|&b| b != 0));
    let schemas = ws.schemas();
    assert!(
        schemas.iter().any(|s| s.id.as_str() == "pinyin.full"),
        "应包含 pinyin.full 方案"
    );
    assert!(ws.schema(&SchemaId::new("not.exist")).is_err());
}

#[test]
fn page_invariants_and_order() {
    let Some(ws) = open_ws() else { return };
    let mut opts = SessionOptions::default();
    opts.page_size = 3;
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts, None).unwrap();
    let out = feed(&mut s, "nihao");
    assert_eq!(texts(&out), vec!["你好", "拟好", "你"]);
    assert_eq!(out.page_info.index, 0);
    assert!(!out.page_info.has_prev && out.page_info.has_next);
    assert!(out.page.len() <= opts.page_size as usize);
    assert!((out.selected as usize) < out.page.len());
    assert!(out.error.is_none());
    for w in out.page.windows(2) {
        assert_eq!(cmp_candidates(&w[0], &w[1]), std::cmp::Ordering::Less);
    }
    for c in &out.page {
        assert_eq!(c.span.start, 0);
        assert!(c.span.end > 0);
        assert!(c.span.end <= 2, "span 不得超过规范音节数 2");
    }
    // 翻页后仍有同一不变量；越界翻页被裁剪，不报错。
    // P2 C8 起多音节输入的首音节单字全量进流（nihao 35 项：词 + ni 全量单字 + 整句），
    // page=3 共 12 页，末页 2 项为词典最冷门字。
    let mut cur = out;
    for _ in 0..20 {
        cur = s.step(Event::Page { delta: 1 });
        assert!(cur.page.len() <= 3);
        assert!(cur.error.is_none());
        for w in cur.page.windows(2) {
            assert_eq!(cmp_candidates(&w[0], &w[1]), std::cmp::Ordering::Less);
        }
    }
    assert!(!cur.page_info.has_next);
    assert_eq!(texts(&cur), vec!["𫐐", "𫠜"]);
    let back = s.step(Event::Page { delta: -99 });
    assert_eq!(back.page_info.index, 0);
    assert_eq!(texts(&back), vec!["你好", "拟好", "你"]);
}

#[test]
fn select_out_of_range_is_noop() {
    let Some(ws) = open_ws() else { return };
    let mut opts = SessionOptions::default();
    opts.page_size = 3;
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts, None).unwrap();
    let before = feed(&mut s, "nihao");
    let after = s.step(Event::Select { index: 99 });
    assert!(after.effects.is_empty());
    assert_eq!(texts(&after), texts(&before));
    assert_eq!(after.selected, before.selected);
    assert_eq!(after.preedit.as_ref().unwrap().raw, "nihao");
    assert!(after.error.is_none());
}

#[test]
fn partial_commit_and_drain() {
    let Some(ws) = open_ws() else { return };
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions::default(),
        None,
    )
    .unwrap();
    feed(&mut s, "nihao");
    let out = s.step(Event::Select { index: 2 });
    assert_eq!(commits(&out), vec![("你", CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&out), 1);
    assert_eq!(out.preedit.as_ref().unwrap().raw, "hao");
    assert_eq!(texts(&out), vec!["好", "号", "毫", "豪", "浩", "耗", "昊"]);
    let end = s.step(Event::Commit);
    assert_eq!(commits(&end), vec![("好", CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&end), 1);
    assert!(end.preedit.is_none());
    assert!(end.page.is_empty());
    assert!(!s.is_composing());

    // 长句：不断选当前页首项直至清空，每次有进展，拼接结果不丢不重
    let mut s2 = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions::default(),
        None,
    )
    .unwrap();
    feed(&mut s2, "tashiwodepengyou");
    let mut committed = String::new();
    let mut steps = 0usize;
    let mut prev_raw = String::from("tashiwodepengyou");
    loop {
        let out = s2.step(Event::Commit);
        for (t, origin) in commits(&out) {
            assert_eq!(origin, CommitOrigin::Candidate);
            committed.push_str(t);
        }
        steps += 1;
        match &out.preedit {
            None => {
                assert!(out.page.is_empty());
                break;
            }
            Some(p) => {
                assert!(p.raw.len() < prev_raw.len(), "部分提交必须使剩余输入变短");
                prev_raw = p.raw.clone();
            }
        }
        assert!(steps < 8, "反复确认应在有限步内清空输入");
    }
    assert!(!committed.is_empty());
    assert_eq!(steps, 1, "整句候选应一次提交（他是我的朋友）");
    assert_eq!(committed, "他是我的朋友");
    assert!(!s2.is_composing());
}

#[test]
fn rare_chars_and_homophones_reachable() {
    let Some(ws) = open_ws() else { return };

    // 单音节 `yi`：8105 字表同音字最多的音节；旧上限 64 时尾部生僻字不可达，
    // C8 起 `DIRECT_SINGLE_SYLLABLE=160`，全部词典单字（140）进流并可翻页选到。
    let mut s = new_session(&ws, 7);
    let mut cur = feed(&mut s, "yi");
    let mut singles: Vec<String> = Vec::new();
    let mut total = 0usize;
    let mut pages = 0usize;
    loop {
        total += cur.page.len();
        pages += 1;
        for c in &cur.page {
            if c.kind == CandidateKind::SingleChar && c.source == CandidateSource::Dictionary {
                assert_eq!(
                    (c.span.start, c.span.end),
                    (0, 1),
                    "yi 单字 span 应为 0..1"
                );
                singles.push(c.text.clone());
            }
        }
        if !cur.page_info.has_next {
            break;
        }
        let next = s.step(Event::Page { delta: 1 });
        assert!(next.page_info.index > cur.page_info.index);
        cur = next;
    }
    assert!(pages > 10, "yi 应跨多页（实际 {pages} 页）");
    assert!(total > 64, "yi 流应突破旧 64 上限（实际 {total}）");
    assert!(
        singles.len() >= 140,
        "yi 词典单字应 ≥140（实际 {}）",
        singles.len()
    );
    for rare in ["𫄷", "𫖮", "𬬩", "𬺈"] {
        assert!(
            singles.iter().any(|t| t == rare),
            "yi 流应含扩展区生僻字 {rare}"
        );
    }
    // 流内最后一个词典单字可选中（英文前缀补全等排在中文之后，末页未必是单字页）：
    // 提交正确、产生学习，且组字结束
    let mut s_end = new_session(&ws, 7);
    let mut out = feed(&mut s_end, "yi");
    let mut last_dict: Option<(u32, String)> = None;
    loop {
        if let Some(i) = out
            .page
            .iter()
            .rposition(|c| c.kind == CandidateKind::SingleChar && c.source == CandidateSource::Dictionary)
        {
            last_dict = Some((out.page_info.index, out.page[i].text.clone()));
        }
        if !out.page_info.has_next {
            break;
        }
        out = s_end.step(Event::Page { delta: 1 });
    }
    let (last_page, expected) = last_dict.expect("yi 流应含词典单字");
    while out.page_info.index > last_page {
        out = s_end.step(Event::Page { delta: -1 });
    }
    let i = out
        .page
        .iter()
        .rposition(|c| {
            c.text == expected
                && c.kind == CandidateKind::SingleChar
                && c.source == CandidateSource::Dictionary
        })
        .expect("应回到末个词典单字所在页");
    let sel = s_end.step(Event::Select { index: i as u16 });
    assert_eq!(commits(&sel), vec![(expected.as_str(), CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&sel), 1);
    assert!(sel.preedit.is_none());

    // 多音节 `yuhan`：首音节 yu 的全部 117 个单字以 span 0..1 进流（与整词 御寒 同列），
    // 选中首音节单字「遇」后消耗首音节，剩余 raw=han 递归成下一音节流。
    let mut s = new_session(&ws, 7);
    let mut cur = feed(&mut s, "yuhan");
    let mut first_singles = Vec::new();
    let mut has_word = false;
    loop {
        for c in &cur.page {
            if c.text == "御寒"
                && c.kind == CandidateKind::Word
                && (c.span.start, c.span.end) == (0, 2)
            {
                has_word = true;
            }
            if c.kind == CandidateKind::SingleChar
                && c.source == CandidateSource::Dictionary
                && (c.span.start, c.span.end) == (0, 1)
            {
                first_singles.push(c.text.clone());
            }
        }
        if !cur.page_info.has_next {
            break;
        }
        let next = s.step(Event::Page { delta: 1 });
        assert!(next.page_info.index > cur.page_info.index);
        cur = next;
    }
    assert!(has_word, "yuhan 应含整词 御寒");
    assert_eq!(
        first_singles.len(),
        117,
        "yuhan 首音节应列出 yu 全部 117 个单字"
    );
    assert!(first_singles.iter().any(|t| t == "鹬"));
    assert!(first_singles.iter().any(|t| t == "𫚪"));

    let mut s = new_session(&ws, 7);
    let mut cur = feed(&mut s, "yuhan");
    let out = select_in(&mut s, &mut cur, "遇", true);
    assert_eq!(commits(&out), vec![("遇", CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&out), 1);
    assert_eq!(out.preedit.as_ref().expect("部分提交后仍组字").raw, "han");
    assert_eq!(texts(&out)[0], "汉");

    // `'` 强制音节分隔：su'an 首音节 su 的单字全量进流（觫 可达），
    // 选中后剩余 raw 为前导 `'` + an，继续可选到 an 的生僻字「揞」。
    let mut s = new_session(&ws, 7);
    let mut cur = feed(&mut s, "su'an");
    let out = select_in(&mut s, &mut cur, "觫", true);
    assert_eq!(commits(&out), vec![("觫", CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&out), 1);
    assert_eq!(
        out.preedit.as_ref().expect("仍有剩余输入").raw,
        "'an",
        "选中首音节后前导分隔符留在剩余 raw 中"
    );
    assert_eq!(texts(&out)[0], "按");
    let mut cur = out;
    let end = select_in(&mut s, &mut cur, "揞", true);
    assert_eq!(commits(&end), vec![("揞", CommitOrigin::Candidate)]);
    assert!(end.preedit.is_none());
    assert!(!s.is_composing());

    // 精确符号码与 8105 单字同文本（si → 亖）：符号候选在流首，提交文本正确但不学习。
    let out = select_from(&ws, "si", 7, "亖", false);
    assert_eq!(commits(&out), vec![("亖", CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&out), 0, "符号来源候选不产生 Persist");
    assert!(out.preedit.is_none());
}

#[test]
fn lue_nue_input_alias_and_ext_rare_chars() {
    let Some(ws) = open_ws() else { return };
    let all = |ws: &Workspace, raw: &str| -> Vec<String> {
        let mut s = new_session(ws, 7);
        let mut cur = feed(&mut s, raw);
        let mut out = Vec::new();
        loop {
            out.extend(texts(&cur).into_iter().map(|t| t.to_string()));
            if !cur.page_info.has_next {
                break;
            }
            cur = s.step(Event::Page { delta: 1 });
        }
        out
    };

    // lue/nue 是 lve/nve 的输入别名（P3 真机修复：用户打 lue 打不出「略」）：
    // 规范 id 与词库键不变；`lue` 仍保留 `lu+e` 切分（路饿等）作为备选，但首项是单音节 lve 的最高分字。
    let lue = all(&ws, "lue");
    assert_eq!(lue[0], "略", "lue 首项应为 略: {:?}", &lue[..lue.len().min(10)]);
    assert!(lue.iter().any(|t| t == "掠"), "lue 应出 掠");
    let lve = all(&ws, "lve");
    assert!(lve.iter().any(|t| t == "略") && lve.iter().any(|t| t == "掠"));
    let nue = all(&ws, "nue");
    assert_eq!(nue[0], "虐", "nue 首项应为 虐: {:?}", &nue[..nue.len().min(10)]);
    assert!(nue.iter().any(|t| t == "疟"), "nue 应出 疟");
    let nve = all(&ws, "nve");
    assert!(nve.iter().any(|t| t == "虐") && nve.iter().any(|t| t == "疟"));
    // 多音节写法同样生效
    let lueguo = all(&ws, "lueguo");
    assert!(lueguo.iter().any(|t| t == "略过"), "lueguo 应出 略过: {:?}", &lueguo[..lueguo.len().min(10)]);
    let nuedai = all(&ws, "nuedai");
    assert!(nuedai.iter().any(|t| t == "虐待"), "nuedai 应出 虐待: {:?}", &nuedai[..nuedai.len().min(10)]);
    // `'` 强制分隔优先：lu'e 仍是 lu+e，不得被别名并成 lve
    let lue_sep = all(&ws, "lu'e");
    assert!(lue_sep.iter().any(|t| t == "路"), "lu'e 应仍含 lu 的单字 路: {:?}", &lue_sep[..lue_sep.len().min(10)]);
    assert!(!lue_sep.iter().any(|t| t == "略" || t == "掠夺"), "lu'e 不应得到 略/掠夺");

    // 非基本区生僻字（扩展 A/B/G）在对应音节流中可达（引擎侧全量覆盖，宿主不再拦截）
    let cei = all(&ws, "cei");
    assert!(cei.iter().any(|t| t == "𤭢"), "cei 应出 𤭢: {cei:?}");
    let baba = all(&ws, "baba");
    assert!(baba.iter().any(|t| t == "㞎㞎"), "baba 应出 㞎㞎: {:?}", &baba[..baba.len().min(12)]);
    assert!(baba.iter().any(|t| t == "㞎"), "baba 应出单字 㞎");
    let biang = all(&ws, "biang");
    assert!(biang.iter().any(|t| t == "𰻝"), "biang 应出 𰻝: {biang:?}");
}

#[test]
fn cancel_and_raw_commit() {
    let Some(ws) = open_ws() else { return };
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions::default(),
        None,
    )
    .unwrap();
    feed(&mut s, "nihao");
    let out = s.step(Event::Cancel);
    assert!(out.effects.is_empty(), "Cancel 不产生 Commit/Persist");
    assert!(out.preedit.is_none());
    assert!(!s.is_composing());

    // 空输入时所有非 Text 事件为 Noop
    for ev in [
        Event::Backspace,
        Event::DeleteForward,
        Event::Commit,
        Event::CommitRaw,
        Event::Cancel,
        Event::Select { index: 0 },
        Event::Page { delta: 2 },
        Event::MoveCursor {
            delta: -1,
            unit: MoveUnit::ByChar,
        },
    ] {
        let o = s.step(ev);
        assert!(o.effects.is_empty());
        assert!(o.preedit.is_none());
        assert!(o.page.is_empty());
    }

    // 大写输入原样提交（归一化为规范小写 raw），不触发学习
    feed(&mut s, "NiHao");
    let raw = s.step(Event::CommitRaw);
    assert_eq!(commits(&raw), vec![("nihao", CommitOrigin::Raw)]);
    assert_eq!(persist_count(&raw), 0);
    assert!(raw.preedit.is_none());

    // 非字母字符返回 Beep 且不改变状态
    feed(&mut s, "ni");
    let beep = s.step(Event::Text(Arc::from("1")));
    assert!(matches!(beep.effects.as_slice(), [Effect::Beep]));
    assert_eq!(beep.preedit.as_ref().unwrap().raw, "ni");
}

#[test]
fn cursor_and_editing() {
    let Some(ws) = open_ws() else { return };
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions::default(),
        None,
    )
    .unwrap();
    feed(&mut s, "nihao");
    let moved = s.step(Event::MoveCursor {
        delta: -1,
        unit: MoveUnit::BySyllable,
    });
    assert_eq!(moved.preedit.as_ref().unwrap().cursor, 2);
    assert_eq!(moved.preedit.as_ref().unwrap().raw, "nihao");
    let moved = s.step(Event::MoveCursor {
        delta: -1,
        unit: MoveUnit::ByChar,
    });
    assert_eq!(moved.preedit.as_ref().unwrap().cursor, 1);
    let typed = s.step(Event::Text(Arc::from("x")));
    assert_eq!(typed.preedit.as_ref().unwrap().raw, "nxihao");
    assert_eq!(typed.preedit.as_ref().unwrap().cursor, 2);
    let del = s.step(Event::DeleteForward);
    assert_eq!(del.preedit.as_ref().unwrap().raw, "nxhao");
    assert_eq!(del.preedit.as_ref().unwrap().cursor, 2);
    let bs = s.step(Event::Backspace);
    assert_eq!(bs.preedit.as_ref().unwrap().raw, "nhao");
    assert_eq!(bs.preedit.as_ref().unwrap().cursor, 1);
}

#[test]
fn option_hot_update_keeps_composition() {
    let Some(ws) = open_ws() else { return };
    let mut opts = SessionOptions::default();
    opts.page_size = 7;
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts, None).unwrap();
    let out = feed(&mut s, "nihao");
    assert_eq!(out.page.len(), 7);
    let o = s.set_option(OptionChange::PageSize(3));
    assert_eq!(o.page.len(), 3);
    assert_eq!(texts(&o), vec!["你好", "拟好", "你"]);
    assert_eq!(o.preedit.as_ref().unwrap().raw, "nihao");
    assert_eq!(o.page_info.index, 0);
    assert_eq!(s.options().page_size, 3);
    let o = s.set_option(OptionChange::Fuzzy(FuzzyMask::parse("zh-z,ch-c").unwrap()));
    assert_eq!(o.preedit.as_ref().unwrap().raw, "nihao");
    assert_eq!(texts(&o), vec!["你好", "拟好", "你"]);
    let o = s.set_option(OptionChange::Traditional(true));
    assert_eq!(o.preedit.as_ref().unwrap().raw, "nihao");
    let o = s.set_option(OptionChange::Traditional(false));
    assert_eq!(o.preedit.as_ref().unwrap().raw, "nihao");
    // 非法每页数：返回 error 且不改变选项
    let bad = s.set_option(OptionChange::PageSize(0));
    assert!(bad.error.is_some());
    assert_eq!(s.options().page_size, 3);
    assert!(s.is_composing());
}

#[test]
fn learn_privacy_and_immediate_effect() {
    let Some(ws) = open_ws() else { return };
    let user = UserOverlay::new();
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions::default(),
        Some(user.clone()),
    )
    .unwrap();
    feed(&mut s, "nihao");
    let out = s.step(Event::Select { index: 1 }); // 拟好
    assert_eq!(commits(&out), vec![("拟好", CommitOrigin::Candidate)]);
    let mut found_batch = false;
    for e in &out.effects {
        if let Effect::Persist(batch) = e {
            found_batch = true;
            assert_eq!(batch.entries().len(), 1);
            let entry = &batch.entries()[0];
            assert_eq!(entry.text, "拟好");
            assert_eq!(entry.syllables.len(), 2, "只记录已选词的音节码");
            assert!(entry.weight >= 1);
            // 隐私：LearnBatch 只含已选词与码/权重，不含未提交原文
            let dbg = format!("{batch:?}");
            assert!(!dbg.contains("nihao"), "LearnBatch 不得含未提交原文");
        }
    }
    assert!(found_batch, "选词应产生 Persist 学习批次");
    assert_eq!(user.count_of_text("拟好"), 1);
    // 同一用户层下（共享覆盖层）下一会话：已学词立即排在最前
    let mut s2 = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions::default(),
        Some(user.clone()),
    )
    .unwrap();
    let out2 = feed(&mut s2, "nihao");
    assert_eq!(out2.page[0].text, "拟好");
    assert_eq!(out2.page[0].source, CandidateSource::UserLearned);
    // 已学词再次选择后次数累加，且立即作用于当前会话
    let out3 = s2.step(Event::Commit);
    assert_eq!(commits(&out3), vec![("拟好", CommitOrigin::Candidate)]);
    assert_eq!(user.count_of_text("拟好"), 2);
    // learn=0：选词不产生 Persist
    let mut opts = SessionOptions::default();
    opts.learn = false;
    let mut s3 = Session::new(&ws, SchemaId::new("pinyin.full"), opts, None).unwrap();
    feed(&mut s3, "nihao");
    let out = s3.step(Event::Select { index: 0 });
    assert_eq!(commits(&out), vec![("你好", CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&out), 0);
}

fn run_sequence(ws: &Workspace) -> Vec<StepOutput> {
    let mut opts = SessionOptions::default();
    opts.page_size = 5;
    let mut s = Session::new(ws, SchemaId::new("pinyin.full"), opts, None).unwrap();
    let mut outs = Vec::new();
    for ch in "tashiwodepengyou".chars() {
        outs.push(s.step(Event::Text(Arc::from(ch.to_string().as_str()))));
    }
    outs.push(s.step(Event::Page { delta: 1 }));
    outs.push(s.step(Event::Select { index: 2 }));
    outs.push(s.step(Event::Backspace));
    outs.push(s.step(Event::Commit));
    outs
}

#[test]
fn determinism_replay_threads_cache() {
    let Some(dir) = data_dir() else {
        eprintln!("跳过：未设置 ZIME_ENGINE_DATA");
        return;
    };
    // 重放两次（冷/热 Workspace 各自打开）
    let ws1 = Workspace::open(&dir).unwrap();
    let a = run_sequence(&ws1);
    drop(ws1);
    let ws2 = Workspace::open(&dir).unwrap();
    let b = run_sequence(&ws2);
    assert_eq!(a, b, "独立两次重放必须逐位一致");

    // 双线程各跑一遍（共享 Workspace 句柄），结果与主线程一致
    let ws3 = Workspace::open(&dir).unwrap();
    let mut handles = Vec::new();
    for _ in 0..2 {
        let ws = ws3.clone();
        handles.push(thread::spawn(move || run_sequence(&ws)));
    }
    for h in handles {
        let r = h.join().expect("工作线程不应 panic");
        assert_eq!(a, r, "并发只读会话输出必须与单线程逐位一致");
    }
}

#[test]
fn double_pinyin_schemes() {
    let Some(ws) = open_ws() else { return };
    // (方案, 键串, 规范音节串, 是否应出现「双」)
    let cases = [
        ("pinyin.double.ziran", "ud", "shuang", true),
        ("pinyin.double.ms", "b;", "bing", false),
        ("pinyin.double.xiaohe", "ul", "shuang", true),
    ];
    for (schema, raw, canonical, expect_shuang) in cases {
        let mut s =
            Session::new(&ws, SchemaId::new(schema), SessionOptions::default(), None).unwrap();
        let out = feed(&mut s, raw);
        let pre = out.preedit.as_ref().expect("双拼组字应有预编辑");
        assert_eq!(pre.raw, raw);
        let displays: Vec<&str> = pre.segments.iter().map(|g| g.display.as_str()).collect();
        assert_eq!(displays, vec![canonical], "{schema} 预编辑默认应回显规范拼音");

        // 双拼解码后的候选与全拼同音节串同源（同一词库与排序）：首候选应与全拼首项一致。
        // 注意全拼可能另有其它切分路径（如 shu+ang），候选流会更多；双拼码 `ud` 唯一对应 shuang。
        let mut s_full = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            SessionOptions::default(),
            None,
        )
        .unwrap();
        let out_full = feed(&mut s_full, canonical);
        assert_eq!(
            texts(&out).first(),
            texts(&out_full).first(),
            "{schema} 首候选应与全拼首项一致"
        );
        assert!(!texts(&out).is_empty(), "{schema} 应有候选");
        if expect_shuang {
            assert!(texts(&out).contains(&"双"), "{schema} 应出现「双」");
        }

        // 显示原键串开关：不影响候选，只改预编辑展示
        let o = s.set_option(OptionChange::ShowRaw(true));
        let pre = o.preedit.as_ref().expect("切开关后仍在组字");
        let displays: Vec<&str> = pre.segments.iter().map(|g| g.display.as_str()).collect();
        assert_eq!(displays, vec![raw], "{schema} show_raw 应回显原键串");
        assert_eq!(texts(&o), texts(&out), "{schema} show_raw 不应改变候选");
        assert!(s.options().show_raw);
    }

    // 微软方案才接受 `;` 键；其它方案按键返回 Beep 且不改变组字
    let mut z = Session::new(
        &ws,
        SchemaId::new("pinyin.double.ziran"),
        SessionOptions::default(),
        None,
    )
    .unwrap();
    let out = z.step(Event::Text(";".into()));
    assert!(out.effects.iter().any(|e| matches!(e, Effect::Beep)));
    assert!(!z.is_composing());
}

#[test]
fn punct_rules() {
    let Some(ws) = open_ws() else { return };
    let sid = SchemaId::new("pinyin.full");
    let full = PunctContext { ascii_punct: false, full_shape: true };
    let half = PunctContext { ascii_punct: false, full_shape: false };
    let ascii = PunctContext { ascii_punct: true, full_shape: true };
    let p = |key: &str, ctx: &PunctContext| engine_core::punct(&ws, &sid, key, ctx);

    // 全角表实查：单候选 / 空格 / 多候选取首候选
    assert_eq!(p(",", &full).unwrap().text, "，");
    assert_eq!(p(" ", &full).unwrap().text, "\u{3000}");
    // 多候选取首候选；首候选若本身是成对左半（如《）则按成对规则补全
    let o = p("<", &full).unwrap();
    assert_eq!((o.text.as_str(), o.caret), ("《》", Some(1)));
    assert_eq!(p("$", &full).unwrap().text, "￥");
    assert_eq!(p("^", &full).unwrap().text, "……");

    // 成对符号：pair 输出左右两半、光标落 1
    let o = p("'", &full).unwrap();
    assert_eq!((o.text.as_str(), o.caret), ("‘’", Some(1)));
    let o = p("\"", &full).unwrap();
    assert_eq!((o.text.as_str(), o.caret), ("“”", Some(1)));
    // 首候选是成对左半单字符：自动补全右半
    let o = p("[", &full).unwrap();
    assert_eq!((o.text.as_str(), o.caret), ("「」", Some(1)));
    let o = p("{", &full).unwrap();
    assert_eq!((o.text.as_str(), o.caret), ("『』", Some(1)));
    let o = p("(", &full).unwrap();
    assert_eq!((o.text.as_str(), o.caret), ("（）", Some(1)));

    // 半角模式：表项照查、同样补全成对
    assert_eq!(p("$", &half).unwrap().text, "¥");
    assert_eq!(p("=", &half).unwrap().text, "=");
    let o = p("{", &half).unwrap();
    assert_eq!((o.text.as_str(), o.caret), ("「」", Some(1)));

    // 未命中：半角返回 None（宿主退 ASCII 原样）；全角按 to_fullwidth 兜底
    assert!(p("a", &half).is_none());
    assert_eq!(p("a", &full).unwrap().text, "ａ");
    assert_eq!(p("a", &full).unwrap().caret, None);

    // ascii_punct 原样返回，不查表
    let o = p(",", &ascii).unwrap();
    assert_eq!((o.text.as_str(), o.caret), (",", None));

    // 非法 key / 未知方案 → None
    assert!(p("ab", &full).is_none());
    assert!(p("", &full).is_none());
    assert!(engine_core::punct(&ws, &SchemaId::new("no.such"), ",", &full).is_none());
}

#[test]
fn date_rules() {
    let Some(ws) = open_ws() else { return };
    let ctx = ExternalContext {
        now: Some(engine_core::date::parse_datetime("2026-12-28T13:45:00").unwrap()),
        utc_offset_minutes: 480,
    };

    // 未注入时间：不产出日期候选（全拼下 rq 无合法切分，简拼可兜底普通词，但来源不得是日期规则）
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), SessionOptions::default(), None).unwrap();
    let out = feed(&mut s, "rq");
    assert!(
        out.page.iter().all(|c| c.source != CandidateSource::DateRule),
        "未注入时间不应产出日期候选：{:?}",
        texts(&out)
    );
    s.reset();

    // 注入时间后：各触发词精确文本（按固定格式顺序输出）
    let cases: [(&str, &[&str]); 7] = [
        (
            "rq",
            &[
                "2026-12-28",
                "2026/12/28",
                "2026.12.28",
                "20261228",
                "2026年12月28日",
                "2026年12月28日 星期一",
            ],
        ),
        (
            "sj",
            &[
                "13:45",
                "13:45:00",
                "下午 01:45",
                "01:45 PM",
                "下午 1:45",
                "1:45 PM",
            ],
        ),
        ("xq", &["星期一", "礼拜一", "周一"]),
        (
            "dt",
            &[
                "2026-12-28T13:45:00+08:00",
                "2026-12-28 13:45:00",
                "20261228134500",
            ],
        ),
        ("ts", &["1798436700"]),
        (
            "rqzh",
            &["二〇二六年十二月二十八日", "二零二六年十二月二十八日", "2026年12月28日"],
        ),
        ("rqen", &["28 December 2026", "December 28, 2026"]),
    ];
    for (raw, want) in cases {
        s.set_context(ctx);
        let out = feed(&mut s, raw);
        let got = texts(&out);
        let dates: Vec<&str> = out
            .page
            .iter()
            .filter(|c| c.source == CandidateSource::DateRule)
            .map(|c| c.text.as_str())
            .collect();
        assert_eq!(dates, want, "触发词 {raw} 的日期候选");
        let n = want.len();
        // 日期候选按表序占流首；其后只允许英文候选（无拼音切分时的前缀补全，如 ts→tsunami）
        assert!(got.len() >= n, "触发词 {raw} 流长度不足：{got:?}");
        assert_eq!(&got[..n], want, "触发词 {raw} 的日期候选应排在最前");
        assert!(
            out.page[n..]
                .iter()
                .all(|c| c.source == CandidateSource::EnglishLexicon),
            "触发词 {raw} 之后只应出现英文候选：{got:?}"
        );
        for c in &out.page[..n] {
            assert_eq!(c.source, CandidateSource::DateRule);
            assert_eq!(c.kind, engine_core::types::CandidateKind::Date);
            assert_eq!((c.span.start, c.span.end), (0, raw.len() as u32));
        }
        // 选择日期候选：提交文本正确、回到空闲、不写用户词（无 Persist）
        let sel = s.step(Event::Select { index: 0 });
        assert_eq!(commits(&sel), vec![(want[0], CommitOrigin::Candidate)]);
        assert_eq!(persist_count(&sel), 0, "日期候选不应被学习");
        assert!(sel.preedit.is_none());
        assert!(s.step(Event::Page { delta: 0 }).page.is_empty());
    }

    // 时区口径：tz=Z 时 dt 用 Z 后缀、ts 用 UTC
    s.set_context(ExternalContext {
        now: ctx.now,
        utc_offset_minutes: 0,
    });
    let out = feed(&mut s, "dt");
    assert_eq!(texts(&out)[0], "2026-12-28T13:45:00Z");
    s.reset();
    let out = feed(&mut s, "ts");
    assert_eq!(texts(&out)[0], "1798465500");
    s.reset();

    // 双拼方案下同样生效（与拼音切分叠加时日期候选仍排在最前）
    let mut d = Session::new(
        &ws,
        SchemaId::new("pinyin.double.ziran"),
        SessionOptions::default(),
        None,
    )
    .unwrap();
    d.set_context(ctx);
    let out = feed(&mut d, "rq");
    assert!(texts(&out).contains(&"2026-12-28"), "自然码下 rq 应含日期候选");
    assert_eq!(out.page[0].source, CandidateSource::DateRule);
    assert_eq!(out.page[0].text, "2026-12-28");
}

#[test]
fn symbols_and_emoji_rules() {
    let Some(ws) = open_ws() else { return };

    // v 面板数据查询与分页纯函数（api-v0 §7）
    let cats = engine_core::symbol_categories(&ws);
    assert_eq!(cats.len(), 264, "v 面板分类数");
    let total: usize = cats.iter().map(|c| c.items.len()).sum();
    assert_eq!(total, 4826, "v 面板条目总数");
    let vfh = engine_core::symbol_category(cats, "vfh").expect("vfh 分类");
    assert_eq!(vfh.title, "符号");
    assert!(vfh.items.iter().any(|i| i.text == "©" && i.code == "vfh"));
    let v1 = engine_core::symbol_category(cats, "v1").expect("v1 分类");
    assert_eq!(v1.title, "数字变体");
    let mut joined: Vec<String> = Vec::new();
    let mut page = 0u32;
    loop {
        let chunk = engine_core::symbol_page(&vfh.items, page, 16);
        if chunk.is_empty() {
            break;
        }
        assert!(chunk.len() <= 16);
        joined.extend(chunk.iter().map(|i| i.text.clone()));
        page += 1;
    }
    assert_eq!(
        joined,
        vfh.items.iter().map(|i| i.text.clone()).collect::<Vec<_>>(),
        "分页拼接应还原整类条目"
    );
    assert!(engine_core::symbol_page(&vfh.items, page, 16).is_empty());
    assert!(engine_core::symbol_page(&vfh.items, 0, 0).is_empty());
    assert!(engine_core::symbol_category(cats, "no_such").is_none());

    // 精确符号码（默认 emoji=false）：过滤表情项，非表情符号按表内顺序进流，词典词条顺延保留
    let opts = SessionOptions {
        page_size: 10,
        ..SessionOptions::default()
    };
    let user = UserOverlay::new();
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        opts,
        Some(user.clone()),
    )
    .unwrap();
    let out = feed(&mut s, "si");
    assert_eq!(out.page[0].text, "④");
    assert_eq!(out.page[0].source, CandidateSource::SymbolTable);
    assert_eq!(out.page[0].kind, CandidateKind::Symbol);
    assert!(
        out.page.iter().all(|c| c.text != "4️⃣" && c.text != "❹"),
        "emoji=false 不应出现表情项：{:?}",
        texts(&out)
    );
    assert!(texts(&out).contains(&"死"), "词典词条不得被符号挤掉：{:?}", texts(&out));
    // 选择符号：不学习（无 Persist）、不写用户层、回到空闲
    let sel = s.step(Event::Select { index: 0 });
    assert_eq!(commits(&sel), vec![("④", CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&sel), 0, "符号候选不应被学习");
    assert!(sel.preedit.is_none());
    assert!(user.is_empty(), "选择符号不应写用户层");

    // 精确符号组 yinhao：整串匹配，符号在首、同码词典词条保留
    let out = feed(&mut s, "yinhao");
    assert_eq!(out.page[0].text, "“”");
    assert_eq!(out.page[0].source, CandidateSource::SymbolTable);
    assert!(texts(&out).contains(&"引号"), "同码词典词条应保留：{:?}", texts(&out));
    s.reset();

    // 全拼无音节路径的纯表情组：emoji=false 时表情项被过滤，英文精确（OK/ok）仍居最前（P2 C9）；
    // `ok` 同时满足不完整前缀（`o` + 尾串 `k*`），英文精确之后可有词典前缀候选（哦/噢），
    // 但不得出现表情/符号项（P3 真机修复）。
    let out = feed(&mut s, "ok");
    assert_eq!(
        texts(&out).iter().take(2).copied().collect::<Vec<_>>(),
        vec!["OK", "ok"],
        "emoji=false 时 ok 仅英文精确候选在最前：{:?}",
        texts(&out)
    );
    assert!(
        out.page.iter().all(|c| c.source == CandidateSource::EnglishLexicon
            || c.source == CandidateSource::Dictionary),
        "emoji=false 不得出现表情/符号项：{:?}",
        texts(&out)
    );
    assert!(
        out.page.iter().all(|c| c.kind != CandidateKind::Emoji && c.kind != CandidateKind::Symbol),
        "emoji=false 不得出现表情/符号类候选：{:?}",
        texts(&out)
    );
    assert!(
        out.page.iter().any(|c| c.text == "哦" && c.source == CandidateSource::Dictionary),
        "ok 的不完整前缀候选（哦）应保留：{:?}",
        texts(&out)
    );
    s.reset();

    let emoji_opts = SessionOptions {
        page_size: 10,
        emoji: true,
        ..SessionOptions::default()
    };
    let mut e = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        emoji_opts,
        Some(user.clone()),
    )
    .unwrap();
    let out = feed(&mut e, "si");
    assert_eq!(out.page[0].text, "4️⃣");
    assert_eq!(out.page[0].source, CandidateSource::EmojiTable);
    assert_eq!(out.page[0].kind, CandidateKind::Emoji);
    assert!(texts(&out).contains(&"④"), "非表情符号仍保留：{:?}", texts(&out));
    e.reset();

    let out = feed(&mut e, "ok");
    assert_eq!(&texts(&out)[..3], &["👌", "🆗", "✅"]);
    assert!(out.page[..3]
        .iter()
        .all(|c| c.source == CandidateSource::EmojiTable && c.kind == CandidateKind::Emoji));
    let idx_ok = out
        .page
        .iter()
        .position(|c| c.text == "OK" && c.source == CandidateSource::EnglishLexicon)
        .expect("emoji=true 时英文候选应仍在流内");
    assert!(idx_ok >= 3, "表情项应排在英文候选之前：{:?}", texts(&out));
    e.reset();

    // emoji=true：触发词组进流且词条附加「词 + 空格 + emoji」；选择学习记原词
    let out = feed(&mut e, "weixiao");
    assert_eq!(out.page[0].text, "😊");
    assert_eq!(out.page[0].source, CandidateSource::EmojiTable);
    let idx = out
        .page
        .iter()
        .position(|c| c.text == "微笑 😊")
        .expect("应有附带 emoji 的微笑词条");
    assert_eq!(out.page[idx].source, CandidateSource::Dictionary);
    assert_eq!(out.page[idx].kind, CandidateKind::Word);
    let sel = e.step(Event::Select { index: idx as u16 });
    assert_eq!(commits(&sel), vec![("微笑 😊", CommitOrigin::Candidate)]);
    assert_eq!(user.count_of_text("微笑"), 1);
    assert_eq!(user.count_of_text("微笑 😊"), 0, "学习不得记带表情的展示文本");
    let mut learned = None;
    for eff in &sel.effects {
        if let Effect::Persist(batch) = eff {
            learned = batch.entries().first().map(|en| en.text.clone());
        }
    }
    assert_eq!(learned.as_deref(), Some("微笑"));

    // 关闭 emoji：同一词条不带表情
    let mut off = Session::new(&ws, SchemaId::new("pinyin.full"), opts, None).unwrap();
    let out = feed(&mut off, "weixiao");
    assert_eq!(out.page[0].text, "微笑");
    assert!(texts(&out).iter().all(|t| !t.contains("😊")));

    // 选项热更新：emoji 开关即时作用于当前组字
    let mut hot = Session::new(&ws, SchemaId::new("pinyin.full"), opts, None).unwrap();
    let _ = feed(&mut hot, "si");
    let out = hot.set_option(OptionChange::Emoji(true));
    assert_eq!(out.page[0].text, "4️⃣");
    let out = hot.set_option(OptionChange::Emoji(false));
    assert_eq!(out.page[0].text, "④");
}

#[test]
fn english_and_mixed_input_rules() {
    let Some(ws) = open_ws() else { return };
    let opts = SessionOptions {
        page_size: 10,
        ..SessionOptions::default()
    };
    let user = UserOverlay::new();
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        opts,
        Some(user.clone()),
    )
    .unwrap();
    let eng_src = |out: &StepOutput| -> Vec<String> {
        out.page
            .iter()
            .filter(|c| c.source == CandidateSource::EnglishLexicon)
            .map(|c| c.text.clone())
            .collect()
    };

    // ---- 无拼音切分（全拼）：英文精确占首，同 key 多文本按权重降序，前缀补全随后；
    //      `ok` 也满足不完整前缀（`o`+尾串 `k*`），词典前缀候选（哦/噢）排在英文精确之后（P3） ----
    let out = feed(&mut s, "ok");
    assert_eq!(&texts(&out)[..2], &["OK", "ok"], "英文精确：{:?}", texts(&out));
    assert_eq!(out.page[0].source, CandidateSource::EnglishLexicon);
    assert_eq!(out.page[0].kind, CandidateKind::English);
    assert_eq!((out.page[0].span.start, out.page[0].span.end), (0, 2));
    assert!(
        out.page.iter().all(|c| {
            let eng = c.source == CandidateSource::EnglishLexicon && c.kind == CandidateKind::English;
            let prefix = c.source == CandidateSource::Dictionary
                && c.kind == CandidateKind::SingleChar;
            eng || prefix
        }),
        "无切分时仅英文候选与中文前缀候选（哦/噢/喔…）：{:?}",
        texts(&out)
    );
    assert!(
        texts(&out).iter().position(|t| *t == "OK")
            < texts(&out).iter().position(|t| *t == "哦"),
        "英文精确应排在前缀词典候选之前：{:?}",
        texts(&out)
    );
    assert!(texts(&out).contains(&"okay"), "前缀补全应含 okay：{:?}", texts(&out));
    let pos = |out: &StepOutput, t: &str| texts(out).iter().position(|x| *x == t).unwrap();
    assert!(
        pos(&out, "OKX") < pos(&out, "okay"),
        "前缀短键优先（OKX 长 3 先于 okay 长 4）：{:?}",
        texts(&out)
    );
    // 选择英文：提交正确、不学习（无 Persist）、不写用户层、回到空闲
    let sel = s.step(Event::Select { index: 0 });
    assert_eq!(commits(&sel), vec![("OK", CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&sel), 0, "英文候选不应被学习");
    assert!(sel.preedit.is_none());
    assert!(user.is_empty(), "选择英文候选不应写用户层");

    // 全拼精确多文本权重：iphone → iPhone(999) 先于 iPhone 18 Pro(3)
    let out = feed(&mut s, "iphone");
    assert_eq!(&texts(&out)[..2], &["iPhone", "iPhone 18 Pro"]);
    assert!(texts(&out).iter().all(|t| !t.is_empty()));
    s.reset();

    // 仅一条精确且无同前缀更长键：hello 只有一条
    let out = feed(&mut s, "hello");
    assert_eq!(texts(&out), vec!["hello"]);
    s.reset();

    // 无切分且无英文/符号/日期命中：简拼兜底为词典词（不产出英文）；关闭简拼后为空页（不 panic）
    let out = feed(&mut s, "zzzz");
    assert!(!out.page.is_empty(), "zzzz 应由简拼兜底：{:?}", texts(&out));
    assert!(
        out.page
            .iter()
            .all(|c| c.source != CandidateSource::EnglishLexicon),
        "zzzz 不应产出英文候选：{:?}",
        texts(&out)
    );
    s.reset();
    let mut no_ab = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            abbrev: false,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    let out = feed(&mut no_ab, "zzzz");
    assert!(out.page.is_empty(), "关闭简拼后 zzzz 应无候选：{:?}", texts(&out));

    // ---- 有拼音切分（多音节）：中文优先，英文精确沉底但仍在流内；不启用前缀补全 ----
    //      全拼单音节完整输入例外：既是一个中文单字读音，也常是英文词前缀，附带英文前缀补全，
    //      但前缀补全排在全部中文候选（含生僻字）之后；双拼不启用（见下）。 ----
    let out = feed(&mut s, "women");
    assert_eq!(texts(&out)[0], "我们");
    let iw = out
        .page
        .iter()
        .position(|c| c.text == "women")
        .expect("英文 women 应仍在流内");
    assert!(iw >= 1, "英文应排在中文之后：{:?}", texts(&out));
    assert_eq!(out.page[iw].source, CandidateSource::EnglishLexicon);
    assert_eq!(eng_src(&out), vec!["women"], "有切分时不做前缀补全");
    s.reset();

    let first = feed(&mut s, "ai");
    assert_eq!(texts(&first)[0], "爱");
    let mut eng: Vec<String> = Vec::new();
    let mut first_pref: Option<usize> = None;
    let mut last_cn: Option<usize> = None;
    let mut idx = 0usize;
    let mut cur = first;
    loop {
        for c in &cur.page {
            if c.source == CandidateSource::EnglishLexicon {
                eng.push(c.text.clone());
                if c.text != "AI" && first_pref.is_none() {
                    first_pref = Some(idx);
                }
            }
            if c.source == CandidateSource::Dictionary {
                last_cn = Some(idx);
            }
            idx += 1;
        }
        if !cur.page_info.has_next {
            break;
        }
        cur = s.step(Event::Page { delta: 1 });
    }
    assert_eq!(
        eng[0], "AI",
        "英文精确应排在前缀补全之前：{:?}",
        &eng[..eng.len().min(8)]
    );
    assert!(
        eng.iter().any(|t| t == "aid"),
        "全拼单音节完整输入应附带英文前缀补全：{:?}",
        &eng[..eng.len().min(8)]
    );
    let fp = first_pref.expect("应含英文前缀补全候选");
    let lc = last_cn.expect("应含中文候选");
    assert!(
        lc < fp,
        "英文前缀补全必须排在全部中文候选（含生僻字）之后：last_cn={lc} first_pref={fp}"
    );
    s.reset();

    let out = feed(&mut s, "beijing");
    assert_eq!(texts(&out)[0], "北京");
    assert!(texts(&out).contains(&"Beijing"), "英文精确 Beijing 应在流内");
    assert_eq!(eng_src(&out), vec!["Beijing"], "有切分时不做前缀补全");
    s.reset();

    // ---- 中英混输（全拼节）：整串精确匹配 ----
    let out = feed(&mut s, "xguang");
    assert_eq!(texts(&out)[0], "X光");
    assert_eq!(out.page[0].source, CandidateSource::EnglishLexicon);
    assert_eq!(out.page[0].kind, CandidateKind::English);
    assert_eq!((out.page[0].span.start, out.page[0].span.end), (0, 6));
    // 选择混输候选：提交正确、不学习、不写用户层
    let sel = s.step(Event::Select { index: 0 });
    assert_eq!(commits(&sel), vec![("X光", CommitOrigin::Candidate)]);
    assert_eq!(persist_count(&sel), 0, "混输候选不应被学习");
    assert!(sel.preedit.is_none());
    assert!(user.is_empty(), "选择混输候选不应写用户层");

    let out = feed(&mut s, "okma");
    assert_eq!(&texts(&out)[..2], &["OK吗", "OK嘛"], "同码多文本按表序");
    assert_eq!((out.page[0].span.start, out.page[0].span.end), (0, 4));
    s.reset();
    let out = feed(&mut s, "dacall");
    assert_eq!(texts(&out)[0], "打call");
    s.reset();
    let out = feed(&mut s, "txu");
    assert_eq!(texts(&out)[0], "T恤");
    s.reset();
    let out = feed(&mut s, "upan");
    assert_eq!(texts(&out)[0], "U盘");
    s.reset();

    // ---- 中英混输：按方案编码层分节（全拼/自然码/微软/小鹤），不串节 ----
    let dbl: [(&str, &str, &str); 3] = [
        ("pinyin.double.ziran", "xgd", "xgl"),
        ("pinyin.double.ms", "xgd", "xgl"),
        ("pinyin.double.xiaohe", "xgl", "xgd"),
    ];
    for (schema, hit, miss) in dbl {
        let mut d = Session::new(&ws, SchemaId::new(schema), opts, None).unwrap();
        let out = feed(&mut d, hit);
        assert_eq!(texts(&out)[0], "X光", "{schema} 混输 {hit}");
        assert_eq!(out.page[0].source, CandidateSource::EnglishLexicon);
        assert_eq!(out.page[0].kind, CandidateKind::English);
        d.reset();
        let out = feed(&mut d, miss);
        assert!(
            !texts(&out).contains(&"X光"),
            "{schema} 不应命中别的方案节（{miss}）：{:?}",
            texts(&out)
        );
    }
    // 小鹤下 txu → T恤；自然码下 dacall → 打call（混输与拼音切分共存时仍居首）
    let mut x = Session::new(
        &ws,
        SchemaId::new("pinyin.double.xiaohe"),
        opts,
        None,
    )
    .unwrap();
    let out = feed(&mut x, "txu");
    assert_eq!(texts(&out)[0], "T恤");
    let mut z = Session::new(
        &ws,
        SchemaId::new("pinyin.double.ziran"),
        opts,
        None,
    )
    .unwrap();
    let out = feed(&mut z, "dacall");
    assert_eq!(texts(&out)[0], "打call");
}

#[test]
fn short_input_pool_width_rules() {
    let Some(ws) = open_ws() else { return };
    let collect = |schema: &str, input: &str| -> Vec<engine_core::types::Candidate> {
        let mut opts = SessionOptions::default();
        opts.page_size = 10;
        let mut s = Session::new(&ws, SchemaId::new(schema), opts, None).unwrap();
        let mut cur = feed(&mut s, input);
        let mut all = Vec::new();
        loop {
            all.extend(cur.page.iter().cloned());
            if !cur.page_info.has_next {
                break;
            }
            let next = s.step(Event::Page { delta: 1 });
            assert_eq!(next.page_info.index, cur.page_info.index + 1);
            cur = next;
        }
        all
    };

    // 全拼单音节完整输入：中文单字全部排在英文前缀补全之前；英文前缀补全把候选池填宽。
    let cases: [(&str, &str, usize, usize); 9] = [
        ("a", "啊", 7, 300),
        ("de", "的", 7, 300),
        ("ni", "你", 27, 50),
        ("wo", "我", 20, 90),
        ("e", "饿", 40, 300),
        ("o", "哦", 4, 300),
        ("yi", "一", 140, 4),
        ("shi", "是", 82, 20),
        ("ai", "爱", 24, 30),
    ];
    for (input, first_cn, cn_expect, eng_min) in cases {
        let all = collect("pinyin.full", input);
        assert!(
            all.len() <= engine_core::pipeline::MAX_STREAM,
            "{input} 流长 {} 超过 MAX_STREAM {}",
            all.len(),
            engine_core::pipeline::MAX_STREAM
        );
        let singles: Vec<&str> = all
            .iter()
            .filter(|c| {
                c.source == CandidateSource::Dictionary
                    && c.kind == CandidateKind::SingleChar
                    && (c.span.start, c.span.end) == (0, 1)
            })
            .map(|c| c.text.as_str())
            .collect();
        assert_eq!(singles.len(), cn_expect, "{input} 词典单字数");
        assert_eq!(singles[0], first_cn, "{input} 首个词典单字");
        let eng: Vec<&engine_core::types::Candidate> = all
            .iter()
            .filter(|c| c.source == CandidateSource::EnglishLexicon)
            .collect();
        assert!(
            eng.len() >= eng_min,
            "{input} 英文前缀补全应至少 {eng_min} 条（实际 {}）",
            eng.len()
        );
        // 前缀补全（基准分附近）必须排在全部词典候选之后；英文精确词（更高基准分）可浮在单字之间。
        let last_dict = all
            .iter()
            .rposition(|c| c.source == CandidateSource::Dictionary)
            .unwrap();
        let first_prefix = eng
            .iter()
            .position(|c| c.score.value() <= engine_core::rank::SHORT_ENGLISH_PREFIX_BASE);
        if let Some(i) = first_prefix {
            let idx = all
                .iter()
                .position(|c| std::ptr::eq(c, eng[i]))
                .unwrap();
            assert!(
                idx > last_dict,
                "{input} 英文前缀补全应排在全部中文候选之后（前缀在 {idx}，中文末位 {last_dict}）"
            );
        }
    }

    // 全拼多音节：完整覆盖输入的词典同音整词全部直出（DIRECT_FULL_WORD=64，而非旧前 8 条）。
    let all = collect("pinyin.full", "shijie");
    let words: Vec<&str> = all
        .iter()
        .filter(|c| c.kind == CandidateKind::Word && (c.span.start, c.span.end) == (0, 2))
        .map(|c| c.text.as_str())
        .collect();
    for w in [
        "世界", "十杰", "石碣", "十戒", "十诫", "失节", "尸解", "诗节", "拾芥", "市界", "石街",
    ] {
        assert!(words.contains(&w), "shijie 直出整词应含 {w}：{:?}", words);
    }
    assert!(
        all.len() >= 100,
        "shijie 候选流应扩展（实际 {}）",
        all.len()
    );
    assert!(
        all.iter()
            .all(|c| c.source != CandidateSource::EnglishLexicon),
        "多音节完整输入不应附带英文前缀补全"
    );

    // 双拼不附带英文前缀补全（单音节键位码不是英文前缀）。
    for (schema, input, first_cn) in [
        ("pinyin.double.ziran", "ni", "你"),
        ("pinyin.double.ziran", "de", "的"),
        ("pinyin.double.xiaohe", "ni", "你"),
        ("pinyin.double.ms", "de", "的"),
    ] {
        let all = collect(schema, input);
        assert_eq!(all[0].text, first_cn, "{schema} {input}");
        assert!(
            all.iter()
                .all(|c| c.source != CandidateSource::EnglishLexicon),
            "{schema} {input} 不应附带英文前缀补全：{:?}",
            all.iter()
                .filter(|c| c.source == CandidateSource::EnglishLexicon)
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn traditional_conversion_rules() {
    let Some(ws) = open_ws() else { return };
    let opts = SessionOptions {
        page_size: 10,
        traditional: true,
        ..SessionOptions::default()
    };
    let user = UserOverlay::new();
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        opts,
        Some(user.clone()),
    )
    .unwrap();

    // ---- 整词/短语最长匹配：中国→中國、头发→頭髮、干杯→乾杯；“乾隆”不被单字表改字 ----
    let out = feed(&mut s, "zhongguo");
    assert_eq!(texts(&out)[0], "中國", "简繁整词：{:?}", texts(&out));
    assert!(texts(&out).contains(&"種過"), "同音词也应转换：{:?}", texts(&out));
    assert_eq!(out.page[0].source, CandidateSource::Dictionary);
    assert_eq!(out.page[0].kind, CandidateKind::Word);
    s.reset();
    let out = feed(&mut s, "toufa");
    assert_eq!(texts(&out)[0], "頭髮", "短语匹配：{:?}", texts(&out));
    s.reset();
    let out = feed(&mut s, "ganbei");
    assert_eq!(texts(&out)[0], "乾杯", "{:?}", texts(&out));
    s.reset();
    let out = feed(&mut s, "qianlong");
    assert_eq!(
        texts(&out)[0],
        "乾隆",
        "“乾隆”按短语保持“乾”，不应再被单字表改写：{:?}",
        texts(&out)
    );
    s.reset();
    let out = feed(&mut s, "houmian");
    assert_eq!(texts(&out)[0], "後面", "{:?}", texts(&out));
    s.reset();

    // ---- 整句：逐词/逐字转换 ----
    let out = feed(&mut s, "womenyiqiqugongyuanwan");
    assert_eq!(texts(&out)[0], "我們一起去公園玩", "{:?}", texts(&out));
    s.reset();
    let out = feed(&mut s, "zhonghuarenmingongheguo");
    assert_eq!(texts(&out)[0], "中華人民共和國", "{:?}", texts(&out));
    s.reset();

    // ---- 非中文不动：英文、符号原样；混输只转中文部分 ----
    let out = feed(&mut s, "ok");
    assert_eq!(&texts(&out)[..2], &["OK", "ok"], "英文不转换：{:?}", texts(&out));
    s.reset();
    let out = feed(&mut s, "si");
    assert_eq!(&texts(&out)[..2], &["④", "㊃"], "符号不转换：{:?}", texts(&out));
    s.reset();
    let out = feed(&mut s, "xguang");
    assert_eq!(texts(&out)[0], "X光");
    s.reset();
    let out = feed(&mut s, "xiebug");
    assert_eq!(texts(&out)[0], "寫bug", "混输只转中文部分：{:?}", texts(&out));
    assert_eq!(out.page[0].source, CandidateSource::EnglishLexicon);
    s.reset();

    // ---- 学习：提交繁体文本，但 Persist 与用户层记简体原词 ----
    let out = feed(&mut s, "zhongguo");
    assert_eq!(texts(&out)[0], "中國");
    let sel = s.step(Event::Select { index: 0 });
    assert_eq!(commits(&sel), vec![("中國", CommitOrigin::Candidate)]);
    let mut learned: Option<String> = None;
    for eff in &sel.effects {
        if let Effect::Persist(b) = eff {
            learned = b.entries().first().map(|en| en.text.clone());
        }
    }
    assert_eq!(learned.as_deref(), Some("中国"), "繁体上屏仍按简体原词学习");
    assert_eq!(user.count_of_text("中国"), 1);
    assert_eq!(user.count_of_text("中國"), 0, "用户层不得存繁体展示文本");

    // ---- 热更新：组字中切换简繁即时重算候选，预编辑不变 ----
    let mut hot = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    let out = feed(&mut hot, "zhongguo");
    assert_eq!(texts(&out)[0], "中国");
    let raw0 = out.preedit.as_ref().unwrap().raw.clone();
    let out = hot.set_option(OptionChange::Traditional(true));
    assert_eq!(texts(&out)[0], "中國", "开启简繁后当前组字应重算");
    assert_eq!(out.preedit.as_ref().unwrap().raw, raw0);
    let out = hot.set_option(OptionChange::Traditional(false));
    assert_eq!(texts(&out)[0], "中国", "关闭简繁后恢复简体");
    assert_eq!(out.preedit.as_ref().unwrap().raw, raw0);

    // ---- Emoji + 简繁：中文转繁体后附 emoji；学习记简体原词 ----
    let u2 = UserOverlay::new();
    let mut e = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            emoji: true,
            traditional: true,
            ..SessionOptions::default()
        },
        Some(u2.clone()),
    )
    .unwrap();
    let out = feed(&mut e, "kaixin");
    let idx = out
        .page
        .iter()
        .position(|c| c.text == "開心 😄")
        .unwrap_or_else(|| panic!("应出现「開心 😄」：{:?}", texts(&out)));
    assert!(
        out.page.iter().all(|c| !c.text.contains("开心")),
        "繁体模式下不应残留简体展示文本：{:?}",
        texts(&out)
    );
    let sel = e.step(Event::Select { index: idx as u16 });
    assert_eq!(commits(&sel), vec![("開心 😄", CommitOrigin::Candidate)]);
    let mut learned2: Option<String> = None;
    for eff in &sel.effects {
        if let Effect::Persist(b) = eff {
            learned2 = b.entries().first().map(|en| en.text.clone());
        }
    }
    assert_eq!(learned2.as_deref(), Some("开心"), "Emoji+简繁学习记简体原词");
    assert_eq!(u2.count_of_text("开心"), 1);
    assert_eq!(u2.count_of_text("開心"), 0);

    // ---- 双拼三方案：编码层不变，候选同样转换（混输命中键按方案分节） ----
    for (schema, mix) in [
        ("pinyin.double.ziran", "xgd"),
        ("pinyin.double.ms", "xgd"),
        ("pinyin.double.xiaohe", "xgl"),
    ] {
        let mut d = Session::new(&ws, SchemaId::new(schema), opts, None).unwrap();
        let out = feed(&mut d, "vsgo");
        assert_eq!(texts(&out)[0], "中國", "{schema} 简繁：{:?}", texts(&out));
        d.reset();
        let out = feed(&mut d, mix);
        assert_eq!(texts(&out)[0], "X光", "{schema} 混输不变：{:?}", texts(&out));
    }
}

#[test]
fn abbrev_candidates_rules() {
    let Some(ws) = open_ws() else { return };
    let opts = SessionOptions {
        page_size: 10,
        ..SessionOptions::default()
    };
    let user = UserOverlay::new();
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        opts,
        Some(user.clone()),
    )
    .unwrap();

    // ---- 每音节首字母：zg → 这个/整个/…/中国；span 覆盖整串、来源词典 ----
    let out = feed(&mut s, "zg");
    let z = texts(&out);
    assert_eq!(z[0], "这个", "zg 简拼：{:?}", z);
    assert!(z.contains(&"中国"), "zg 应含中国：{:?}", z);
    assert_eq!(out.page[0].source, CandidateSource::Dictionary);
    assert_eq!(out.page[0].kind, CandidateKind::Word);
    assert_eq!(out.page[0].span, Span::new(0, 2));
    s.reset();

    // zh/ch/sh 可合并为 z/c/s：zhg 与 zg 同组；bj → 北京 top1；shh（sh→s）含上海
    let out = feed(&mut s, "bj");
    assert_eq!(texts(&out)[0], "北京", "bj：{:?}", texts(&out));
    s.reset();
    let out = feed(&mut s, "zhg");
    assert_eq!(texts(&out)[0], "这个", "zhg：{:?}", texts(&out));
    assert!(texts(&out).contains(&"中国"), "zhg 应含中国：{:?}", texts(&out));
    assert_eq!(out.page[0].span, Span::new(0, 3));
    s.reset();
    let out = feed(&mut s, "shh");
    assert!(texts(&out).contains(&"上海"), "shh 应含上海：{:?}", texts(&out));
    s.reset();

    // 长串与多字母缩写码
    let out = feed(&mut s, "zhrmghg");
    assert_eq!(
        texts(&out),
        vec!["中华人民共和国"],
        "zhrmghg：{:?}",
        texts(&out)
    );
    assert_eq!(out.page[0].span, Span::new(0, 7));
    s.reset();
    let out = feed(&mut s, "sx");
    assert_eq!(texts(&out)[0], "实现", "sx：{:?}", texts(&out));
    s.reset();

    // ---- 优先级：无切分兜底 —— 英文/符号/全拼命中时简拼不介入 ----
    let out = feed(&mut s, "gz");
    assert_eq!(texts(&out)[0], "Gzip", "英文前缀优先于简拼：{:?}", texts(&out));
    assert_eq!(out.page[0].source, CandidateSource::EnglishLexicon);
    assert!(!texts(&out).contains(&"广州"));
    s.reset();
    // 声母前缀（zh/ch/sh 等能接的音节真前缀）按未完成音节给常用汉字，中文单字排在前面；
    // 完整音节输入（如 `go`）仍保留英文精确词与英文前缀在后续流中。
    let out = feed(&mut s, "sh");
    assert_eq!(
        out.page[0].source,
        CandidateSource::Dictionary,
        "sh 应给常用汉字单字：{:?}",
        texts(&out)
    );
    assert_eq!(out.page[0].kind, CandidateKind::SingleChar);
    assert_eq!(out.page[0].span, Span::new(0, 2));
    assert!(
        out.page.iter().all(|c| c.source == CandidateSource::Dictionary),
        "sh 首页应全为汉字单字：{:?}",
        texts(&out)
    );
    s.reset();
    let out = feed(&mut s, "ok");
    assert_eq!(texts(&out)[0], "OK");
    s.reset();
    let out = feed(&mut s, "si");
    assert_eq!(texts(&out)[0], "④");
    s.reset();
    let out = feed(&mut s, "zhongguo");
    assert_eq!(texts(&out)[0], "中国");
    assert_eq!(out.page[0].span, Span::new(0, 2), "全拼 span 仍按音节数");
    s.reset();
    let out = feed(&mut s, "nihao");
    assert_eq!(texts(&out)[0], "你好");
    s.reset();

    // ---- 学习：简拼提交记规范音节（词典键完整读音），再次输入该词升为 top1 且源为 UserLearned ----
    let out = feed(&mut s, "kx");
    let kx = texts(&out);
    let idx = kx
        .iter()
        .position(|t| *t == "开心")
        .unwrap_or_else(|| panic!("kx 应含开心：{:?}", kx));
    let sel = s.step(Event::Select { index: idx as u16 });
    assert_eq!(commits(&sel), vec![("开心", CommitOrigin::Candidate)]);
    let mut learned_sy: Option<Vec<u16>> = None;
    for eff in &sel.effects {
        if let Effect::Persist(b) = eff {
            learned_sy = b.entries().first().map(|en| en.syllables.clone());
        }
    }
    let want_sy: Vec<u16> = ["kai", "xin"]
        .iter()
        .map(|x| engine_core::syllable_id(x).unwrap())
        .collect();
    assert_eq!(learned_sy.as_deref(), Some(&want_sy[..]), "简拼学习应记规范音节序列");
    assert_eq!(user.count_of_text("开心"), 1);
    s.reset();
    let out = feed(&mut s, "kx");
    assert_eq!(texts(&out)[0], "开心", "学习后简拼应置顶：{:?}", texts(&out));
    assert_eq!(out.page[0].source, CandidateSource::UserLearned);
    s.reset();

    // ---- 开关：abbrev=false 时无切分简拼输入为空页；全拼不受影响 ----
    let mut off = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            abbrev: false,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    for q in ["zg", "zhg", "bj", "shh", "sx", "zhrmghg", "xgd"] {
        let out = feed(&mut off, q);
        assert!(
            out.page.is_empty(),
            "abbrev=false 时 {q} 应为空页：{:?}",
            texts(&out)
        );
        off.reset();
    }
    let out = feed(&mut off, "zhongguo");
    assert_eq!(texts(&out)[0], "中国");
    off.reset();

    // ---- 热更新：组字中切换开关即时重算，预编辑不变 ----
    let mut hot = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    let out = feed(&mut hot, "zg");
    assert_eq!(texts(&out)[0], "这个");
    let raw0 = out.preedit.as_ref().unwrap().raw.clone();
    let out = hot.set_option(OptionChange::Abbrev(false));
    assert!(
        out.page.is_empty(),
        "关闭简拼后当前组字候选应为空：{:?}",
        texts(&out)
    );
    assert_eq!(out.preedit.as_ref().unwrap().raw, raw0);
    let out = hot.set_option(OptionChange::Abbrev(true));
    assert_eq!(texts(&out)[0], "这个", "重新开启简拼后应恢复");
    assert_eq!(out.preedit.as_ref().unwrap().raw, raw0);

    // ---- 简繁 + 简拼：候选转繁体；Emoji + 简拼：中文后附 emoji；学习记原词 ----
    let mut t = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            traditional: true,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    let out = feed(&mut t, "zg");
    assert_eq!(texts(&out)[0], "這個", "简拼+简繁：{:?}", texts(&out));
    assert!(texts(&out).contains(&"中國"), "简拼+简繁应含中國：{:?}", texts(&out));
    assert!(texts(&out).iter().all(|x| !x.contains("这个") && !x.contains("中国")));
    t.reset();
    let out = feed(&mut t, "zhrmghg");
    assert_eq!(texts(&out), vec!["中華人民共和國"], "简拼+简繁长串");
    t.reset();

    let u2 = UserOverlay::new();
    let mut e = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            emoji: true,
            ..SessionOptions::default()
        },
        Some(u2.clone()),
    )
    .unwrap();
    let out = feed(&mut e, "kx");
    let ek = texts(&out);
    let idx = ek
        .iter()
        .position(|t| *t == "开心 😄")
        .unwrap_or_else(|| panic!("简拼+Emoji 应出现「开心 😄」：{:?}", ek));
    let sel = e.step(Event::Select { index: idx as u16 });
    assert_eq!(commits(&sel), vec![("开心 😄", CommitOrigin::Candidate)]);
    let mut learned: Option<String> = None;
    for eff in &sel.effects {
        if let Effect::Persist(b) = eff {
            learned = b.entries().first().map(|en| en.text.clone());
        }
    }
    assert_eq!(learned.as_deref(), Some("开心"), "Emoji 展示文本学习记原词");
    assert_eq!(u2.count_of_text("开心"), 1);
    e.reset();

    // ---- 双拼：可解码串仍走双拼（自然码 zg → 增），不可解码串落简拼兜底（zhg → 这个）；
    //      混输优先（xgd → X光）、长串简拼（小鹤 zhrmghg → 中华人民共和国） ----
    let mut zr = Session::new(
        &ws,
        SchemaId::new("pinyin.double.ziran"),
        opts,
        None,
    )
    .unwrap();
    let out = feed(&mut zr, "zg");
    assert_eq!(texts(&out)[0], "增", "自然码 zg 仍按双拼解码：{:?}", texts(&out));
    assert!(!texts(&out).contains(&"这个"));
    zr.reset();
    let out = feed(&mut zr, "zhg");
    assert_eq!(texts(&out)[0], "这个", "自然码无切分 zhg 落简拼：{:?}", texts(&out));
    zr.reset();
    let out = feed(&mut zr, "xgd");
    assert_eq!(texts(&out)[0], "X光", "自然码 xgd 混输优先：{:?}", texts(&out));
    zr.reset();
    let mut xh = Session::new(
        &ws,
        SchemaId::new("pinyin.double.xiaohe"),
        opts,
        None,
    )
    .unwrap();
    let out = feed(&mut xh, "zhrmghg");
    assert_eq!(
        texts(&out),
        vec!["中华人民共和国"],
        "小鹤 zhrmghg：{:?}",
        texts(&out)
    );
}

#[test]
fn correction_rules() {
    let Some(ws) = open_ws() else { return };
    let opts = SessionOptions {
        page_size: 10,
        ..SessionOptions::default()
    };
    let user = UserOverlay::new();
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        opts,
        Some(user.clone()),
    )
    .unwrap();

    // ---- 去冗（相邻重复字母）：baiidu → 百度；span/raw_end 覆盖整串、预编辑回显原串 ----
    let out = feed(&mut s, "baiidu");
    assert_eq!(texts(&out)[0], "百度", "baiidu 纠错：{:?}", texts(&out));
    assert_eq!(out.page[0].span, Span::new(0, 6));
    assert_eq!(out.page[0].source, CandidateSource::Dictionary);
    assert_eq!(out.page[0].kind, CandidateKind::Word);
    assert_eq!(out.preedit.as_ref().unwrap().raw, "baiidu");
    s.reset();
    for (typo, want) in [
        ("baiduu", "百度"),
        ("zhonggguo", "中国"),
        ("beijjing", "北京"),
        ("shoujjii", "手机"),
        ("shejjii", "设计"),
        ("renmmin", "人民"),
        ("kaixinn", "开心"),
        ("dajjia", "大家"),
        ("woshii", "我是"),
        ("gongzuuo", "工作"),
    ] {
        let out = feed(&mut s, typo);
        assert_eq!(texts(&out)[0], want, "去冗纠错 {typo}：{:?}", texts(&out));
        assert_eq!(out.page[0].span, Span::new(0, typo.len() as u32), "{typo} span");
        s.reset();
    }

    // ---- 换位 / 删多余字母：非法拼写经探测后取首候选分最高的常见词 ----
    for (typo, want) in [
        ("shejih", "设计"),
        ("zhuangtail", "状态"),
        ("beijign", "北京"),
        ("nihkao", "你好"),
        ("xuexig", "学习"),
        ("laoshih", "老师"),
        ("zhonguguo", "中国"),
        ("shenem", "什么"),
        ("zaijjian", "再见"),
    ] {
        let out = feed(&mut s, typo);
        assert_eq!(texts(&out)[0], want, "换位/删字母纠错 {typo}：{:?}", texts(&out));
        assert_eq!(out.page[0].span, Span::new(0, typo.len() as u32), "{typo} span");
        s.reset();
    }

    // ---- 负例：合法拼音绝不被改写 ----
    for (valid, want) in [
        ("jiucuo", "纠错"),
        ("caijian", "裁剪"),
        ("duicheng", "堆成"),
        ("shejigao", "设计稿"),
        ("faan", "法案"),
        ("benneng", "本能"),
        ("baidu", "百度"),
        ("zhuangtai", "状态"),
    ] {
        let out = feed(&mut s, valid);
        assert_eq!(texts(&out)[0], want, "合法拼音 {valid} 不应被纠错：{:?}", texts(&out));
        s.reset();
    }
    let out = feed(&mut s, "badiu");
    assert_eq!(texts(&out)[0], "把", "badiu 合法（ba+diu）：{:?}", texts(&out));
    assert!(!texts(&out).contains(&"百度"));
    s.reset();
    for (valid, want) in [("yinhao", "“”"), ("kuohao", "（）")] {
        let out = feed(&mut s, valid);
        assert_eq!(texts(&out)[0], want, "符号码优先 {valid}：{:?}", texts(&out));
        s.reset();
    }

    // ---- 优先级：不压过简拼 / 英文 / 符号 ----
    for (q, want) in [
        ("zhg", "这个"),
        ("shh", "时候"),
        ("zhrmghg", "中华人民共和国"),
        ("hello", "hello"),
        ("github", "GitHub"),
        ("ok", "OK"),
        ("dacall", "打call"),
        ("xguang", "X光"),
        ("si", "④"),
    ] {
        let out = feed(&mut s, q);
        assert_eq!(texts(&out)[0], want, "优先级 {q}：{:?}", texts(&out));
        s.reset();
    }

    // ---- 学习：提交纠错候选按纠正后的规范读音记码（shejih → 设计 记 she+ji），
    //      再次输入同一手误时该词置顶且来源为 UserLearned ----
    let _ = feed(&mut s, "shejih");
    let sel = s.step(Event::Select { index: 0 });
    assert_eq!(commits(&sel), vec![("设计", CommitOrigin::Candidate)]);
    let mut learned_sy: Option<Vec<u16>> = None;
    for eff in &sel.effects {
        if let Effect::Persist(b) = eff {
            learned_sy = b.entries().first().map(|en| en.syllables.clone());
        }
    }
    let want_sy: Vec<u16> = ["she", "ji"]
        .iter()
        .map(|x| engine_core::syllable_id(x).unwrap())
        .collect();
    assert_eq!(learned_sy.as_deref(), Some(&want_sy[..]), "纠错学习应记纠正后读音");
    assert_eq!(user.count_of_text("设计"), 1);
    let out = feed(&mut s, "shejih");
    assert_eq!(texts(&out)[0], "设计", "学习后纠错应置顶：{:?}", texts(&out));
    assert_eq!(out.page[0].source, CandidateSource::UserLearned);
    s.reset();

    // ---- 开关：correction=false 时纠错不生效，但不完整拼音前缀（P3）仍应给出词典候选；
    //      非前缀形状的手误（baiidu/beijign）仍为空页 ----
    let mut off = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            correction: false,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    for q in ["baiidu", "beijign"] {
        let out = feed(&mut off, q);
        assert!(out.page.is_empty(), "correction=false 时 {q} 应为空页：{:?}", texts(&out));
        off.reset();
    }
    for (q, want) in [("shejih", "设计"), ("zhuangtail", "状态"), ("kaixinn", "开心")] {
        let out = feed(&mut off, q);
        assert_eq!(
            texts(&out)[0],
            want,
            "correction=false 不影响不完整前缀 {q}：{:?}",
            texts(&out)
        );
        assert_eq!(out.page[0].span, Span::new(0, q.len() as u32), "{q} 前缀 span");
        off.reset();
    }
    let out = feed(&mut off, "baidu");
    assert_eq!(texts(&out)[0], "百度");
    off.reset();
    let out = feed(&mut off, "zhg");
    assert_eq!(texts(&out)[0], "这个", "关闭纠错不影响简拼");
    off.reset();

    // ---- 热更新：组字中切换开关即时重算，预编辑不变 ----
    let mut hot = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    let out = feed(&mut hot, "shejih");
    assert_eq!(texts(&out)[0], "设计");
    let raw0 = out.preedit.as_ref().unwrap().raw.clone();
    let out = hot.set_option(OptionChange::Correction(false));
    assert_eq!(
        texts(&out)[0],
        "设计",
        "关闭纠错后不完整前缀候选仍在（P3）：{:?}",
        texts(&out)
    );
    assert_eq!(out.preedit.as_ref().unwrap().raw, raw0);
    let out = hot.set_option(OptionChange::Correction(true));
    assert_eq!(texts(&out)[0], "设计", "重新开启纠错后应恢复");
    assert_eq!(out.preedit.as_ref().unwrap().raw, raw0);

    // ---- 与其它变换叠加：简繁（shejih → 設計）、关闭简拼不影响纠错 ----
    let mut t = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            traditional: true,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    let out = feed(&mut t, "shejih");
    assert_eq!(texts(&out)[0], "設計", "纠错+简繁：{:?}", texts(&out));
    t.reset();
    let mut na = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            abbrev: false,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    let out = feed(&mut na, "shejih");
    assert_eq!(texts(&out)[0], "设计", "abbrev=false 不影响纠错：{:?}", texts(&out));

    // ---- 双拼：纠错只对全拼启用，双拼键位下不做拼写纠错 ----
    for schema in [
        "pinyin.double.ziran",
        "pinyin.double.ms",
        "pinyin.double.xiaohe",
    ] {
        let mut d = Session::new(&ws, SchemaId::new(schema), opts, None).unwrap();
        let out = feed(&mut d, "baiidu");
        assert!(
            !texts(&out).contains(&"百度"),
            "{schema} 不应纠错：{:?}",
            texts(&out)
        );
        d.reset();
        let out = feed(&mut d, "shejih");
        assert!(out.page.is_empty(), "{schema} shejih 应为空：{:?}", texts(&out));
        d.reset();
    }
    let mut zr = Session::new(&ws, SchemaId::new("pinyin.double.ziran"), opts, None).unwrap();
    let out = feed(&mut zr, "vsgo");
    assert_eq!(texts(&out)[0], "中国", "自然码正常输入不受纠错影响：{:?}", texts(&out));
}

#[test]
fn incomplete_pinyin_prefix_rules() {
    let Some(ws) = open_ws() else { return };
    let opts = SessionOptions {
        page_size: 10,
        ..SessionOptions::default()
    };
    let user = UserOverlay::new();
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        opts,
        Some(user.clone()),
    )
    .unwrap();

    // ---- 真机缺陷 3 回归：不完整拼音前缀（全拼）必须给出中文词典候选 ----
    for (q, want_any) in [
        ("buz", &["不再", "不知", "不足", "步骤"][..]),
        ("buzh", &["不知", "步骤", "部长", "布置"][..]),
        ("buzhengc", &["不正常", "不争吵"][..]),
        ("buzhengch", &["不正常", "不争吵"][..]),
    ] {
        let out = feed(&mut s, q);
        assert!(!out.page.is_empty(), "{q} 不应为空页");
        let ts = texts(&out);
        assert!(
            want_any.iter().any(|w| ts.contains(w)),
            "{q} 应含中文前缀候选 {want_any:?}：{ts:?}"
        );
        assert!(
            out.page.iter().all(|c| c.source == CandidateSource::Dictionary
                || c.source == CandidateSource::UserLearned),
            "{q} 前缀候选来源应为词典/用户已学：{ts:?}"
        );
        assert!(
            out.page.iter().all(|c| (c.kind == CandidateKind::Word
                || c.kind == CandidateKind::SingleChar)
                && c.span == Span::new(0, q.len() as u32)),
            "{q} 前缀候选 span 应覆盖整串：{ts:?}"
        );
        assert_eq!(out.preedit.as_ref().unwrap().raw, q, "{q} 预编辑回显原串");
        s.reset();
    }
    // 完整部分 + 尾串补全成词时，补全词居首（buzhengc/buzhengch → 不正常）
    for q in ["buzhengc", "buzhengch"] {
        let out = feed(&mut s, q);
        assert_eq!(texts(&out)[0], "不正常", "{q} 首候选：{:?}", texts(&out));
        s.reset();
    }

    // ---- 既有纠错/英文/混输优先级不被破坏 ----
    for (q, want) in [
        ("shejih", "设计"),
        ("xuexig", "学习"),
        ("zhuangtail", "状态"),
        ("kaixinn", "开心"),
        ("laoshih", "老师"),
        ("ok", "OK"),
        ("gaibug", "改bug"),
        ("xiebug", "写bug"),
        ("kalaok", "卡拉OK"),
        ("ab", "啊"),
    ] {
        let out = feed(&mut s, q);
        assert_eq!(texts(&out)[0], want, "前缀/优先 {q}：{:?}", texts(&out));
        assert_eq!(out.page[0].span, Span::new(0, q.len() as u32), "{q} span");
        s.reset();
    }

    // ---- 学习：选中补全词按完整读音记码（buzhengc → 不正常 记 bu+zheng+chang），再输入置顶 ----
    let out = feed(&mut s, "buzhengc");
    let idx = out
        .page
        .iter()
        .position(|c| c.text == "不正常")
        .expect("buzhengc 应含不正常");
    let sel = s.step(Event::Select { index: idx as u16 });
    assert_eq!(commits(&sel), vec![("不正常", CommitOrigin::Candidate)]);
    let mut learned_sy: Option<Vec<u16>> = None;
    for eff in &sel.effects {
        if let Effect::Persist(b) = eff {
            learned_sy = b.entries().first().map(|en| en.syllables.clone());
        }
    }
    let want_sy: Vec<u16> = ["bu", "zheng", "chang"]
        .iter()
        .map(|x| engine_core::syllable_id(x).unwrap())
        .collect();
    assert_eq!(learned_sy.as_deref(), Some(&want_sy[..]), "前缀学习记完整读音");
    assert_eq!(user.count_of_text("不正常"), 1);
    let out = feed(&mut s, "buzhengc");
    assert_eq!(texts(&out)[0], "不正常", "学习后应置顶：{:?}", texts(&out));
    assert_eq!(out.page[0].source, CandidateSource::UserLearned);
    s.reset();

    // ---- 简繁：不完整前缀候选同样转换（shejih → 設計）----
    let mut t = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions {
            page_size: 10,
            traditional: true,
            ..SessionOptions::default()
        },
        None,
    )
    .unwrap();
    let out = feed(&mut t, "shejih");
    assert_eq!(texts(&out)[0], "設計", "前缀+简繁：{:?}", texts(&out));
    t.reset();

    // ---- 双拼不启用（既有契约）：shejih 仍为空页 ----
    let mut d = Session::new(&ws, SchemaId::new("pinyin.double.ziran"), opts, None).unwrap();
    let out = feed(&mut d, "shejih");
    assert!(out.page.is_empty(), "双拼不启用不完整前缀：{:?}", texts(&out));
}

#[test]
fn user_management_rules() {
    let Some(ws) = open_ws() else { return };
    let ni = syllable_id("ni").unwrap();
    let hao = syllable_id("hao").unwrap();
    let key = vec![ni, hao];
    let opts = SessionOptions {
        page_size: 7,
        ..SessionOptions::default()
    };

    // ---- 置顶：最高优先级分组；仅置顶表词可出；切换语义；跨会话生效 ----
    {
        let user = UserOverlay::new();
        let mut s = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user.clone()),
        )
        .unwrap();
        let out = feed(&mut s, "nihao");
        assert_eq!(texts(&out)[0], "你好");
        assert_eq!(out.page[0].source, CandidateSource::Dictionary);

        // 直接置顶词典未收录的词：仍作为最前候选出现
        assert!(user.pin(&key, "你号"));
        let out = s.user_changed();
        assert_eq!(texts(&out)[0], "你号", "置顶词应排最前：{:?}", texts(&out));
        assert_eq!(out.page[0].source, CandidateSource::UserLearned);

        // pin_candidate 切换语义：对当前置顶项再调用 = 取消置顶，立即回落到词典首候选
        let out = s.pin_candidate(0);
        assert!(!user.is_pinned(&key, "你号"));
        assert_eq!(texts(&out)[0], "你好", "取消置顶后回落：{:?}", texts(&out));

        // 选中第 2 候选“拟好”学习后前移，再置顶/取消置顶
        let pos = texts(&out)
            .iter()
            .position(|t| *t == "拟好")
            .expect("拟好应在当前页");
        let out = s.step(Event::Select { index: pos as u16 });
        assert_eq!(commits(&out), vec![("拟好", CommitOrigin::Candidate)]);
        assert_eq!(user.count_of_text("拟好"), 1);
        let out = feed(&mut s, "nihao");
        assert_eq!(texts(&out)[0], "拟好", "已学词立即前移：{:?}", texts(&out));
        assert_eq!(out.page[0].source, CandidateSource::UserLearned);
        let out = s.pin_candidate(0);
        assert!(user.is_pinned(&key, "拟好"));
        assert_eq!(texts(&out)[0], "拟好");
        // 新会话共享覆盖层：置顶即时生效
        let mut s2 = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user.clone()),
        )
        .unwrap();
        let out = feed(&mut s2, "nihao");
        assert_eq!(texts(&out)[0], "拟好");
        let out = s2.pin_candidate(0);
        assert!(!user.is_pinned(&key, "拟好"));
        assert_eq!(texts(&out)[0], "拟好", "取消置顶后仍按已学分排前");

        // 覆盖层空判定：四类全空才为空
        assert!(!user.is_empty());
        user.clear(UserClear::All);
        assert!(user.is_empty(), "全部清空后覆盖层为空");
    }

    // ---- 置顶 > 自定义短语精确命中 > 普通词条 ----
    {
        let user = UserOverlay::new();
        assert!(user.pin(&key, "你号"));
        assert!(!user.is_empty(), "仅有置顶时覆盖层不为空");
        let mut s = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user.clone()),
        )
        .unwrap();
        assert!(s.add_phrase("nihao", "短语正文").unwrap());
        let out = feed(&mut s, "nihao");
        assert_eq!(&texts(&out)[..3], &["你号", "短语正文", "你好"]);
        assert!(out.page[0].score.0 > out.page[1].score.0);
        assert!(out.page[1].score.0 > out.page[2].score.0);
        assert_eq!(out.page[1].source, CandidateSource::UserPhrase);
        assert_eq!(out.page[1].kind, CandidateKind::Phrase);
        assert_eq!(out.page[1].span, Span::new(0, 5));
        assert_eq!(out.page[1].text, "短语正文");
    }

    // ---- 自定义短语：标题/展开/多行/变量/不学习/不简繁/500 上限/入参校验 ----
    {
        let user = UserOverlay::new();
        let mut s = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user.clone()),
        )
        .unwrap();
        assert!(s.add_phrase("dz", "北京市朝阳区\\n100000").unwrap());
        assert!(
            !s.add_phrase("dz", "北京市朝阳区\n100000").unwrap(),
            "字面 \\n 与真实换行规范化后为同一短语（重复不加）"
        );
        assert_eq!(s.add_phrase("d-z", "x"), Err(PhraseError::InvalidCode));
        assert_eq!(s.add_phrase("", "x"), Err(PhraseError::InvalidCode));
        assert_eq!(s.add_phrase("dz2", ""), Err(PhraseError::InvalidText));
        let over = "字".repeat(1001);
        assert_eq!(s.add_phrase("dz3", &over), Err(PhraseError::InvalidText));

        // 无切分代码精确命中：展示标题（首行），上屏展开全文（含换行），不学习不产生 Persist
        let out = feed(&mut s, "dz");
        assert_eq!(out.page[0].text, "北京市朝阳区");
        assert_eq!(out.page[0].source, CandidateSource::UserPhrase);
        assert_eq!(out.page[0].kind, CandidateKind::Phrase);
        assert_eq!(out.page[0].span, Span::new(0, 2));
        let out = s.step(Event::Select { index: 0 });
        assert_eq!(
            commits(&out),
            vec![("北京市朝阳区\n100000", CommitOrigin::Candidate)]
        );
        assert_eq!(persist_count(&out), 0, "短语选择不学习");
        assert_eq!(user.len_entries(), 0, "短语不写用户词");
        assert!(!s.is_composing(), "选中短语消耗整串代码");

        // 同码多条按插入序（分数逐条递减 1）
        assert!(s.add_phrase("dm", "一条").unwrap());
        assert!(s.add_phrase("dm", "二条").unwrap());
        let out = feed(&mut s, "dm");
        assert_eq!(texts(&out)[0], "一条");
        assert_eq!(texts(&out)[1], "二条");
        assert_eq!(out.page[0].score.0 - 1, out.page[1].score.0);
        s.reset();

        // 标题截断（首行 >24 字符加 …）与上屏保留完整正文
        let first_line = "一二三四五六七八九十".repeat(3); // 30 字符（3 字 × 10）
        let body = format!("{first_line}\n第二行");
        assert!(s.add_phrase("cd", &body).unwrap());
        let out = feed(&mut s, "cd");
        let title = &out.page[0].text;
        assert!(title.ends_with('…'), "超长标题应截断：{title}");
        assert_eq!(title.chars().count(), 25, "24 字符 + 省略号");
        let out = s.step(Event::Select { index: 0 });
        assert_eq!(commits(&out), vec![(body.as_str(), CommitOrigin::Candidate)]);

        // 变量展开：仅注入 now 时展开；注入了时间时短语也压过日期触发词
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
        assert!(s.add_phrase("rq", "今天 {date} {time} {datetime}").unwrap());
        let out = feed(&mut s, "rq");
        let t0 = texts(&out)[0];
        assert!(t0.starts_with("今天 {date} {time}") && t0.ends_with('…'), "超长短语标题应截断：{t0}");
        assert_eq!(out.page[0].source, CandidateSource::UserPhrase);
        let out = s.step(Event::Select { index: 0 });
        assert_eq!(
            commits(&out),
            vec![("今天 2026-12-28 09:05 2026-12-28 09:05", CommitOrigin::Candidate)]
        );
        // 未注入时间时占位符原样保留
        let mut s_noctx = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user.clone()),
        )
        .unwrap();
        let out = feed(&mut s_noctx, "rq");
        let title = out.page[0].text.as_str();
        assert!(title.starts_with("今天 {date} {time}") && title.ends_with('…'), "超长短语标题应截断：{title}");
        let out = s_noctx.step(Event::Select { index: 0 });
        assert_eq!(
            commits(&out),
            vec![("今天 {date} {time} {datetime}", CommitOrigin::Candidate)]
        );

        // learn=0 不影响短语；简繁选项不转换短语字面文本
        let mut off_opts = opts;
        off_opts.learn = false;
        let mut s_off = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            off_opts,
            Some(user.clone()),
        )
        .unwrap();
        let out = feed(&mut s_off, "dz");
        assert_eq!(out.page[0].text, "北京市朝阳区");
        let out = s_off.step(Event::Select { index: 0 });
        assert_eq!(persist_count(&out), 0);
        assert_eq!(
            commits(&out),
            vec![("北京市朝阳区\n100000", CommitOrigin::Candidate)]
        );
        let mut trad_opts = opts;
        trad_opts.traditional = true;
        let mut s_trad = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            trad_opts,
            Some(user.clone()),
        )
        .unwrap();
        let out = feed(&mut s_trad, "dz");
        assert_eq!(out.page[0].text, "北京市朝阳区", "短语不做简繁转换");
        let out = s_trad.step(Event::Select { index: 0 });
        assert_eq!(
            commits(&out),
            vec![("北京市朝阳区\n100000", CommitOrigin::Candidate)]
        );

        // 500 条上限：超出丢弃最旧
        let cap = UserOverlay::new();
        for i in 0..501 {
            assert!(cap.add_phrase(&format!("p{i}"), &format!("短语{i}")).unwrap());
        }
        assert_eq!(cap.phrase_count(), 500);
        assert!(cap.phrases_for("p0").is_empty(), "超 500 丢最旧");
        assert_eq!(cap.phrases_for("p500"), vec!["短语500".to_string()]);
    }

    // ---- 删除墓碑：不复活、重学恢复、同时移除已学/置顶、清空 ----
    {
        let user = UserOverlay::new();
        let mut s = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user.clone()),
        )
        .unwrap();
        let out = feed(&mut s, "nihao");
        assert_eq!(texts(&out)[0], "你好");
        let out = s.erase_candidate(0);
        assert!(user.is_erased(&key, "你好"));
        assert!(
            !texts(&out).iter().any(|t| *t == "你好"),
            "删除后词典词不再出现：{:?}",
            texts(&out)
        );
        // 同一覆盖层的新会话也不复活
        let mut s2 = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user.clone()),
        )
        .unwrap();
        let out = feed(&mut s2, "nihao");
        assert!(!texts(&out).iter().any(|t| *t == "你好"));

        // 重新学习清除墓碑：恢复为已学词置前
        assert_eq!(user.record(&key, "你好", 1), 1);
        assert!(!user.is_erased(&key, "你好"));
        let out = s.user_changed();
        assert_eq!(texts(&out)[0], "你好");
        assert_eq!(out.page[0].source, CandidateSource::UserLearned);

        // 删除同时移除已学与置顶
        assert!(user.record(&key, "你号", 2) >= 1);
        assert!(user.pin(&key, "你号"));
        assert!(user.erase(&key, "你号"));
        assert!(user.is_erased(&key, "你号"));
        assert!(!user.is_pinned(&key, "你号"));
        assert_eq!(user.count_of_text("你号"), 0);

        // 清空各类
        assert_eq!(user.clear(UserClear::Erased), 1, "清墓碑条数");
        assert!(!user.is_erased(&key, "你号"));
        assert!(user.record(&key, "你号", 2) >= 1);
        assert!(user.pin(&key, "你号"));
        assert!(user.add_phrase("aa", "文本").unwrap());
        assert_eq!(user.clear(UserClear::Pinned), 1);
        assert_eq!(user.pin_count(), 0);
        assert_eq!(user.clear(UserClear::Phrases), 1);
        assert_eq!(user.phrase_count(), 0);
        let learned_before = user.len_entries();
        assert!(learned_before >= 2);
        assert_eq!(user.clear(UserClear::Learned), learned_before);
        assert_eq!(user.len_entries(), 0);
        assert_eq!(user.clear(UserClear::All), 0);
        assert!(user.is_empty());

        // Session::clear_user 即时生效
        let user6 = UserOverlay::new();
        let mut s6 = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user6.clone()),
        )
        .unwrap();
        let out = feed(&mut s6, "nihao");
        let pos = texts(&out)
            .iter()
            .position(|t| *t == "拟好")
            .expect("拟好应在当前页");
        s6.step(Event::Select { index: pos as u16 });
        assert!(s6.add_phrase("dz", "地址").unwrap());
        user6.pin(&key, "你号");
        user6.erase(&key, "你好");
        let out = s6.clear_user(UserClear::Pinned);
        assert_eq!(user6.pin_count(), 0);
        assert_eq!(out.error, None);
        s6.clear_user(UserClear::Phrases);
        assert_eq!(user6.phrase_count(), 0);
        s6.clear_user(UserClear::Erased);
        assert_eq!(user6.erased_count(), 0);
        s6.clear_user(UserClear::Learned);
        assert_eq!(user6.len_entries(), 0);
        s6.clear_user(UserClear::All);
        assert!(user6.is_empty());
    }

    // ---- TSV v1：导出/导入/幂等/往返逐字节一致/坏行跳过/会话即时生效 ----
    {
        let user = UserOverlay::new();
        let s = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user.clone()),
        )
        .unwrap();
        assert!(user.record(&key, "拟好", 1) == 1);
        assert!(user.pin(&key, "你号"));
        assert!(user.erase(&key, "你好"));
        assert!(user.add_phrase("dz", "北京市朝阳区\\n100000").unwrap());
        let tsv = s.export_user_tsv();
        assert!(tsv.starts_with("# Zime 引擎用户层 TSV v1"));
        assert!(tsv.contains("kind\ttext\tcode\tcount\n"));
        assert!(tsv.contains("word\t拟好\tni hao\t1\n"));
        assert!(tsv.contains("pin\t你号\tni hao\t0\n"));
        assert!(tsv.contains("erase\t你好\tni hao\t0\n"));
        assert!(tsv.contains("phrase\t北京市朝阳区\\n100000\tdz\t0\n"));

        let v = UserOverlay::new();
        let r = v.import_tsv(&tsv).unwrap();
        assert_eq!(
            (r.words, r.pins, r.erased, r.phrases, r.skipped),
            (1, 1, 1, 1, 0)
        );
        assert_eq!(r.imported(), 4);
        assert_eq!(v.count_of_text("拟好"), 1);
        assert!(v.is_pinned(&key, "你号"));
        assert!(v.is_erased(&key, "你好"));
        assert_eq!(v.phrases_for("dz"), vec!["北京市朝阳区\n100000".to_string()]);
        assert_eq!(v.export_tsv(), tsv, "导入-导出逐字节一致");
        // 再导入一次（幂等）：导出仍逐字节一致
        let r2 = v.import_tsv(&tsv).unwrap();
        assert_eq!(r2.skipped, 0);
        assert_eq!(v.export_tsv(), tsv, "重复导入不改变结果");
        assert_eq!(v.count_of_text("拟好"), 1, "word 次数取较大值");

        // 坏行/未知 kind/非法音节/非法短语跳过；缺省 count=1；全注释 Err
        let w = UserOverlay::new();
        let bad = "# 注释\nkind\ttext\tcode\tcount\n\
                   word\t坏\tbadsyll\t1\n\
                   onlyone\n\
                   bad\tX\tni hao\t0\n\
                   word\t好\tni hao\n\
                   phrase\t地址\tdz\t0\n\
                   phrase\t坏\td-z\t0\n";
        let r = w.import_tsv(bad).unwrap();
        assert_eq!((r.words, r.pins, r.erased, r.phrases), (1, 0, 0, 1));
        assert_eq!(r.skipped, 4);
        assert_eq!(w.count_of_text("好"), 1, "缺省 count=1");
        assert!(w.import_tsv("# 只有注释\n\n").is_err());

        // 会话内导入即时生效（当前输入重算候选流）
        let user8 = UserOverlay::new();
        let mut s8 = Session::new(
            &ws,
            SchemaId::new("pinyin.full"),
            opts,
            Some(user8.clone()),
        )
        .unwrap();
        let out = feed(&mut s8, "nihao");
        assert_eq!(texts(&out)[0], "你好");
        let r = s8
            .import_user_tsv(
                "kind\ttext\tcode\tcount\npin\t你号\tni hao\t0\nphrase\t测试短语\tdz\t0\n",
            )
            .unwrap();
        assert_eq!((r.pins, r.phrases, r.skipped), (1, 1, 0));
        let out = s8.step(Event::Page { delta: 0 });
        assert_eq!(texts(&out)[0], "你号", "导入置顶词即时成为首候选");
        assert!(s8.export_user_tsv().contains("phrase\t测试短语\tdz\t0\n"));
        assert!(s8.import_user_tsv("# 空导入\n").is_err());
    }
}

/// api-v0 §8 不变量 2：整串匹配的规则候选（日期/符号/Emoji/英文与混输/自定义短语，
/// 以及无拼音切分时的简拼、纠错兜底词条）`span.end == raw.len()`（字节长）；
/// 其余走拼音切分的候选 `span.end <= 规范音节数`。
/// 防回归：单字母无拼音切分（`h`/`j`）时英文前缀候选的 span 为字节长 1，不是 0。
#[test]
fn candidate_span_invariants_match_source_semantics() {
    let Some(ws) = open_ws() else {
        return;
    };
    let codec_of = |schema: &str| match schema {
        "pinyin.double.ziran" => CodecKind::DoublePinyinZiran,
        "pinyin.double.ms" => CodecKind::DoublePinyinMs,
        "pinyin.double.xiaohe" => CodecKind::DoublePinyinXiaohe,
        _ => CodecKind::Full,
    };
    const RAW_CASES: [&str; 11] = [
        "h", "j", "z", "qb", "si", "rq", "ok", "shejih", "nihao", "sr", "zhongguo",
    ];
    for schema in [
        "pinyin.full",
        "pinyin.double.ziran",
        "pinyin.double.ms",
        "pinyin.double.xiaohe",
    ] {
        let codec = codec_of(schema);
        for raw in RAW_CASES {
            let mut opts = SessionOptions::default();
            opts.page_size = 10;
            let mut s = Session::new(&ws, SchemaId::new(schema), opts, None).unwrap();
            let out = feed(&mut s, raw);
            let shown = out.preedit.as_ref().map(|p| p.raw.as_str()).unwrap_or("");
            assert_eq!(shown, raw);
            let raw_bytes = shown.len() as u32;
            let syl_max = engine_core::pinyin::codec::segment_for(codec, shown, 8)
                .iter()
                .map(|p| p.ids.len() as u32)
                .max()
                .unwrap_or(0);
            let mut seen = std::collections::HashSet::new();
            for c in &out.page {
                assert!(
                    seen.insert(c.text.as_str()),
                    "{schema} {raw} 页内文本重复：{:?}",
                    c.text
                );
                assert_eq!(c.span.start, 0, "{schema} {raw} {:?}", c.text);
                assert!(c.span.end > 0, "{schema} {raw} {:?}", c.text);
                let byte_span = syl_max == 0
                    || matches!(
                        c.kind,
                        CandidateKind::Phrase
                            | CandidateKind::English
                            | CandidateKind::Symbol
                            | CandidateKind::Emoji
                            | CandidateKind::Date
                            | CandidateKind::Number
                            | CandidateKind::Other
                    )
                    || matches!(
                        c.source,
                        CandidateSource::UserPhrase
                            | CandidateSource::EnglishLexicon
                            | CandidateSource::DateRule
                            | CandidateSource::SymbolTable
                            | CandidateSource::EmojiTable
                    );
                if byte_span {
                    assert_eq!(
                        c.span.end, raw_bytes,
                        "{schema} {raw} 整串候选 {:?} span={:?}",
                        c.text, c.span
                    );
                } else {
                    assert!(
                        c.span.end <= syl_max,
                        "{schema} {raw} 拼音候选 {:?} span.end {} > 音节数 {syl_max}",
                        c.text,
                        c.span.end
                    );
                }
            }
            if codec == CodecKind::Full && (raw == "h" || raw == "j") {
                // 单字母先给常用汉字（single_letter_candidates），英文前缀补全顺延到后续页：
                // 逐页收集整条流，断言有常用汉字、有英文前缀候选（span 整串），且汉字在前。
                let mut stream = out.page.clone();
                let mut cur = out.clone();
                while cur.page_info.has_next {
                    cur = s.step(Event::Page { delta: 1 });
                    stream.extend(cur.page.iter().cloned());
                }
                let first_cjk = stream.iter().position(|c| {
                    c.source == CandidateSource::Dictionary
                        && c.kind == CandidateKind::SingleChar
                        && c.span == Span::new(0, raw_bytes)
                });
                let eng_idx = stream.iter().position(|c| {
                    c.source == CandidateSource::EnglishLexicon
                        && c.span == Span::new(0, raw_bytes)
                });
                assert!(
                    first_cjk.is_some(),
                    "全拼单字母 {raw} 应有常用汉字候选"
                );
                let eng_idx = eng_idx.unwrap_or_else(|| {
                    panic!("全拼单字母 {raw} 应有英文前缀候选且 span=(0, {raw_bytes})")
                });
                assert!(
                    first_cjk.unwrap() < eng_idx,
                    "全拼单字母 {raw} 常用汉字应排在英文前缀候选之前"
                );
            }
        }
    }
}

#[test]
fn single_letter_cjk_rules() {
    let Some(ws) = open_ws() else { return };
    // 全拼单字母：除 i/u/v（拼音没有这些音节首字母）外，23 个字母都应给出常用汉字，
    // 且汉字在前、英文前缀补全在后（single_letter_candidates / SINGLE_LETTER_BOOST）。
    for b in b'a'..=b'z' {
        let raw = (b as char).to_string();
        let mut s = new_session(&ws, 10);
        let out = feed(&mut s, &raw);
        let expect_cjk = !matches!(raw.as_str(), "i" | "u" | "v");
        let has_cjk = out.page.iter().any(|c| {
            c.source == CandidateSource::Dictionary
                && c.kind == CandidateKind::SingleChar
                && c.span == Span::new(0, 1)
        });
        assert_eq!(has_cjk, expect_cjk, "单字母 {raw} 首页汉字候选");
        if !expect_cjk {
            continue;
        }
        assert!(
            out.page[0].kind == CandidateKind::SingleChar
                && out.page[0].source == CandidateSource::Dictionary,
            "单字母 {raw} 首项应为常用汉字：{:?}",
            texts(&out)
        );
        // 首页汉字条数与词典单字数量一致（a/e/o 等单音节字母单字较少，不强求 ≥5）；
        // 至少字典本身能给出的汉字都应排在英文前缀之前。
        assert!(
            out.page
                .iter()
                .all(|c| c.kind == CandidateKind::SingleChar
                    || c.source != CandidateSource::Dictionary),
            "单字母 {raw} 不应混入非单字词典词：{:?}",
            texts(&out)
        );
        // 整条流：所有汉字单字排在英文前缀之前，英文前缀 span 仍为整串
        let mut stream = out.page.clone();
        let mut cur = out.clone();
        while cur.page_info.has_next {
            cur = s.step(Event::Page { delta: 1 });
            stream.extend(cur.page.iter().cloned());
        }
        let first_eng = stream
            .iter()
            .position(|c| c.source == CandidateSource::EnglishLexicon);
        let last_cjk = stream.iter().rposition(|c| {
            c.source == CandidateSource::Dictionary && c.kind == CandidateKind::SingleChar
        });
        if let (Some(e), Some(c)) = (first_eng, last_cjk) {
            assert!(c < e, "单字母 {raw} 常用汉字应排在英文前缀之前");
            assert_eq!(stream[e].span, Span::new(0, 1));
        }
        assert!(out.page.iter().all(|c| c.span == Span::new(0, 1)));
    }
    // 学习口径：单字母选汉字按该字完整音节记码（b 首选「把」→ ba），不按字母 b 记码。
    let user = UserOverlay::new();
    let mut opts = SessionOptions::default();
    opts.page_size = 10;
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts, Some(user.clone())).unwrap();
    let out = feed(&mut s, "b");
    assert_eq!(out.page[0].text, "把");
    let sel = s.step(Event::Select { index: 0 });
    let mut recorded: Option<Vec<u16>> = None;
    for e in &sel.effects {
        if let Effect::Persist(batch) = e {
            assert_eq!(batch.entries().len(), 1);
            assert_eq!(batch.entries()[0].text, "把");
            recorded = Some(batch.entries()[0].syllables.clone());
        }
    }
    assert_eq!(recorded, Some(vec![syllable_id("ba").unwrap()]));
}

#[test]
fn tool_rules_route_and_input_gating() {
    let Some(ws) = open_ws() else { return };
    let opts10 = || {
        let mut o = SessionOptions::default();
        o.page_size = 10;
        o
    };
    let now = ExternalContext {
        now: Some(CivilTime {
            year: 2026,
            month: 12,
            day: 30,
            hour: 9,
            minute: 0,
            second: 0,
            weekday: 3,
        }),
        utc_offset_minutes: 480,
    };

    // 金额大写：`rmb` + 数字 → 4 条（数字小写/大写、金额小写/大写），tool/number、整串 span。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out = feed(&mut s, "rmb1234");
    assert_eq!(
        &texts(&out)[..4],
        &[
            "一千二百三十四",
            "壹仟贰佰叁拾肆",
            "一千二百三十四元整",
            "壹仟贰佰叁拾肆元整"
        ]
    );
    for c in &out.page[..4] {
        assert_eq!(c.source, CandidateSource::ToolRule);
        assert_eq!(c.kind, CandidateKind::Number);
        assert_eq!(c.span, Span::new(0, 7));
    }
    assert_eq!(out.page[0].comment.as_deref(), Some("〔数字小写〕"));
    let sel = s.step(Event::Select { index: 0 });
    assert_eq!(
        commits(&sel),
        vec![("一千二百三十四", CommitOrigin::Candidate)]
    );
    assert_eq!(persist_count(&sel), 0, "工具候选不写入用户层");

    // 旧式 R/r + 数字（大写经小写化）：R123.45 小数金额四类齐全。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out = feed(&mut s, "R123.45");
    assert_eq!(out.page[0].text, "一百二十三点四五");
    assert_eq!(out.page[1].text, "壹佰贰拾叁点肆伍");
    assert_eq!(out.page[2].text, "一百二十三元四角五分");
    assert_eq!(out.page[3].text, "壹佰贰拾叁元肆角伍分");

    // 计算器：cc + 表达式 → 结果 / 原式=结果；无数字函数表达式也可求值。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out = feed(&mut s, "cc1+2*3");
    assert_eq!(&texts(&out)[..2], &["7", "1+2*3=7"]);
    assert_eq!(out.page[0].source, CandidateSource::ToolRule);
    s.reset();
    let out = feed(&mut s, "ccln(e)");
    assert_eq!(&texts(&out)[..2], &["1", "ln(e)=1"]);
    // 未完成表达式：含工具字符且未命中 → 空流（不回落拼音/英文）。
    s.reset();
    let out = feed(&mut s, "cc1+");
    assert!(texts(&out).is_empty(), "未完成表达式应空流：{:?}", texts(&out));

    // Unicode：u/U + 十六进制（≥2 位）。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out = feed(&mut s, "u4f60");
    assert_eq!(texts(&out), vec!["你"]);
    assert_eq!(out.page[0].comment.as_deref(), Some("U+4F60"));
    assert_eq!(out.page[0].kind, CandidateKind::Symbol);
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    assert_eq!(texts(&feed(&mut s, "U4F60")), vec!["你"]);
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    assert!(texts(&feed(&mut s, "u0001")).is_empty(), "控制字符不产出");

    // 农历：nl 今日（需注入时间）、nl+YYYYMMDD 指定日、N+YYYYMMDD 旧式兼容。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    s.set_context(now);
    let out = feed(&mut s, "nl");
    assert_eq!(out.page[0].text, "丙午马年十一月廿二");
    assert_eq!(out.page[0].comment.as_deref(), Some("星期三"));
    assert_eq!(out.page[0].kind, CandidateKind::Date);
    s.reset();
    let out = feed(&mut s, "nl20261230");
    assert_eq!(out.page[0].text, "丙午马年十一月廿二");
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    s.set_context(now);
    assert_eq!(texts(&feed(&mut s, "N20261230"))[0], "丙午马年十一月廿二");
    // 未注入时间：nl 不产出农历（回落普通英文/拼音路径，不空流）。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out = feed(&mut s, "nl");
    assert!(out.page.iter().all(|c| c.source != CandidateSource::ToolRule));

    // UUID：uuid 首项为工具 UUID v4（36 位小写 8-4-4-4-12），tool/other。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out = feed(&mut s, "uuid");
    let u = out.page[0].text.as_str();
    assert_eq!(u.len(), 36);
    assert_eq!(out.page[0].source, CandidateSource::ToolRule);
    assert_eq!(out.page[0].kind, CandidateKind::Other);
    let parts: Vec<&str> = u.split('-').collect();
    assert_eq!(
        parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
        vec![8, 4, 4, 4, 12]
    );
    assert!(u.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
    assert!(u.bytes().all(|b| !b.is_ascii_uppercase()));
    assert_eq!(u.as_bytes()[14], b'4');
    assert!(matches!(u.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
    // 同一输入停留期间 UUID 稳定：改每页条数触发重算，首项不变。
    let before = out.page[0].text.clone();
    let out = s.set_option(OptionChange::PageSize(9));
    assert_eq!(out.page[0].text, before);
    // 新会话重新进入 uuid → 生成新值。
    let mut s2 = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out2 = feed(&mut s2, "uuid");
    assert_ne!(out2.page[0].text, before, "新会话应重新生成 UUID");

    // 输入门控：非工具态下数字/符号仍 Beep（ni!、nihao1 等既有行为不变）。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out = s.step(Event::Text(Arc::from("1")));
    assert!(out.effects.iter().any(|e| matches!(e, Effect::Beep)));
    assert!(out.preedit.is_none());
    let _ = feed(&mut s, "ni");
    for ch in ["!", "1", "/", "^", "(", ")", "."] {
        let out = s.step(Event::Text(Arc::from(ch)));
        assert!(
            out.effects.iter().any(|e| matches!(e, Effect::Beep)),
            "非工具态 {ch:?} 应 Beep"
        );
        assert_eq!(out.preedit.as_ref().unwrap().raw, "ni");
    }
    // 工具态放行：rmb 后可键入数字，组串逐字推进到 rmb1。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let _ = feed(&mut s, "rmb");
    let out = s.step(Event::Text(Arc::from("1")));
    assert!(out.effects.iter().all(|e| !matches!(e, Effect::Beep)));
    assert_eq!(out.preedit.as_ref().unwrap().raw, "rmb1");
    // 工具态表达式可含运算符。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let _ = feed(&mut s, "cc");
    for ch in ["1", "+", "2", "*", "(", "3", ")"] {
        let out = s.step(Event::Text(Arc::from(ch)));
        assert!(
            out.effects.iter().all(|e| !matches!(e, Effect::Beep)),
            "工具态 {ch:?} 不应 Beep"
        );
    }
    assert_eq!(
        s.step(Event::Text(Arc::from("1"))).preedit.as_ref().unwrap().raw,
        "cc1+2*(3)1"
    );
}

#[test]
fn user_time_decay_and_negative_feedback() {
    let Some(ws) = open_ws() else { return };
    let now = CivilTime {
        year: 2026,
        month: 12,
        day: 30,
        hour: 9,
        minute: 0,
        second: 0,
        weekday: 3,
    };
    let now2 = CivilTime {
        year: 2028,
        month: 12,
        day: 30,
        ..now
    };
    let day = engine_core::user::civil_day(&now);
    let ni = syllable_id("ni").unwrap();
    let hao = syllable_id("hao").unwrap();
    let ni_hao = vec![ni, hao];
    let mut opts = SessionOptions::default();
    opts.page_size = 10;

    // 负反馈：用户层高频「拟好」压过词典「你好」；选「你好」后「拟好」被记一次跳过。
    let user = UserOverlay::new();
    user.record_at(&ni_hao, "拟好", 2, day);
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts, Some(user.clone())).unwrap();
    s.set_context(ExternalContext {
        now: Some(now),
        utc_offset_minutes: 480,
    });
    let out = feed(&mut s, "nihao");
    assert_eq!(out.page[0].text, "拟好", "已学词应排在词典前：{:?}", texts(&out));
    let pos = out
        .page
        .iter()
        .position(|c| c.text == "你好")
        .expect("候选里应有「你好」");
    assert!(pos > 0, "「你好」应排在「拟好」之后");
    let sel = s.step(Event::Select { index: pos as u16 });
    assert_eq!(
        commits(&sel),
        vec![("你好", CommitOrigin::Candidate)],
        "应提交所选「你好」"
    );
    let recs = user.lookup(&ni_hao);
    let ni_hao_rec = recs.iter().find(|r| r.text == "拟好").unwrap();
    assert_eq!(ni_hao_rec.neg, 1, "被跳过的已学词应记一次负反馈");
    let hello = recs.iter().find(|r| r.text == "你好").unwrap();
    assert_eq!(hello.count, 1, "所选词应学习一次");
    assert_eq!(hello.last_used_days, day, "选词应写入最后使用日");
    // 再输入同码：所选「你好」升到首位（被跳过的「拟好」分数下降）。
    let out = feed(&mut s, "nihao");
    assert_eq!(
        out.page[0].text,
        "你好",
        "选中并负反馈后「你好」应升首位：{:?}",
        texts(&out)
    );

    // 时间衰减：换到两年后，旧学词的有效基线分应下降（此时会话按新 now 刷新）。
    let before = user
        .lookup(&ni_hao)
        .iter()
        .find(|r| r.text == "你好")
        .unwrap()
        .score_base();
    s.set_context(ExternalContext {
        now: Some(now2),
        utc_offset_minutes: 480,
    });
    let _ = s.user_changed();
    let after_recs = user.lookup(&ni_hao);
    let after = after_recs
        .iter()
        .find(|r| r.text == "你好")
        .unwrap()
        .score_base();
    assert!(
        after < before,
        "时间衰减后用户词基线分应下降：before={before} after={after}"
    );
    assert_eq!(
        after_recs[0].decay_permille,
        engine_core::user::decay_permille(day, engine_core::user::civil_day(&now2)),
        "衰减系数应与当前时间同步"
    );

    // 弱记录（旧 userfreq 单字降权）不改变词典单字默认首位。
    let mut s0 = Session::new(&ws, SchemaId::new("pinyin.full"), opts, None).unwrap();
    let base_first = feed(&mut s0, "ni").page[0].text.clone();
    let weak_user = UserOverlay::new();
    weak_user.merge_record_weak(&[ni], "妮", 5000);
    let mut sw = Session::new(&ws, SchemaId::new("pinyin.full"), opts, Some(weak_user)).unwrap();
    let out = feed(&mut sw, "ni");
    assert_eq!(
        out.page[0].text, base_first,
        "弱单字记录不应压过词典单字默认排序：{:?}",
        texts(&out)
    );
}

#[test]
fn date_time_calendar_triggers_and_uppercase() {
    let Some(ws) = open_ws() else { return };
    let opts10 = || {
        let mut o = SessionOptions::default();
        o.page_size = 10;
        o
    };
    let now = ExternalContext {
        now: Some(CivilTime {
            year: 2026,
            month: 12,
            day: 30,
            hour: 9,
            minute: 7,
            second: 4,
            weekday: 3,
        }),
        utc_offset_minutes: 480,
    };

    // RQ（大写）：小写化后命中日期触发词，首项为 yyyy-MM-dd，多格式齐全。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    s.set_context(now);
    let out = feed(&mut s, "RQ");
    let t = texts(&out);
    assert_eq!(t[0], "2026-12-30", "RQ top1：{:?}", t);
    assert_eq!(out.page[0].source, CandidateSource::DateRule);
    assert_eq!(out.page[0].kind, CandidateKind::Date);
    for want in [
        "2026-12-30",
        "2026/12/30",
        "2026.12.30",
        "20261230",
        "2026年12月30日",
        "2026年12月30日 星期三",
    ] {
        assert!(t.contains(&want), "RQ 缺格式 {want}: {:?}", t);
    }

    // SJ（大写）：24 小时制与 12 小时制并存。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    s.set_context(now);
    let out = feed(&mut s, "SJ");
    let t = texts(&out);
    assert_eq!(t[0], "09:07", "SJ top1：{:?}", t);
    for want in [
        "09:07",
        "09:07:04",
        "早上 09:07",
        "09:07 AM",
        "早上 9:07",
        "9:07 AM",
    ] {
        assert!(t.contains(&want), "SJ 缺格式 {want}: {:?}", t);
    }

    // RL（大写）：今日日历卡 + 月历。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    s.set_context(now);
    let out = feed(&mut s, "RL");
    let t = texts(&out);
    assert_eq!(
        t[0], "2026年12月30日 星期三 农历十一月廿二",
        "RL top1：{:?}",
        t
    );
    assert_eq!(out.page[0].source, CandidateSource::ToolRule);
    assert_eq!(out.page[0].comment.as_deref(), Some("丙午马年十一月廿二"));
    assert!(
        t.iter()
            .any(|x| x.starts_with("2026年12月\n日　一　二　三　四　五　六\n")),
        "RL 月历：{:?}",
        t
    );

    // rl + 指定日 / 指定月（不依赖注入时间）。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out = feed(&mut s, "rl20261230");
    assert_eq!(texts(&out)[0], "2026年12月30日 星期三 农历十一月廿二");
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let out = feed(&mut s, "rl202603");
    assert_eq!(texts(&out)[0], "2026年3月 共31天");
    assert_eq!(
        out.page[0].comment.as_deref(),
        Some("1日星期日 · 31日星期二")
    );

    // 工具输入门控：rl 后可继续键入日期数字（不 Beep）。
    let mut s = Session::new(&ws, SchemaId::new("pinyin.full"), opts10(), None).unwrap();
    let _ = feed(&mut s, "rl");
    let out = s.step(Event::Text(Arc::from("2")));
    assert!(out.effects.iter().all(|e| !matches!(e, Effect::Beep)));
    assert_eq!(out.preedit.as_ref().unwrap().raw, "rl2");
}
