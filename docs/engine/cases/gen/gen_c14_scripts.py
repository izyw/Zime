#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C14（会话状态机）会话脚本（c14_01..c14_53）。

口径见 docs/engine/bench-cases.md §2 C14：
- 覆盖部分提交、退格/前删、光标移动（按字符/音节）、翻页边界、取消、原样提交、
  page=1/2/3/5/7/9/10、选项热更新、选中越界、溢出（128 键截断）与补充项顺序；
- 断言 `ASSERT_*` 锁定 preedit/页面/选中/effects；`EXPECT_COMMIT` 锁定上屏文本；
- 脚本内期望值由 `engine-replay --modes session` 实跑校验，全部通过后才写入
  `docs/engine/cases/session/`（已存在 c14_ 脚本时拒绝覆盖，需先清理）。

用法：
  python docs/engine/cases/gen/gen_c14_scripts.py [--write] [--replay <exe>] [--cli <engine-cli>] [--data <dir>]
"""
import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[4]  # zime/
ENGINE = ROOT / "engine"
SESSION_DIR = ROOT / "docs" / "engine" / "cases" / "session"
DEFAULT_CLI = ENGINE / "target" / "release" / "engine-cli.exe"
DEFAULT_REPLAY = ENGINE / "target" / "release" / "engine-replay.exe"

Z70 = "z" * 70
A129 = "a" * 129
A128 = "a" * 128

# (文件主名, 头部 options, 正文)
SCRIPTS = [
    (
        "c14_01_partial_commit_then_enter",
        "page=3",
        f"""T nihaoma
ASSERT_PAGE 你好嘛|你好吗|你好马
P +1
ASSERT_PAGE 你好|你号码|拟好吗
S 0
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit+persist
ASSERT_COMPOSING
ASSERT_PREEDIT ma
ASSERT_PAGE 吗|马|妈
ASSERT_SELECTED 0
ENTER
EXPECT_COMMIT 吗
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_02_partial_commit_twice",
        "page=3",
        """T nihaoshijie
P +3
ASSERT_PAGE 你好世纪饿|你好|你哈哦世界
S 1
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit+persist
ASSERT_PREEDIT shijie
ASSERT_PAGE 世界|时节|师姐
ASSERT_SELECTED 0
S 0
EXPECT_COMMIT 世界
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_03_partial_commit_esc",
        "page=3",
        """T nihaoma
P +1
S 0
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit+persist
ASSERT_PREEDIT ma
ESC
ASSERT_IDLE
ASSERT_PAGE -
ASSERT_EFFECTS none
""",
    ),
    (
        "c14_04_partial_commit_then_backspace",
        "page=3",
        """T nihaoma
P +1
S 0
EXPECT_COMMIT 你好
ASSERT_PREEDIT ma
B
ASSERT_PREEDIT m
ASSERT_CURSOR 1
ASSERT_PAGE me|mu|my
ASSERT_COMPOSING
B
ASSERT_IDLE
ASSERT_PAGE -
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
ASSERT_EFFECTS none
""",
    ),
    (
        "c14_05_partial_commit_then_raw",
        "page=3",
        """T nihaoma
P +1
S 0
EXPECT_COMMIT 你好
ASSERT_COMPOSING
ASSERT_PREEDIT ma
RAW
EXPECT_COMMIT ma
ASSERT_EFFECTS commit
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_06_partial_commit_traditional",
        "page=3;traditional=1",
        """T nihaoma
ASSERT_PAGE 你好嘛|你好嗎|你好馬
P +1
ASSERT_PAGE 你好|你號碼|擬好嗎
S 0
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit+persist
ASSERT_PREEDIT ma
ASSERT_PAGE 嗎|馬|媽
S 1
EXPECT_COMMIT 馬
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_07_partial_commit_learn_off",
        "page=3;learn=0",
        """T nihaoma
P +1
S 0
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit
ASSERT_PREEDIT ma
ASSERT_PAGE 吗|马|妈
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_08_partial_commit_paging_remain",
        "page=3",
        """T nihaoma
P +1
S 0
EXPECT_COMMIT 你好
ASSERT_PREEDIT ma
ASSERT_PAGE 吗|马|妈
P +1
ASSERT_PAGE 麻|嘛|骂
S 0
EXPECT_COMMIT 麻
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_09_backspace_cursor_mid",
        "page=3",
        """T nihao
