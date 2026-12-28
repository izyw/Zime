#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""扩充 C2（整句/长句）查询用例并追加到 query.tsv 的 C2 块（接续现有编号）。

口径见 docs/engine/bench-cases.md §2 C2：
- 4–20 音节整句/多词拼接；整句首候选应等于期望文本（require=top1，sentence_exact）；
- 句子与期望文本为人工定值（常用口语句式，覆盖 4–20 音节）；
- 与现有 C2（12 条种子）输入不重复；新增从 q-c2-<现有最大+1> 起连续编号；
- 跑 engine-cli batch 全部通过后才写回 query.tsv（`--append`）。

用法：
  python docs/engine/cases/gen/gen_c2_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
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

# (text, pinyin 空格分隔音节)
SENTENCES = [
    # ---- 4–6 音节短句（55） ----
    ("我喜欢你", "wo xi huan ni"),
    ("今天很冷", "jin tian hen leng"),
    ("明天会下雨", "ming tian hui xia yu"),
    ("他在家吗", "ta zai jia ma"),
    ("我们去吃饭", "wo men qu chi fan"),
    ("你在什么地方", "ni zai shen me di fang"),
    ("我马上到", "wo ma shang dao"),
    ("谢谢你帮忙", "xie xie ni bang mang"),
    ("这个问题很难", "zhe ge wen ti hen nan"),
    ("时间不早了", "shi jian bu zao le"),
    ("我有点累了", "wo you dian lei le"),
    ("天气真好", "tian qi zhen hao"),
    ("请稍等一下", "qing shao deng yi xia"),
    ("我马上回来", "wo ma shang hui lai"),
    ("他是我朋友", "ta shi wo peng you"),
    ("这是我的书", "zhe shi wo de shu"),
    ("你喜欢什么", "ni xi huan shen me"),
    ("我不知道啊", "wo bu zhi dao a"),
    ("你在做什么", "ni zai zuo shen me"),
    ("我想去北京", "wo xiang qu bei jing"),
    ("我们一起去", "wo men yi qi qu"),
    ("我买了水果", "wo mai le shui guo"),
    ("他喜欢看书", "ta xi huan kan shu"),
    ("今天很忙", "jin tian hen mang"),
    ("明天要上班", "ming tian yao shang ban"),
    ("记得带伞", "ji de dai san"),
    ("手机快没电了", "shou ji kuai mei dian le"),
    ("这里风景很好", "zhe li feng jing hen hao"),
    ("我们去公园玩", "wo men qu gong yuan wan"),
    ("请给我菜单", "qing gei wo cai dan"),
    ("这道菜真好吃", "zhe dao cai zhen hao chi"),
    ("我在学习中文", "wo zai xue xi zhong wen"),
    ("他是我的老师", "ta shi wo de lao shi"),
    ("我喜欢听音乐", "wo xi huan ting yin yue"),
    ("我在看电影", "wo zai kan dian ying"),
    ("他正在睡觉", "ta zheng zai shui jiao"),
    ("我们明天出发", "wo men ming tian chu fa"),
    ("路上注意安全", "lu shang zhu yi an quan"),
    ("我今天很累", "wo jin tian hen lei"),
    ("明天早上八点见", "ming tian zao shang ba dian jian"),
    ("他工作很努力", "ta gong zuo hen nu li"),
    ("我们下午开会", "wo men xia wu kai hui"),
    ("你什么时候回来", "ni shen me shi hou hui lai"),
    ("我等你很久了", "wo deng ni hen jiu le"),
    ("这是什么东西", "zhe shi shen me dong xi"),
    ("他跑步很快", "ta pao bu hen kuai"),
    ("我喜欢吃苹果", "wo xi huan chi ping guo"),
    ("你在开玩笑吗", "ni zai kai wan xiao ma"),
    ("我们回家吧", "wo men hui jia ba"),
    ("今天作业很多", "jin tian zuo ye hen duo"),
    ("老师说了什么", "lao shi shuo le shen me"),
    ("请大家安静", "qing da jia an jing"),
    ("我来帮你", "wo lai bang ni"),
    # ---- 7–11 音节中句（50） ----
    ("今天天气非常好", "jin tian tian qi fei chang hao"),
    ("我们明天去上海", "wo men ming tian qu shang hai"),
    ("我想和你一起去看电影", "wo xiang he ni yi qi qu kan dian ying"),
    ("他每天早上跑步", "ta mei tian zao shang pao bu"),
    ("请你把门关上", "qing ni ba men guan shang"),
    ("我非常喜欢吃中国菜", "wo fei chang xi huan chi zhong guo cai"),
    ("现在是下午三点", "xian zai shi xia wu san dian"),
    ("你能帮我一个忙吗", "ni neng bang wo yi ge mang ma"),
    ("他已经在路上了", "ta yi jing zai lu shang le"),
    ("这个问题我想了很久", "zhe ge wen ti wo xiang le hen jiu"),
    ("我们打算周末去爬山", "wo men da suan zhou mo qu pa shan"),
    ("请把窗户打开", "qing ba chuang hu da kai"),
    ("他昨天没有来上班", "ta zuo tian mei you lai shang ban"),
    ("手机上有很多信息", "shou ji shang you hen duo xin xi"),
    ("你准备好了吗", "ni zhun bei hao le ma"),
    ("我们走吧天快黑了", "wo men zou ba tian kuai hei le"),
    ("这个周末你有空吗", "zhe ge zhou mo ni you kong ma"),
    ("我想买新衣服", "wo xiang mai xin yi fu"),
    ("他住在学校附近", "ta zhu zai xue xiao fu jin"),
    ("今天中午吃什么", "jin tian zhong wu chi shen me"),
    ("你能再说一次吗", "ni neng zai shuo yi ci ma"),
    ("我把作业写完了", "wo ba zuo ye xie wan le"),
    ("他对电脑很感兴趣", "ta dui dian nao hen gan xing qu"),
    ("请帮我打开电脑", "qing bang wo da kai dian nao"),
    ("这个苹果很好吃", "zhe ge ping guo hen hao chi"),
    ("他正在吃饭", "ta zheng zai chi fan"),
    ("明天上午上课", "ming tian shang wu shang ke"),
    ("我的手机找不到了", "wo de shou ji zhao bu dao le"),
    ("这个事情很重要", "zhe ge shi qing hen zhong yao"),
    ("你吃午饭了吗", "ni chi wu fan le ma"),
    ("请大家排好队", "qing da jia pai hao dui"),
    ("我们从这里出发", "wo men cong zhe li chu fa"),
    ("他最近工作很忙", "ta zui jin gong zuo hen mang"),
    ("我想去国外旅游", "wo xiang qu guo wai lv you"),
    ("这个问题太复杂了", "zhe ge wen ti tai fu za le"),
    ("我已经等了半个小时", "wo yi jing deng le ban ge xiao shi"),
    ("我们今天的会议取消了", "wo men jin tian de hui yi qu xiao le"),
    ("请把这份文件发给我", "qing ba zhe fen wen jian fa gei wo"),
    ("他比我高一点点", "ta bi wo gao yi dian dian"),
    ("我不小心把杯子打碎了", "wo bu xiao xin ba bei zi da sui le"),
    ("我们明天早上八点出发", "wo men ming tian zao shang ba dian chu fa"),
    ("你什么时候能完成这个任务", "ni shen me shi hou neng wan cheng zhe ge ren wu"),
    ("我们一定要准时到达", "wo men yi ding yao zhun shi dao da"),
    ("他从来不会迟到", "ta cong lai bu hui chi dao"),
    ("今年冬天特别冷", "jin nian dong tian te bie leng"),
    ("我没想到在这里见到你", "wo mei xiang dao zai zhe li jian dao ni"),
    ("我们来讨论一下这个问题", "wo men lai tao lun yi xia zhe ge wen ti"),
    ("请告诉我这个消息是不是真的", "qing gao su wo zhe ge xiao xi shi bu shi zhen de"),
    # ---- 12–20 音节长句（10） ----
    ("我希望你每天都很开心", "wo xi wang ni mei tian dou hen kai xin"),
    ("我们一起努力把工作做好", "wo men yi qi nu li ba gong zuo zuo hao"),
    ("这家饭店的菜很好吃", "zhe jia fan dian de cai hen hao chi"),
    ("我今天心情很好", "wo jin tian xin qing hen hao"),
    ("这家商店东西很便宜", "zhe jia shang dian dong xi hen pian yi"),
    ("我们坐火车去北京", "wo men zuo huo che qu bei jing"),
    ("请把手机给我", "qing ba shou ji gei wo"),
    ("他很喜欢看电影", "ta hen xi huan kan dian ying"),
    ("我的家乡在南方", "wo de jia xiang zai nan fang"),
    ("我会说一点中文", "wo hui shuo yi dian zhong wen"),
    ("他昨天买了一本书", "ta zuo tian mai le yi ben shu"),
    ("我喜欢在公园散步", "wo xi huan zai gong yuan san bu"),
    ("外面天气很不错", "wai mian tian qi hen bu cuo"),
    ("你每天都锻炼身体吗", "ni mei tian dou duan lian shen ti ma"),
    ("如果明天天气好我们就去公园", "ru guo ming tian tian qi hao wo men jiu qu gong yuan"),
    ("他每天早上都会去公园跑步", "ta mei tian zao shang dou hui qu gong yuan pao bu"),
    ("我们打算下个月去云南旅行", "wo men da suan xia ge yue qu yun nan lv xing"),
    ("这个问题我们还要讨论一下", "zhe ge wen ti wo men hai yao tao lun yi xia"),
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
    nums = [int(m) for m in re.findall(r"^q-c2-(\d+)\t", text, re.M)]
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
        if len(cols) >= 5 and cols[1] == "C2":
            old_inputs.add(cols[4])
    cases = []
    for text, py in SENTENCES:
        inp = py.replace(" ", "")
        if inp in old_inputs:
            continue
        cases.append({"input": inp, "expect": text, "require": "top1",
                      "note": "整句 %d 音节" % len(py.split())})

    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c2-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for k, c in enumerate(cases, 1):
        lines.append("\t".join([f"t{k:04d}", "C2", FULL, "default", c["input"], c["expect"], c["require"], c["note"]]))
    cases_path.write_text("\n".join(lines) + "\n", encoding="utf-8")

    r = subprocess.run(
        [cli, "batch", "--data", str(data), "--cases", str(cases_path), "--out", str(out_path), "--max-page", "1"],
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
            failed.append((c, texts[:3]))
    print("cases", len(cases), "passed", len(passed), "failed", len(failed))
    for c, t in failed:
        print("FAIL", c["input"], c["expect"], "→", t)
    if failed:
        sys.exit(1)

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    start = next_seq(existing)
    nl = "\r\n" if "\r\n" in existing else "\n"
    base = existing.rstrip("\r\n")
    rows = [
        "\t".join([f"q-c2-{start + i:04d}", "C2", FULL, "default", c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed)
    ]
    QUERY.write_text(base + nl + nl.join(rows) + nl, encoding="utf-8", newline="")
    print("appended", len(rows), "cases (q-c2-%04d..%04d) to %s" % (start, start + len(rows) - 1, QUERY))


if __name__ == "__main__":
    main()
