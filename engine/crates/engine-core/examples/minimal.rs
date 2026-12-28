//! 最小嵌入示例：打开工作区 → 建会话 → 逐键输入 → 翻页/选项热更新 → 选词提交 → 处理 Effect。
//!
//! 运行（在 `engine/` 目录下）：
//!   cargo run --release -p engine-core --example minimal -- --data <编译产物目录> [nihao]
//!
//! 可选参数：`--data <dir>`（必填，`engine-compiler build` 的 `--out` 目录）、
//! `--schema pinyin.full|pinyin.double.ziran|pinyin.double.ms|pinyin.double.xiaohe`、
//! `--page 1..=10`、`--traditional`、`--emoji`、`--fuzzy zh-z,ch-c`，
//! 末尾一个位置参数为要输入的键串（默认 `nihao`）。
//!
//! 宿主侧需要做的事：把按键翻译成 `Event`（本示例把每个字符作为 `Event::Text`），
//! 显示返回的 `preedit` 与 `page`，消费 `effects`（`Commit` 写进文本服务、`Persist` 异步落盘）。

use std::sync::Arc;

use engine_core::types::{
    Effect, Event, FuzzyMask, OptionChange, SchemaId, SessionOptions, StepOutput,
};
use engine_core::{Session, Workspace};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data: Option<String> = None;
    let mut schema = "pinyin.full".to_string();
    let mut opts = SessionOptions::default();
    let mut text = "nihao".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--data" => {
                i += 1;
                data = args.get(i).cloned();
            }
            "--schema" => {
                i += 1;
                schema = args.get(i).cloned().unwrap_or_default();
            }
            "--page" => {
                i += 1;
                let n: u16 = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(7);
                opts.page_size = n.clamp(1, 10);
            }
            "--traditional" => opts.traditional = true,
            "--emoji" => opts.emoji = true,
            "--fuzzy" => {
                i += 1;
                let spec = args.get(i).map(|s| s.as_str()).unwrap_or("");
                opts.fuzzy = FuzzyMask::parse(spec).map_err(|e| format!("--fuzzy 非法：{e}"))?;
            }
            "--help" | "-h" => {
                print_usage();
                return Ok(());
            }
            other if !other.starts_with('-') => text = other.to_string(),
            other => return Err(format!("未知参数：{other}").into()),
        }
        i += 1;
    }
    let data = data
        .ok_or("缺少 --data <编译产物目录>：先运行 engine-compiler build --source <词库源> --out <目录>")?;

    // 1) 打开工作区：校验 manifest 并 mmap 词库（不复制词典；Workspace 只读、可跨线程共享）。
    let ws = Workspace::open(std::path::Path::new(&data))?;
    let ver = ws.data_version();
    let hash: String = ver.hash.iter().take(6).map(|b| format!("{b:02x}")).collect();
    println!(
        "工作区就绪：{} 个方案，数据格式 v{}，内容哈希 {}…",
        ws.schemas().len(),
        ver.format,
        hash
    );

    // 2) 建会话：绑定一个方案 + 选项（页大小 / 模糊音 / 简繁 / Emoji / 学习等）。
    let mut session = Session::new(&ws, SchemaId::new(&schema), opts, None)?;

    // 3) 逐键输入：每个字符是一条 Event::Text；候选窗显示返回的 preedit 与 page。
    for ch in text.chars() {
        let out = session.step(Event::Text(Arc::from(ch.to_string().as_str())));
        show(&out);
    }

    // 4) 选项热更新：不重置当前组字，立即返回新快照（这里把页大小设成同一值，仅作演示）。
    let out = session.set_option(OptionChange::PageSize(opts.page_size));
    handle_effects(&out);

    // 5) 选并提交：Select 选中当前页某一项，Commit 取当前选中项（或分页最后的状态）上屏。
    let out = session.step(Event::Select { index: 0 });
    handle_effects(&out);
    let out = session.step(Event::Commit);
    handle_effects(&out);

    println!("提交后仍在组字：{}", session.is_composing());
    Ok(())
}

fn print_usage() {
    println!(
        "用法：cargo run --release -p engine-core --example minimal -- --data <dir> [--schema <id>] [--page N] [--traditional] [--emoji] [--fuzzy <组>] [键串]"
    );
}

/// 打印预编辑与当前页候选（宿主实际应把 `page` 渲染进候选窗）。
fn show(out: &StepOutput) {
    if let Some(p) = &out.preedit {
        let segs: Vec<&str> = p.segments.iter().map(|s| s.display.as_str()).collect();
        println!("预编辑：{}（分段 {}，光标 {}）", p.raw, segs.join("'"), p.cursor);
    }
    println!(
        "第 {} 页（前页={} 后页={}，本页 {} 项）",
        out.page_info.index + 1,
        out.page_info.has_prev,
        out.page_info.has_next,
        out.page.len()
    );
    for (i, c) in out.page.iter().enumerate() {
        let mark = if i as u16 == out.selected { ">" } else { " " };
        let comment = c
            .comment
            .as_deref()
            .map(|x| format!("  // {x}"))
            .unwrap_or_default();
        println!("{mark} {} {}  [{:?}]{comment}", i, c.text, c.source);
    }
    if let Some(err) = &out.error {
        eprintln!("引擎错误：{err:?}");
    }
}

/// 消费 `Effect`：宿主把 `Commit` 写入文本服务、把 `Persist` 交给用户层存储异步落盘。
fn handle_effects(out: &StepOutput) {
    for eff in &out.effects {
        match eff {
            Effect::Commit { text, .. } => println!("上屏：{text}"),
            Effect::Persist(batch) => {
                println!("学习批次：{} 条（宿主负责写入用户层）", batch.entries().len());
                for e in batch.entries() {
                    println!("  学习 {} 音节={:?} 累计次数={}", e.text, e.syllables, e.weight);
                }
            }
            Effect::Beep => println!("响铃"),
            // Effect 为 #[non_exhaustive]，将来新增效果时这里兜底忽略。
            _ => {}
        }
    }
}