M -3 c
ASSERT_CURSOR 2
B
ASSERT_PREEDIT nhao
ASSERT_CURSOR 1
ASSERT_PAGE -
ASSERT_EFFECTS none
ASSERT_COMPOSING
M +99 c
ASSERT_CURSOR 4
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_10_backspace_at_start",
        "page=3",
        """T nihao
M -5 c
ASSERT_CURSOR 0
B
ASSERT_PREEDIT nihao
ASSERT_CURSOR 0
ASSERT_PAGE 你好|拟好|你
ASSERT_EFFECTS none
DEL
ASSERT_PREEDIT ihao
ASSERT_CURSOR 0
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_11_backspace_to_idle",
        "page=3",
        """T ni
ASSERT_PAGE 你|尼|泥
B
ASSERT_PREEDIT n
ASSERT_PAGE NA|NG|no
B
ASSERT_IDLE
ASSERT_PAGE -
ASSERT_EFFECTS none
B
ASSERT_IDLE
ASSERT_PAGE -
ASSERT_EFFECTS none
""",
    ),
    (
        "c14_12_delete_forward_end_noop",
        "page=3",
        """T nihao
DEL
ASSERT_PREEDIT nihao
ASSERT_CURSOR 5
ASSERT_PAGE 你好|拟好|你
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_13_delete_forward_from_start",
        "page=3",
        """T nihao
M -5 c
DEL
ASSERT_PREEDIT ihao
ASSERT_CURSOR 0
ASSERT_PAGE -
DEL
ASSERT_PREEDIT hao
ASSERT_CURSOR 0
ASSERT_PAGE 好|号|毫
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_14_backspace_separator_sequence",
        "page=3",
        """T ni'hao
ASSERT_PREEDIT ni'hao
ASSERT_CURSOR 6
ASSERT_PAGE 你好|拟好|你
B
ASSERT_PREEDIT ni'ha
ASSERT_CURSOR 5
ASSERT_PAGE 你|尼|泥
B
ASSERT_PREEDIT ni'h
ASSERT_CURSOR 4
ASSERT_PAGE 你会|你回|你还
B
ASSERT_PREEDIT ni'
ASSERT_CURSOR 3
ASSERT_PAGE 你|尼|泥
B
ASSERT_PREEDIT ni
ASSERT_CURSOR 2
ASSERT_PAGE 你|尼|泥
B
ASSERT_PREEDIT n
ASSERT_CURSOR 1
ASSERT_PAGE NA|NG|no
B
ASSERT_IDLE
ASSERT_PAGE -
ESC
""",
    ),
    (
        "c14_15_delete_after_insert_cursor",
        "page=3",
        """T nihao
M -2 c
T X
ASSERT_PREEDIT nihxao
ASSERT_CURSOR 4
ASSERT_PAGE 你好|拟好|尼好
DEL
ASSERT_PREEDIT nihxo
ASSERT_CURSOR 4
B
ASSERT_PREEDIT niho
ASSERT_CURSOR 3
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_16_backspace_recompute_page",
        "page=5",
        """T shi
ASSERT_PAGE ⑩|㊉|拾|是|时
B
ASSERT_PREEDIT sh
ASSERT_PAGE she|shy|shed|sham|Shaw
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_17_move_bounds_char",
        "page=3",
        """T nihao
ASSERT_PAGE 你好|拟好|你
M -99 c
ASSERT_CURSOR 0
M +99 c
ASSERT_CURSOR 5
M 0 c
ASSERT_CURSOR 5
ASSERT_PAGE 你好|拟好|你
ASSERT_PREEDIT nihao
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_18_move_syllable_boundaries",
        "page=3",
        """T nihao
M -1 s
ASSERT_CURSOR 2
M +1 s
ASSERT_CURSOR 5
M -2 s
ASSERT_CURSOR 0
M +2 s
ASSERT_CURSOR 5
M +1 s
ASSERT_CURSOR 5
M -2 s
ASSERT_CURSOR 0
ASSERT_PAGE 你好|拟好|你
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_19_move_syllable_mid_cursor",
        "page=3",
        """T nihao
