#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""把 rime-ice 的四套方案引擎精简为 Zime 快速版（幂等，可对任意 rime 数据目录重复执行）。

背景：上游 rime-ice 的 rime_ice / double_pinyin* 方案在 engine 里挂了 12 个 Lua 翻译器/滤镜
（日期、农历、UUID、Unicode、数字、计算器、错音提示、自动大写、置顶、长词优先、英文降权、
拆字反查等），每按一个键都要串行走一遍 Lua 虚拟机。实测单键开销从 ~0.36ms 涨到 ~0.82ms
（librime 内层；服务器端到端 1.3~1.5ms）。中文字典翻译本身只要 ~0.08ms。

本脚本只保留：
  - 主词典 script_translator（rime_ice 60MB 词库，全部词条与整句模型不变）
  - 自定义短语 custom_phrase、英文 melt_eng、中英混合 cn_en
  - 日期/时间触发 date_translator（实测开销 ~0.007ms/键，保留实用功能）
  - 置顶候选 pin_cand_filter（~0.05ms/键，保住上游 d/m/hm 等置顶候选）
  - Emoji、简繁切换（simplifier，受开关控制）与去重 uniquifier
去掉的组件对候选排序几乎无影响（已用 69 条样本对比：除已去掉的日期/时间/置顶差异外，
保留 pin 后与上游候选列表完全一致），但单键翻译耗时下降约 4.5 倍。

用法：python tools/optimize_rime.py <rime 目录>      # 目录下应有 shared/
      python tools/optimize_rime.py                 # 默认 %LOCALAPPDATA%\\Zime\\dev\\rime
"""
import os
import pathlib
import re
import sys
import time

SCHEMAS = ["rime_ice", "double_pinyin", "double_pinyin_mspy", "double_pinyin_flypy"]

ENGINE_BLOCK = """engine:
  filters:
    - "lua_filter@*pin_cand_filter"
    - "simplifier@emoji"
    - "simplifier@traditionalize"
    - uniquifier
  processors:
    - ascii_composer
    - recognizer
    - key_binder
    - speller
    - punctuator
    - selector
    - navigator
    - express_editor
  segmentors:
    - ascii_segmentor
    - matcher
    - abc_segmentor
    - punct_segmentor
    - fallback_segmentor
  translators:
    - punct_translator
    - script_translator
    - "lua_translator@*date_translator"
    - "table_translator@custom_phrase"
    - "table_translator@melt_eng"
    - "table_translator@cn_en"
"""

ENGINE_RE = re.compile(r"^engine:\n(?:[ \t].*\n|\n)+", re.M)


def patch_file(path: pathlib.Path) -> bool:
    text = path.read_text(encoding="utf-8")
    m = ENGINE_RE.search(text)
    if not m:
        print(f"  [skip] {path} 里没找到 engine 段")
        return False
    new = text[: m.start()] + ENGINE_BLOCK + text[m.end():]
    if new == text:
        return False
    path.write_text(new, encoding="utf-8")
    return True


def main() -> int:
    if len(sys.argv) > 1:
        rime_dir = pathlib.Path(sys.argv[1])
    else:
        local = pathlib.Path(os.environ.get("LOCALAPPDATA", pathlib.Path.home() / "AppData/Local"))
        rime_dir = local / "Zime" / "dev" / "rime"
    shared = rime_dir / "shared"
    if not (shared / "build").is_dir():
        print(f"不是有效的 rime 目录（缺 shared/build）：{rime_dir}")
        return 1
    changed = 0
    for sid in SCHEMAS:
        for p in (shared / f"{sid}.schema.yaml", shared / "build" / f"{sid}.schema.yaml"):
            if not p.is_file():
                print(f"  [miss] {p}")
                continue
            if patch_file(p):
                changed += 1
                print(f"  [ok]   {p}")
        # 源码时间稍早于构建版，避免运行时误判需要重新部署
        src = shared / f"{sid}.schema.yaml"
        bld = shared / "build" / f"{sid}.schema.yaml"
        if src.is_file() and bld.is_file():
            t = time.time() - 5
            os.utime(src, (t, t))
            os.utime(bld, None)
    print(f"完成：{rime_dir} 共改写 {changed} 个文件")
    return 0


if __name__ == "__main__":
    sys.exit(main())
