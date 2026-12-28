#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C3（歧义切分）查询用例并追加到 query.tsv 的 C3 块。

口径见 docs/engine/bench-cases.md §2 C3：
- 同一个全拼键串存在多种切分/同音路径（如 `xian` → 西安 xi+an 与 先 xian；
  `fangan` → 方案 fang+an 与 反感 fan+gan；`piao` → 皮袄 pi+ao 与 票 piao；
  `dangan` → 档案 dang+an 与 胆敢/单干 dan+gan；`qingnian` → 青年 与 请你按）；
- 期望文本为人工定值（按语义定候选，经实跑确认该候选在流内后固定 require）；
- 跑 engine-cli batch 全部通过后才写回 query.tsv（已存在 `q-c3-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c3_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
"""
import argparse
import json
import os
import pathlib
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
    # ---- A. 双音节 vs 单音节切分：xi+an / xian ----
    ("xian", "西安", "top1", "xi+an 切分优先于单音节 xian"),
    ("xian", "先", "top7", "同一串含单音节 xian"),
    ("xian", "线", "top7", "单音节 xian 同音"),
    # ---- B. fang+an / fan+gan ----
    ("fangan", "方案", "top1", "fang+an 优先"),
    ("fangan", "反感", "top7", "fan+gan 同串异切分"),
    ("fangan", "房", "top7", "fang 单字兜底"),
    # ---- C. dang+an / dan+gan ----
    ("dangan", "档案", "top1", "dang+an 优先"),
    ("dangan", "胆敢", "top7", "dan+gan 同串异切分"),
    ("dangan", "单干", "top7", "dan+gan 同串异切分"),
    # ---- D. chang+an ----
    ("changan", "长安", "top1", "chang+an 优先"),
    ("changan", "长按", "top7", "chang+an 同音异义"),
    ("changan", "长案", "top7", "chang+an 同音异义"),
    # ---- E. jian+she ----
    ("jianshe", "建设", "top1", "jian+she 优先"),
    ("jianshe", "溅射", "top7", "jian+she 同音异义"),
    ("jianshe", "建社", "top7", "jian+she 同音异义"),
    # ---- F. pi+ao / piao ----
    ("piao", "皮袄", "top1", "pi+ao 切分优先于单音节 piao"),
    ("piao", "票", "top7", "单音节 piao 切分"),
    ("piao", "飘", "top7", "单音节同音"),
    ("piao", "漂", "top7", "单音节同音"),
    # ---- G. shi+jian ----
    ("shijian", "时间", "top1", "shi+jian 优先"),
    ("shijian", "事件", "top7", "同音异义"),
    ("shijian", "实践", "top7", "同音异义"),
    ("shijian", "世间", "top7", "同音异义"),
    # ---- H. shou+ji ----
    ("shouji", "手机", "top1", "shou+ji 优先"),
    ("shouji", "收集", "top7", "同音异义"),
    ("shouji", "手记", "top7", "同音异义"),
    # ---- I. dian+xin ----
    ("dianxin", "电信", "top1", "dian+xin 优先"),
    ("dianxin", "点心", "top7", "同音异义"),
    ("dianxin", "电芯", "top7", "同音异义"),
    # ---- J. yi+jian ----
    ("yijian", "意见", "top1", "yi+jian 优先"),
    ("yijian", "一件", "top7", "同音异义"),
    ("yijian", "一见", "top7", "同音异义"),
    # ---- K. fa+dian ----
    ("fadian", "发电", "top1", "fa+dian 优先"),
    ("fadian", "法典", "top7", "同音异义"),
    ("fadian", "发点", "top7", "同音异义"),
    # ---- L. jiao+shi ----
    ("jiaoshi", "教师", "top1", "jiao+shi 优先"),
    ("jiaoshi", "教室", "top7", "同音异义"),
    ("jiaoshi", "礁石", "top7", "同音异义"),
    # ---- M. gong+yuan ----
    ("gongyuan", "公园", "top1", "gong+yuan 优先"),
    ("gongyuan", "公元", "top7", "同音异义"),
    ("gongyuan", "贡院", "top7", "同音异义"),
    # ---- N. xi+nan / xin+an ----
    ("xinan", "西南", "top1", "xi+nan 优先"),
    ("xinan", "心安", "top7", "xin+an 同串异切分"),
    ("xinan", "信安", "top7", "xin+an 同串异切分"),
    # ---- O. he+nan / hen+an ----
    ("henan", "河南", "top1", "he+nan 优先"),
    ("henan", "很暗", "top7", "hen+an 同串异切分"),
    ("henan", "何难", "top7", "he+nan 同音异义"),
    # ---- P. jian+an ----
    ("jianan", "建安", "top1", "jian+an 优先"),
    ("jianan", "迦南", "top7", "同音异义"),
    ("jianan", "渐暗", "top7", "同音异义"),
    # ---- Q. shi+an ----
    ("shian", "是按", "top1", "shi+an 切分"),
    # ---- R. qing+nian vs qing+ni+an ----
    ("qingnian", "青年", "top1", "qing+nian 优先"),
    ("qingnian", "请你按", "top7", "qing+ni+an 三音节切分"),
    # ---- S. you+xi ----
    ("youxi", "游戏", "top1", "you+xi 优先"),
    ("youxi", "有喜", "top7", "同音异义"),
    ("youxi", "右膝", "top7", "同音异义"),
    # ---- T. jing+ji ----
    ("jingji", "经济", "top1", "jing+ji 优先"),
    ("jingji", "竞技", "top7", "同音异义"),
    ("jingji", "荆棘", "top7", "同音异义"),
    # ---- U. gu+shi ----
    ("gushi", "故事", "top1", "gu+shi 优先"),
    ("gushi", "股市", "top7", "同音异义"),
    ("gushi", "古诗", "top7", "同音异义"),
    # ---- V. gong+shi ----
    ("gongshi", "公示", "top1", "gong+shi 优先"),
    ("gongshi", "公式", "top7", "同音异义"),
    ("gongshi", "共识", "top7", "同音异义"),
    # ---- W. kao+shi ----
    ("kaoshi", "考试", "top1", "kao+shi 优先"),
    ("kaoshi", "考释", "top7", "同音异义"),
    # ---- X. fang+shi ----
    ("fangshi", "方式", "top1", "fang+shi 优先"),
    ("fangshi", "房市", "top7", "同音异义"),
    ("fangshi", "房室", "top7", "同音异义"),
    # ---- Y. jie+dao ----
    ("jiedao", "街道", "top1", "jie+dao 优先"),
    ("jiedao", "接到", "top7", "同音异义"),
    ("jiedao", "解到", "top7", "同音异义"),
    # ---- Z. bao+an / fa+an / tian+qi / dian+li ----
    ("baoan", "保安", "top1", "bao+an 优先"),
    ("baoan", "宝安", "top7", "同音异义"),
    ("baoan", "报案", "top7", "同音异义"),
    ("faan", "法案", "top1", "fa+an 优先"),
    ("faan", "发案", "top7", "同音异义"),
    ("faan", "发暗", "top7", "同音异义"),
    ("tianqi", "天气", "top1", "tian+qi 优先"),
    ("tianqi", "天启", "top7", "同音异义"),
    ("tianqi", "田七", "top7", "同音异义"),
    ("dianli", "电力", "top1", "dian+li 优先"),
    ("dianli", "典礼", "top7", "同音异义"),
    ("dianli", "店里", "top7", "同音异义"),
    # ---- AA. jian+shi / jiu+shi / jiu+yi ----
    ("jianshi", "监视", "top1", "jian+shi 优先"),
    ("jianshi", "见识", "top7", "同音异义"),
    ("jianshi", "检视", "top7", "同音异义"),
    ("jiushi", "就是", "top1", "jiu+shi 优先"),
    ("jiushi", "旧时", "top7", "同音异义"),
    ("jiushi", "九十", "top7", "同音异义"),
    ("jiuyi", "就医", "top7", "jiu+yi 同音异义"),
    ("jiuyi", "酒意", "top7", "jiu+yi 同音异义"),
    # ---- AB. ' 分隔消歧 ----
    ("dang'an", "档案", "top1", "' 分隔消歧：dang+an"),
    ("di'an", "堤岸", "top1", "' 分隔两音节 di+an"),
    ("ti'an", "提案", "top1", "' 分隔两音节 ti+an"),
    # ---- AC. 常见长串对照 ----
    ("zhongguo", "中国", "top1", "zhong+guo 优先"),
    ("zhongguo", "种过", "top7", "zhong+guo 同音异义"),
    ("shijie", "世界", "top1", "shi+jie 优先"),
    ("shijie", "时节", "top7", "shi+jie 同音异义"),
    ("rengong", "人工", "top1", "ren+gong 优先"),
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

    cases = [{"input": i, "expect": e, "require": r, "note": n} for (i, e, r, n) in ROWS]
    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c3-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for k, c in enumerate(cases, 1):
        lines.append("\t".join([f"t{k:04d}", "C3", FULL, "default", c["input"], c["expect"], c["require"], c["note"]]))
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
    existing = QUERY.read_text(encoding="utf-8", newline="")
    if "q-c3-" in existing:
        print("query.tsv already contains q-c3- cases; abort append")
        sys.exit(1)
    nl = "\r\n" if "\r\n" in existing else "\n"
    base = existing.rstrip("\r\n")
    rows = [
        "\t".join([f"q-c3-{i:04d}", "C3", FULL, "default", c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed, 1)
    ]
    QUERY.write_text(base + nl + nl.join(rows) + nl, encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
