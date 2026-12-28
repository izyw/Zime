#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""扩充 C1（基础词与短语）查询用例并追加到 query.tsv 的 C1 块（接续现有编号）。

口径见 docs/engine/bench-cases.md §2 C1：
- 常用词、成语、短语、人名地名；期望文本为人工定值（不从引擎输出抄写）；
- 与现有 C1（P0 种子 191 条）输入不重复；新增从 q-c1-<现有最大+1> 起连续编号；
- 跑 engine-cli batch 全部通过后才写回 query.tsv（`--append`）。

用法：
  python docs/engine/cases/gen/gen_c1_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
"""
import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[4]  # zime/
ENGINE = ROOT / "engine"
CASES = ROOT / "docs" / "engine" / "cases"
QUERY = CASES / "query.tsv"
DEFAULT_CLI = ENGINE / "target" / "release" / "engine-cli.exe"
HEADER = "id\tcat\tschema\toptions\tinput\texpect\trequire\tnote"
FULL = "pinyin.full"

# (input, expect, require, note)
ROWS = [
    # ---- A. 成语/四字短语（30） ----
    ("yijianzhongqing", "一见钟情", "top7", "成语"),
    ("shishiqiushi", "实事求是", "top7", "成语"),
    ("quanliyifu", "全力以赴", "top7", "成语"),
    ("yijuliangde", "一举两得", "top7", "成语"),
    ("zhongsuozhouzhi", "众所周知", "top7", "成语"),
    ("jingjingyeye", "兢兢业业", "top7", "成语"),
    ("zhengzhengrishang", "蒸蒸日上", "top7", "成语"),
    ("qianjunwanma", "千军万马", "top7", "成语"),
    ("wanziqianhong", "万紫千红", "top7", "成语"),
    ("xinggaocailie", "兴高采烈", "top7", "成语"),
    ("yiyibushe", "依依不舍", "top7", "成语"),
    ("lianlianbushe", "恋恋不舍", "top7", "成语"),
    ("xiangrufeifei", "想入非非", "top7", "成语"),
    ("quanxinquanyi", "全心全意", "top7", "成语"),
    ("ziqiangbuxi", "自强不息", "top7", "成语"),
    ("jingyiqiujing", "精益求精", "top7", "成语"),
    ("jingjingyoutiao", "井井有条", "top7", "成语"),
    ("jinjinyouwei", "津津有味", "top7", "成语"),
    ("luoyibujue", "络绎不绝", "top7", "成语"),
    ("lizhengshangyou", "力争上游", "top7", "成语"),
    ("dushuyizhi", "独树一帜", "top7", "成语"),
    ("bantuerfei", "半途而废", "top7", "成语"),
    ("buyueertong", "不约而同", "top7", "成语"),
    ("chuleibacui", "出类拔萃", "top7", "成语"),
    ("detianduhou", "得天独厚", "top7", "成语"),
    ("duyiwuer", "独一无二", "top7", "成语"),
    ("gaozhenwuyou", "高枕无忧", "top7", "成语"),
    ("shunqiziran", "顺其自然", "top7", "成语"),
    ("zhangshangmingzhu", "掌上明珠", "top7", "短语"),
    ("fengpinglangjing", "风平浪静", "top7", "成语"),
    # ---- B. 科技/常用短语（20） ----
    ("rengongzhineng", "人工智能", "top7", "科技短语"),
    ("jiqixuexi", "机器学习", "top7", "科技短语"),
    ("shenduxuexi", "深度学习", "top7", "科技短语"),
    ("yunjisuan", "云计算", "top7", "科技短语"),
    ("dashuju", "大数据", "top7", "科技短语"),
    ("hulianwang", "互联网", "top7", "科技短语"),
    ("wulianwang", "物联网", "top7", "科技短语"),
    ("qukuailian", "区块链", "top7", "科技短语"),
    ("zhinengshouji", "智能手机", "top7", "科技短语"),
    ("caozuoxitong", "操作系统", "top7", "科技短语"),
    ("shujuku", "数据库", "top7", "科技短语"),
    ("fuwuqi", "服务器", "top7", "常用词"),
    ("pinyinshurufa", "拼音输入法", "top7", "常用词"),
    ("wubishurufa", "五笔输入法", "top7", "常用词"),
    ("jisuanji", "计算机", "top7", "常用词"),
    ("shuzishidai", "数字时代", "top7", "常用词"),
    ("xinpian", "芯片", "top7", "常用词"),
    ("chuliqi", "处理器", "top7", "常用词"),
    ("cunchuqi", "存储器", "top7", "常用词"),
    ("zhineng", "智能", "top7", "常用词"),
    # ---- C. 地名/景点（16） ----
    ("tiananmen", "天安门", "top7", "地名"),
    ("changcheng", "长城", "top7", "地名"),
    ("gugong", "故宫", "top7", "地名"),
    ("xihu", "西湖", "top7", "地名"),
    ("huangshan", "黄山", "top7", "地名"),
    ("changjiang", "长江", "top7", "地名"),
    ("huanghe", "黄河", "top7", "地名"),
    ("nanjing", "南京", "top7", "地名"),
    ("chengdu", "成都", "top7", "地名"),
    ("wuhan", "武汉", "top7", "地名"),
    ("chongqing", "重庆", "top7", "地名"),
    ("tianjin", "天津", "top7", "地名"),
    ("suzhou", "苏州", "top7", "地名"),
    ("qingdao", "青岛", "top7", "地名"),
    ("lanzhou", "兰州", "top7", "地名"),
    ("haerbin", "哈尔滨", "top7", "地名"),
    # ---- D. 人名/称呼（8） ----
    ("xiaoming", "小明", "top7", "人名"),
    ("xiaohong", "小红", "top7", "人名"),
    ("laowang", "老王", "top7", "称呼"),
    ("zhangsan", "张三", "top7", "人名"),
    ("lisi", "李四", "top7", "人名"),
    ("wangwu", "王五", "top7", "人名"),
    ("xiaowang", "小王", "top7", "人名"),
    ("baobao", "宝宝", "top7", "称呼"),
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


def next_seq(text):
    nums = [int(m) for m in re.findall(r"^q-c1-(\d+)\t", text, re.M)]
    return (max(nums) + 1) if nums else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--append", action="store_true", help="校验通过后追加到 query.tsv")
    ap.add_argument("--cli", default=None)
    ap.add_argument("--data", default=None)
    args = ap.parse_args()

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
        raise SystemExit(f"找不到 engine-cli：{cli}")

    existing = QUERY.read_text(encoding="utf-8", newline="")
    old_inputs = set()
    for line in existing.splitlines():
        cols = line.split("\t")
        if len(cols) >= 5 and cols[1] == "C1":
            old_inputs.add(cols[4])
    dup = [r[0] for r in ROWS if r[0] in old_inputs]
    if dup:
        raise SystemExit("与现有 C1 输入重复：" + ", ".join(dup))
    if not args.append and "gen-c1" not in existing and False:
        pass

    cases = [
        {"input": i, "expect": e, "require": r, "note": n} for (i, e, r, n) in ROWS
    ]
    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c1-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for k, c in enumerate(cases, 1):
        lines.append("\t".join([f"t{k:04d}", "C1", FULL, "default", c["input"], c["expect"], c["require"], c["note"]]))
    cases_path.write_text("\n".join(lines) + "\n", encoding="utf-8")

    r = subprocess.run(
        [cli, "batch", "--data", str(data), "--cases", str(cases_path), "--out", str(out_path), "--max-page", "2"],
        capture_output=True, text=True, encoding="utf-8",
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
    for k, c in enumerate(cases, 1):
        rec = out.get(f"t{k:04d}")
        texts = [x["text"] for x in (rec or {}).get("candidates", [])]
        if rec is not None and check(texts, c["expect"], c["require"]):
            passed.append(c)
        else:
            failed.append((c, texts[:7]))
    print("cases", len(cases), "passed", len(passed), "failed", len(failed))
    for c, t in failed[:60]:
        print("FAIL", c["input"], c["expect"], c["require"], "→", t)
    if failed:
        sys.exit(1)

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    start = next_seq(existing)
    nl = "\r\n" if "\r\n" in existing else "\n"
    base = existing.rstrip("\r\n")
    rows = [
        "\t".join([f"q-c1-{start + i:04d}", "C1", FULL, "default", c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed)
    ]
    QUERY.write_text(base + nl + nl.join(rows) + nl, encoding="utf-8", newline="")
    print("appended", len(rows), "cases (q-c1-%04d..%04d) to %s" % (start, start + len(rows) - 1, QUERY))


if __name__ == "__main__":
    main()