M -2 c
ASSERT_CURSOR 3
M +1 s
ASSERT_CURSOR 5
M -1 s
ASSERT_CURSOR 2
M +1 c
ASSERT_CURSOR 3
ASSERT_PAGE 你好|拟好|你
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_20_move_with_apostrophe",
        "page=3",
        """T xi'an
ASSERT_CURSOR 5
ASSERT_PAGE 西安|西岸|锡安
M -1 s
ASSERT_CURSOR 2
M -1 c
ASSERT_CURSOR 1
M +99 c
ASSERT_CURSOR 5
M +99 s
ASSERT_CURSOR 5
ASSERT_PREEDIT xi'an
ASSERT_PAGE 西安|西岸|锡安
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_21_move_then_select",
        "page=3",
        """T nihao
M -3 c
ASSERT_CURSOR 2
S 0
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_22_move_with_option_change",
        "page=3",
        """T nihao
M -2 c
ASSERT_CURSOR 3
OPT page=5
ASSERT_CURSOR 3
ASSERT_PAGE 你好|拟好|你|尼|泥
ASSERT_PREEDIT nihao
ASSERT_COMPOSING
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_23_move_single_syllable",
        "page=3",
        """T ni
M -1 s
ASSERT_CURSOR 0
M +1 s
ASSERT_CURSOR 2
M +1 s
ASSERT_CURSOR 2
ASSERT_PAGE 你|尼|泥
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_24_page_size_1_traversal",
        "page=1",
        """T nihao
ASSERT_PAGE 你好
P +1
ASSERT_PAGE 拟好
P +1
ASSERT_PAGE 你
P +99
ASSERT_PAGE 𫠜
P -99
ASSERT_PAGE 你好
P +99
S 0
EXPECT_COMMIT 𫠜
ASSERT_EFFECTS commit+persist
ASSERT_COMPOSING
ASSERT_PREEDIT hao
ASSERT_PAGE 好
ENTER
EXPECT_COMMIT 好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_25_page_size_2_select_last",
        "page=2",
        """T nihao
ASSERT_PAGE 你好|拟好
P +1
ASSERT_PAGE 你|尼
P +99
ASSERT_PAGE 𫠜
P -1
ASSERT_PAGE 𨺙|𫐐
S 1
EXPECT_COMMIT 𫐐
ASSERT_EFFECTS commit+persist
ASSERT_COMPOSING
ASSERT_PREEDIT hao
ASSERT_PAGE 好|号
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_26_page_size_3_traversal",
        "page=3",
        """T nihao
ASSERT_PAGE 你好|拟好|你
P +1
ASSERT_PAGE 尼|泥|逆
P +1
ASSERT_PAGE 拟|腻|倪
P +1
ASSERT_PAGE 霓|匿|妮
P +1
ASSERT_PAGE 溺|昵|尼好
P +99
ASSERT_PAGE 𫐐|𫠜
P +1
ASSERT_PAGE 𫐐|𫠜
P -99
ASSERT_PAGE 你好|拟好|你
ASSERT_SELECTED 0
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_27_page_size_5_traversal",
        "page=5",
        """T shi
ASSERT_PAGE ⑩|㊉|拾|是|时
P +1
ASSERT_PAGE 事|实|十|师|使
P +99
ASSERT_PAGE shipping|shithead|shitwork|Shinedown|shipments
P +1
ASSERT_PAGE shipping|shithead|shitwork|Shinedown|shipments
P -99
ASSERT_PAGE ⑩|㊉|拾|是|时
S 3
EXPECT_COMMIT 是
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_28_page_size_7_last_item",
        "page=7",
        """T shi
ASSERT_PAGE ⑩|㊉|拾|是|时|事|实
P +99
ASSERT_PAGE shitwork|Shinedown|shipments
P -1
ASSERT_PAGE shipped|Shirley|shifting|shilling|shipment|shipping|shithead
S 6
EXPECT_COMMIT shithead
ASSERT_EFFECTS commit
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_29_page_size_9_last_page",
        "page=9",
        """T shi
