# -*- coding: utf-8 -*-
"""汇总探针日志中的 prof 行，按事件对齐到按键时间轴，统计各阶段耗时。"""
import os, re, statistics
path = os.path.join(os.environ.get("LOCALAPPDATA", ""), "Zime", "logs", "probe.log")
lines = open(path, encoding="utf-8", errors="replace").read().splitlines()
upd, re_ret, cb_disp, cb_info, key_req, space = [], [], [], [], [], []
for ln in lines:
    m = re.search(r"prof update start_at=([\d.]+) settext=([\d.]+) attr=([\d.]+) caret=([\d.]+) query=([\d.]+) total=([\d.]+) end_at=([\d.]+)", ln)
    if m:
        upd.append([float(x) for x in m.groups()])
    m = re.search(r"prof re_ret at=([\d.]+)", ln)
    if m:
        re_ret.append(float(m.group(1)))
    m = re.search(r"prof cb GetDisplayAttributeInfo at=([\d.]+)", ln)
    if m:
        cb_disp.append(float(m.group(1)))
    m = re.search(r"prof cb GetAttributeInfo at=([\d.]+)", ln)
    if m:
        cb_info.append(float(m.group(1)))
    m = re.search(r"prof key vk=0x[0-9A-F]+ request_edit=([\d.]+)", ln)
    if m:
        key_req.append(float(m.group(1)))
    m = re.search(r"prof key vk=0x20 resolve=([\d.]+) request_edit_total=([\d.]+)", ln)
    if m:
        space.append((float(m.group(1)), float(m.group(2))))


def q(s, p):
    return s[min(len(s) - 1, int(len(s) * p))]


def stat(name, v):
    if not v:
        print(name, "no data")
        return
    s = sorted(v)
    print("%-30s n=%4d p50=%6.2f p90=%6.2f p99=%6.2f max=%6.2f mean=%6.2f" % (
        name, len(v), statistics.median(s), q(s, 0.9), q(s, 0.99), max(s), sum(s) / len(s)))


for i, c in enumerate(["start_at", "settext", "attr", "caret", "query", "total", "end_at"]):
    stat("update " + c, [r[i] for r in upd])
# 对齐后的关键节点（仍以按键起点为 0）
stat("do_edit 结束 end_at", [r[6] for r in upd])
stat("cb GetDisplayAttributeInfo at", cb_disp)
stat("cb GetAttributeInfo at", cb_info)
# re_ret - 上一键回调：取同数量样本（按出现顺序配对 callback 1 和 re_ret 1）
pairs = []
if len(cb_info) == len(re_ret):
    pairs = [b - a for a, b in zip(cb_info, re_ret)]
    stat("回调→RequestEditSession 返回", pairs)
stat("RequestEditSession 返回 at", re_ret)
stat("letter request_edit", key_req)
if space:
    stat("space resolve", [a for a, b in space])
    stat("space request_edit_total", [b for a, b in space])
# 按键间隔
ts = []
for ln in lines:
    m = re.match(r"\[(\d+)\] OnKeyDown vk=0x([0-9A-F]+)", ln)
    if m:
        ts.append((int(m.group(1)), m.group(2)))
gaps = [ts[i][0] - ts[i - 1][0] for i in range(1, len(ts)) if 0 < ts[i][0] - ts[i - 1][0] < 100]
stat("OnKeyDown 相邻间隔(ms)", [float(x) for x in gaps])
