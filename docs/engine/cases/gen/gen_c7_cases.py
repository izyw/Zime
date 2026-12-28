#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C7（双拼三方案）查询用例并追加到 query.tsv 的 C7 块。

口径见 docs/engine/bench-cases.md §2 C7、§4 第 4 条：
- 输入键串由**独立 Python 双拼编码器** `shuangpin_codec.py` 生成（直接解析 rime 方案
  `speller/algebra` 推导，不读引擎产物；内置三方案人工键位抽查表，自检通过才生成）；
- 期望文本为人工定值（常用词/整句/零声母/`ü`/简拼）；不从引擎输出抄写；
- 三方案（自然码/微软/小鹤）各 ≥80 条，覆盖常用词、整句、零声母、`ü`、简拼；
- `require=top1` 占比 ≥60%；跑 engine-cli batch 全部通过后才写回 query.tsv
  （已存在 `q-c7-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c7_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
"""
import argparse
import json
import os
import pathlib
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import shuangpin_codec as sp  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[4]  # zime/
ENGINE = ROOT / "engine"
CASES = ROOT / "docs" / "engine" / "cases"
QUERY = CASES / "query.tsv"
DEFAULT_CLI = ENGINE / "target" / "release" / "engine-cli.exe"  # 或 CARGO_TARGET_DIR
HEADER = "id\tcat\tschema\toptions\tinput\texpect\trequire\tnote"

SCHEMES = [
    ("pinyin.double.ziran", "ziran", "自然码"),
    ("pinyin.double.ms", "ms", "微软"),
    ("pinyin.double.xiaohe", "xiaohe", "小鹤"),
]

# (pinyin, raw, expect, require, note)
# pinyin：空格分隔的规范拼音音节（由独立编码器编码为各方案键串）；raw 非空时直接用 raw 作输入（简拼兜底）。
ROWS = [
    # ---- A. 常用词（46） ----
    ("ni hao", None, "你好", "top1", "常用词"),
    ("zhong guo", None, "中国", "top1", "常用词"),
    ("bei jing", None, "北京", "top1", "常用词"),
    ("shang hai", None, "上海", "top1", "常用词"),
    ("wo men", None, "我们", "top1", "常用词"),
    ("ni men", None, "你们", "top1", "常用词"),
    ("ta men", None, "他们", "top1", "常用词"),
    ("zi ji", None, "自己", "top1", "常用词"),
    ("shen me", None, "什么", "top1", "常用词"),
    ("wei shen me", None, "为什么", "top1", "常用词"),
    ("zen me yang", None, "怎么样", "top1", "常用词"),
    ("jin tian", None, "今天", "top1", "常用词"),
    ("ming tian", None, "明天", "top1", "常用词"),
    ("xian zai", None, "现在", "top1", "常用词"),
    ("shi jian", None, "时间", "top1", "常用词"),
    ("peng you", None, "朋友", "top1", "常用词"),
    ("lao shi", None, "老师", "top1", "常用词"),
    ("xue sheng", None, "学生", "top1", "常用词"),
    ("xue xiao", None, "学校", "top1", "常用词"),
    ("gong zuo", None, "工作", "top1", "常用词"),
    ("sheng huo", None, "生活", "top1", "常用词"),
    ("dian ying", None, "电影", "top1", "常用词"),
    ("yin yue", None, "音乐", "top1", "常用词"),
    ("shou ji", None, "手机", "top1", "常用词"),
    ("dian nao", None, "电脑", "top1", "常用词"),
    ("wang luo", None, "网络", "top1", "常用词"),
    ("ruan jian", None, "软件", "top1", "常用词"),
    ("cheng xu", None, "程序", "top1", "常用词"),
    ("wen ti", None, "问题", "top1", "常用词"),
    ("fang fa", None, "方法", "top1", "常用词"),
    ("jie guo", None, "结果", "top1", "常用词"),
    ("yuan yin", None, "原因", "top1", "常用词"),
    ("xu yao", None, "需要", "top1", "常用词"),
    ("ke neng", None, "可能", "top1", "常用词"),
    ("ying gai", None, "应该", "top1", "常用词"),
    ("zhi dao", None, "知道", "top1", "常用词"),
    ("xi huan", None, "喜欢", "top1", "常用词"),
    ("xi wang", None, "希望", "top1", "常用词"),
    ("jue ding", None, "决定", "top1", "常用词"),
    ("kai shi", None, "开始", "top1", "常用词"),
    ("jie shu", None, "结束", "top1", "常用词"),
    ("bang zhu", None, "帮助", "top1", "常用词"),
    ("zhi chi", None, "支持", "top1", "常用词"),
    ("xuan ze", None, "选择", "top1", "常用词"),
    ("shi jie", None, "世界", "top1", "常用词"),
    ("guo jia", None, "国家", "top1", "常用词"),
    ("jing ji", None, "经济", "top1", "常用词"),
    ("zheng fu", None, "政府", "top1", "常用词"),
    # ---- B. 整句（16） ----
    ("wo ai ni", None, "我爱你", "top1", "整句"),
    ("ni zai gan shen me", None, "你在干什么", "top1", "整句"),
    ("wo bu zhi dao", None, "我不知道", "top1", "整句"),
    ("ta shi wo de peng you", None, "他是我的朋友", "top1", "整句"),
    ("wo men ming tian jian", None, "我们明天见", "top1", "整句"),
    ("xie xie ni", None, "谢谢你", "top1", "整句"),
    ("dui bu qi", None, "对不起", "top1", "整句"),
    ("mei guan xi", None, "没关系", "top1", "整句"),
    ("jin tian tian qi hen hao", None, "今天天气很好", "top1", "整句"),
    ("wo men yi qi qu gong yuan wan", None, "我们一起去公园玩", "top1", "整句"),
    ("wo xiang he ni yi qi chi fan", None, "我想和你一起吃饭", "top1", "整句"),
    ("jin tian shi wo de sheng ri", None, "今天是我的生日", "top1", "整句"),
    ("qing ni bang wo yi xia", None, "请你帮我一下", "top1", "整句"),
    ("zhe ge wen ti hen zhong yao", None, "这个问题很重要", "top1", "整句"),
    ("wo men yao zhun bei kao shi", None, "我们要准备考试", "top1", "整句"),
    ("ta ming tian yao chu chai", None, "他明天要出差", "top1", "整句"),
    # ---- C. 零声母（8，全为双音节词） ----
    ("ai qing", None, "爱情", "top1", "零声母 ai"),
    ("an quan", None, "安全", "top1", "零声母 an"),
    ("ang gui", None, "昂贵", "top7", "零声母 ang"),
    ("ao mi", None, "奥秘", "top7", "零声母 ao"),
    ("en ren", None, "恩人", "top7", "零声母 en"),
    ("er zi", None, "儿子", "top1", "零声母 er"),
    ("ou zhou", None, "欧洲", "top1", "零声母 ou"),
    ("ai hao", None, "爱好", "top1", "零声母 ai"),
    # ---- D. ü（8） ----
    ("lv xing", None, "旅行", "top1", "ü 音节 lv"),
    ("nv er", None, "女儿", "top7", "ü 音节 nv + 零声母 er"),
    ("lve guo", None, "略过", "top7", "ü 音节 lve"),
    ("jue wang", None, "绝望", "top7", "ü 音节 jue"),
    ("que ding", None, "确定", "top1", "ü 音节 que"),
    ("xue xi", None, "学习", "top1", "ü 音节 xue"),
    ("yue ding", None, "约定", "top1", "ü 音节 yue"),
    ("jun shi", None, "军事", "top1", "ü 音节 jun"),
    # ---- E. 简拼兜底（4）：双拼解码不了的首字母串落简拼 ----
    (None, "zhg", "这个", "top1", "简拼兜底 zhg"),
    (None, "zhrmghg", "中华人民共和国", "top1", "简拼兜底长串"),
    (None, "bzd", "不知道", "top1", "简拼兜底 bzd"),
    (None, "wsm", "为什么", "top1", "简拼兜底 wsm"),
]


def check(texts, expect, require):
    items = expect.split("|")
    negs = [x[1:] for x in items if x.startswith("!")]
    poss = [x for x in items if not x.startswith("!")]
    scope = texts[:1] if require == "top1" else texts[:7]
    if any(n in scope for n in negs):
        return False
    if not poss:
        return True
    return any(p in scope for p in poss)


def build_rows():
    rows = []
    for schema, key, label in SCHEMES:
        for (pinyin, raw, expect, require, note) in ROWS:
            if raw is not None:
                inp = raw
                kind = "raw"
            else:
                inp = sp.encode_word(key, pinyin)
                kind = "codec"
            rows.append({
                "schema": schema,
                "scheme": key,
                "label": label,
                "options": "default",
                "input": inp,
                "expect": expect,
                "require": require,
                "note": "%s %s：%s" % (label, pinyin or raw, note),
                "kind": kind,
            })
    return rows


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--append", action="store_true", help="校验通过后追加到 query.tsv")
    ap.add_argument("--cli", default=None, help="engine-cli 路径（默认在 target/release 或 CARGO_TARGET_DIR）")
    ap.add_argument("--data", default=None, help="编译产物目录（默认 engine/data 或 ZIME_ENGINE_DATA）")
    ap.add_argument("--allow-duplicate", action="store_true", help="忽略 query.tsv 中已有 q-c7- 的情况（仅自检用）")
    args = ap.parse_args()

    # 1) 编码器自检（独立推导 + 人工键位抽查），不过不生成
    sp.selftest()

    cli = args.cli
    if cli is None:
        cand = [DEFAULT_CLI, ENGINE / "target" / "release" / "engine-cli.exe"]
        if os.environ.get("CARGO_TARGET_DIR"):
            cand.insert(0, pathlib.Path(os.environ["CARGO_TARGET_DIR"]) / "release" / "engine-cli.exe")
        cli = next((str(p) for p in cand if p.exists()), str(DEFAULT_CLI))
    data = args.data or (str(ENGINE / "data") if (ENGINE / "data").exists() else None)
    if data is None:
        data = os.environ.get("ZIME_ENGINE_DATA")
    if not data:
        raise SystemExit("需要 --data <编译产物目录>（或设置 ZIME_ENGINE_DATA）")
    if not pathlib.Path(cli).is_file():
        raise SystemExit(f"找不到 engine-cli：{cli}（用 --cli 指定，或先 cargo build --release）")

    cases = build_rows()
    n_per_scheme = {}
    for c in cases:
        n_per_scheme[c["scheme"]] = n_per_scheme.get(c["scheme"], 0) + 1
    top1 = sum(1 for c in cases if c["require"] == "top1")
    print("C7 用例 %d（%s），require=top1 %d/%d = %.1f%%" % (
        len(cases), ", ".join("%s %d" % (s, n) for s, n in n_per_scheme.items()),
        top1, len(cases), 100.0 * top1 / len(cases)))

    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c7-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for i, c in enumerate(cases, 1):
        lines.append(
            "\t".join([f"t{i:04d}", "C7", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        )
    cases_path.write_text("\n".join(lines) + "\n", encoding="utf-8")

    r = subprocess.run(
        [cli, "batch", "--data", str(data), "--cases", str(cases_path), "--out", str(out_path), "--max-page", "2"],
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    print(r.stdout.strip())
    if r.returncode != 0:
        print(r.stderr.strip())
        sys.exit(1)

    out = {}
    for line in out_path.read_text(encoding="utf-8").splitlines():
        rec = json.loads(line)
        out[rec["id"]] = rec
    passed, failed = [], []
    for i, c in enumerate(cases, 1):
        rec = out.get(f"t{i:04d}")
        texts = [x["text"] for x in (rec or {}).get("candidates", [])]
        if rec is not None and check(texts, c["expect"], c["require"]):
            passed.append(c)
        else:
            failed.append((c, texts[:7]))
    print("cases", len(cases), "passed", len(passed), "failed", len(failed))
    for c, t in failed[:60]:
        print("FAIL", c["label"], c["input"], c["expect"], c["require"], "→", t)
    if failed:
        sys.exit(1)

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    existing = QUERY.read_text(encoding="utf-8", newline="")
    if "q-c7-" in existing and not args.allow_duplicate:
        print("query.tsv already contains q-c7- cases; abort append")
        sys.exit(1)
    nl = "\r\n" if "\r\n" in existing else "\n"
    existing = existing.rstrip("\r\n")
    rows = [
        "\t".join([f"q-c7-{i:04d}", "C7", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed, 1)
    ]
    QUERY.write_text(existing + nl + nl.join(rows) + nl, encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