ASSERT_PAGE ⑩|㊉|拾|是|时|事|实|十|师
P +1
ASSERT_PAGE 使|屎|世|始|失|士|湿|石|识
P +99
ASSERT_PAGE shilling|shipment|shipping|shithead|shitwork|Shinedown|shipments
P -3
ASSERT_PAGE 浉|襫|辻|𬤊|shin|ship|shit|shift|shine
S 3
EXPECT_COMMIT 𬤊
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_30_page_size_10_last_page",
        "page=10",
        """T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟|腻|倪|霓
P +3
ASSERT_PAGE 呢|鿭|𨺙|𫐐|𫠜
S 4
EXPECT_COMMIT 𫠜
ASSERT_EFFECTS commit+persist
ASSERT_COMPOSING
ASSERT_PREEDIT hao
ASSERT_PAGE 好|号|毫|豪|浩|耗|昊|郝|嚎|皓
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_31_paging_noop_boundaries",
        "page=3",
        """T nihao
P -1
ASSERT_PAGE 你好|拟好|你
P 0
ASSERT_PAGE 你好|拟好|你
P +99
ASSERT_PAGE 𫐐|𫠜
P +1
ASSERT_PAGE 𫐐|𫠜
P 0
ASSERT_PAGE 𫐐|𫠜
P -99
ASSERT_PAGE 你好|拟好|你
ASSERT_SELECTED 0
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_32_paging_empty_candidates",
        "page=3",
        f"""T {Z70}
ASSERT_PAGE -
ASSERT_PREEDIT {Z70}
P +1
ASSERT_PAGE -
ASSERT_EFFECTS none
P -1
ASSERT_PAGE -
P 0
ASSERT_PAGE -
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_33_paging_single_letter",
        "page=3",
        """T a
ASSERT_PAGE 啊|阿|吖
P +1
ASSERT_PAGE 锕|呵|嗄
P +1
ASSERT_PAGE 腌|AA|AI
P +1
ASSERT_PAGE AK|am|as
P -99
ASSERT_PAGE 啊|阿|吖
S 2
EXPECT_COMMIT 吖
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_34_select_on_empty_input",
        "page=3",
        """S 0
ASSERT_IDLE
ASSERT_EFFECTS none
S 9
ASSERT_IDLE
ASSERT_EFFECTS none
P +1
ASSERT_IDLE
ASSERT_EFFECTS none
M +1 c
ASSERT_IDLE
ASSERT_EFFECTS none
""",
    ),
    (
        "c14_35_select_out_of_range_boundaries",
        "page=3",
        """T nihao
S 65535
ASSERT_EFFECTS none
ASSERT_COMPOSING
ASSERT_PAGE 你好|拟好|你
ASSERT_SELECTED 0
P +99
ASSERT_PAGE 𫐐|𫠜
S 2
ASSERT_EFFECTS none
ASSERT_PAGE 𫐐|𫠜
S 1
EXPECT_COMMIT 𫠜
ASSERT_EFFECTS commit+persist
ASSERT_PREEDIT hao
ASSERT_PAGE 好|号|毫
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_36_select_last_page_single_syllable",
        "page=5",
        """T nihao
P +2
ASSERT_PAGE 匿|妮|溺|昵|尼好
S 4
EXPECT_COMMIT 尼好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_37_select_after_option_change",
        "page=7",
        """T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
OPT page=5
ASSERT_PAGE 你好|拟好|你|尼|泥
ASSERT_SELECTED 0
S 4
EXPECT_COMMIT 泥
ASSERT_EFFECTS commit+persist
ASSERT_COMPOSING
ASSERT_PREEDIT hao
ASSERT_PAGE 好|号|毫|豪|浩
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_38_esc_after_paging_and_cursor",
        "page=3",
        """T nihao
P +1
M -2 c
ASSERT_CURSOR 3
ESC
ASSERT_IDLE
ASSERT_PAGE -
ASSERT_EFFECTS none
T ma
ASSERT_PAGE 吗|马|妈
ASSERT_CURSOR 2
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_39_raw_after_cursor_and_paging",
        "page=3",
        """T nihao
P +1
ASSERT_PAGE 尼|泥|逆
M -2 c
RAW
EXPECT_COMMIT nihao
ASSERT_EFFECTS commit
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_40_raw_normalizes_case",
        "page=3",
        """T NiHao
ASSERT_PREEDIT nihao
ASSERT_PAGE 你好|拟好|你
RAW
EXPECT_COMMIT nihao
ASSERT_EFFECTS commit
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_41_raw_and_enter_on_empty",
        "page=3",
        """RAW
ASSERT_IDLE
ASSERT_EFFECTS none
ENTER
ASSERT_IDLE
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
ASSERT_EFFECTS none
T zzz
ASSERT_COMPOSING
RAW
EXPECT_COMMIT zzz
ASSERT_EFFECTS commit
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_42_raw_on_empty_candidates",
        "page=3",
        f"""T {Z70}
ASSERT_PAGE -
RAW
EXPECT_COMMIT {Z70}
ASSERT_EFFECTS commit
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_43_enter_on_empty_page_noop",
        "page=3",
        f"""T {Z70}
ASSERT_PAGE -
ENTER
ASSERT_COMPOSING
ASSERT_PAGE -
ASSERT_EFFECTS none
S 0
ASSERT_COMPOSING
ASSERT_PAGE -
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_44_traditional_hot_commit",
        "page=3",
        """T shijie
ASSERT_PAGE 世界|时节|师姐
OPT traditional=1
ASSERT_PAGE 世界|時節|師姐
ASSERT_SELECTED 0
S 1
EXPECT_COMMIT 時節
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_45_emoji_hot_commit",
        "page=3",
        """T nihao
OPT emoji=1
ASSERT_PAGE 你好 👋|拟好|你
S 0
EXPECT_COMMIT 你好 👋
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_46_abbrev_toggle_hot",
        "page=3",
        """T zhg
ASSERT_PAGE 这个|整个|最高
OPT abbrev=0
ASSERT_PAGE -
ASSERT_PREEDIT zhg
ASSERT_COMPOSING
OPT abbrev=1
ASSERT_PAGE 这个|整个|最高
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_47_page_hot_reset_from_second",
        "page=3",
        """T nihao
P +1
ASSERT_PAGE 尼|泥|逆
ASSERT_SELECTED 0
OPT page=5
ASSERT_PAGE 你好|拟好|你|尼|泥
ASSERT_SELECTED 0
ASSERT_PREEDIT nihao
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_48_option_hot_cycle_page_sizes",
        "page=3",
        """T shi
ASSERT_PAGE ⑩|㊉|拾
OPT page=7
ASSERT_PAGE ⑩|㊉|拾|是|时|事|实
OPT page=9
ASSERT_PAGE ⑩|㊉|拾|是|时|事|实|十|师
OPT page=5
ASSERT_PAGE ⑩|㊉|拾|是|时
OPT page=3
ASSERT_PAGE ⑩|㊉|拾
OPT page=3 page=3
ASSERT_PAGE ⑩|㊉|拾
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_49_raw_overflow_cap",
        "page=3",
        f"""T {A129}
ASSERT_PREEDIT {A128}
ASSERT_CURSOR 128
ASSERT_COMPOSING
ASSERT_EFFECTS beep
T a
ASSERT_PREEDIT {A128}
ASSERT_CURSOR 128
ASSERT_COMPOSING
ASSERT_EFFECTS beep
ESC
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
    (
        "c14_50_invalid_chars_interleaved",
        "page=3",
        """T ni
ASSERT_PAGE 你|尼|泥
T @
ASSERT_EFFECTS beep
ASSERT_PREEDIT ni
ASSERT_PAGE 你|尼|泥
T 你
ASSERT_EFFECTS beep
ASSERT_PREEDIT ni
T '
ASSERT_PREEDIT ni'
ASSERT_CURSOR 3
ASSERT_PAGE 你|尼|泥
T hao
ASSERT_PREEDIT ni'hao
ASSERT_CURSOR 6
ASSERT_PAGE 你好|拟好|你
S 0
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
""",
    ),
    (
        "c14_51_separator_leading_double",
        "page=3",
        """T 'ni
ASSERT_PREEDIT 'ni
ASSERT_CURSOR 3
ASSERT_PAGE 你|尼|泥
ESC
ASSERT_IDLE
ASSERT_PAGE -
T ni''hao
ASSERT_PREEDIT ni''hao
ASSERT_CURSOR 7
ASSERT_PAGE 你好|拟好|你
ESC
ASSERT_IDLE
""",
    ),
    (
        "c14_52_quotes_cursor_edit",
        "page=3",
        """T ni''hao
M -3 c
ASSERT_CURSOR 4
B
ASSERT_PREEDIT ni'hao
ASSERT_CURSOR 3
ASSERT_PAGE 你好|拟好|你
S 0
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
""",
    ),
    (
        "c14_53_english_candidate_select",
        "page=5",
        """T women
ASSERT_PAGE 我们|我|women|握|窝
S 2
EXPECT_COMMIT women
ASSERT_EFFECTS commit
ASSERT_IDLE
ASSERT_PAGE -
""",
    ),
]


def render(stem, options, body):
    return (
        f"# id: {stem.replace('_', '-')}\n"
        f"# schema: pinyin.full\n"
        f"# options: {options}\n"
        f"# user: clean\n"
        f"{body}"
    )


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--write", action="store_true", help="校验通过后写入 session/ 目录")
    ap.add_argument("--replay", default=None)
    ap.add_argument("--cli", default=None)
    ap.add_argument("--data", default=None)
    args = ap.parse_args()

    cli = args.cli
    if cli is None:
        cand = [DEFAULT_CLI]
        if os.environ.get("CARGO_TARGET_DIR"):
            cand.insert(0, pathlib.Path(os.environ["CARGO_TARGET_DIR"]) / "release" / "engine-cli.exe")
        cli = next((str(p) for p in cand if p.exists()), str(DEFAULT_CLI))
    replay = args.replay
    if replay is None:
        cand = [DEFAULT_REPLAY]
        if os.environ.get("CARGO_TARGET_DIR"):
            cand.insert(0, pathlib.Path(os.environ["CARGO_TARGET_DIR"]) / "release" / "engine-replay.exe")
        replay = next((str(p) for p in cand if p.exists()), str(DEFAULT_REPLAY))
    data = args.data or (str(ENGINE / "data") if (ENGINE / "data").exists() else None)
    if data is None:
        data = os.environ.get("ZIME_ENGINE_DATA")
    if not data:
        raise SystemExit("需要 --data <编译产物目录>（或设置 ZIME_ENGINE_DATA）")
    if not pathlib.Path(cli).is_file():
        raise SystemExit(f"找不到 engine-cli：{cli}")
    if not pathlib.Path(replay).is_file():
        raise SystemExit(f"找不到 engine-replay：{replay}")

    if args.write:
        existing = sorted(p.name for p in SESSION_DIR.glob("c14_*.zscript"))
        if existing:
            print("session/ 已存在 c14_ 脚本，拒绝覆盖：", ", ".join(existing[:3]), "…")
            sys.exit(1)

    tmp = pathlib.Path(tempfile.mkdtemp(prefix="gen-c14-"))
    sdir = tmp / "session"
    sdir.mkdir()
    names = set()
    for stem, options, body in SCRIPTS:
        assert stem not in names, f"重复脚本名 {stem}"
        names.add(stem)
        (sdir / f"{stem}.zscript").write_text(render(stem, options, body), encoding="utf-8")
    out_dir = tmp / "out"
    r = subprocess.run(
        [replay, "--cases", str(tmp), "--new", f'"{cli}" --data "{data}"', "--modes", "session", "--out", str(out_dir)],
        capture_output=True, text=True, encoding="utf-8",
    )
    quality = json.loads((out_dir / "quality.json").read_text(encoding="utf-8"))
    sess = quality["session"]
    print(f"脚本 {sess['total']}，通过 {sess['passed']}，EXPECT_COMMIT {sess['commit_ok']}/{sess['commit_total']}")
    if sess["passed"] != sess["total"] or sess["commit_ok"] != sess["commit_total"] or r.returncode != 0:
        for s in sess["scripts"]:
            if not s["passed"]:
                print("FAIL", s["id"], "::", (s["error"] or "").replace("\n", " || ")[:500])
        print("replay 输出：", r.stdout.strip(), r.stderr.strip())
        sys.exit(1)

    if not args.write:
        print("dry run 全过；加 --write 写入", SESSION_DIR)
        return
    for stem, options, body in SCRIPTS:
        (SESSION_DIR / f"{stem}.zscript").write_text(render(stem, options, body), encoding="utf-8")
    print("wrote", len(SCRIPTS), "scripts to", SESSION_DIR)
    shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
