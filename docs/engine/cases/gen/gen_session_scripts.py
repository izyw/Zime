#!/usr/bin/env python3
"""生成首批会话脚本（C14 状态机 / C15 鲁棒性）与 fixture。

脚本内容为人工设计、按 P1 引擎行为录制并经人工审视；本脚本只负责把
固定内容写成文件，保证可复现。
用法：python docs/engine/cases/gen/gen_session_scripts.py
"""
import os

BASE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")

FIXTURES = {
    "user_basic.tsv": (
        "# 用户覆盖层 fixture：音节码(空格分隔)<TAB>文本<TAB>计数\n"
        "ni hao\t您很好\t3\n"
    ),
}

SCRIPTS = {}

SCRIPTS["s01_partial_commit.zscript"] = """# id: s01-partial-commit
# schema: pinyin.full
# options: page=3
# user: clean
T nihao
ASSERT_PREEDIT nihao
ASSERT_COMPOSING
ASSERT_PAGE 你好|拟好|你
ASSERT_SELECTED 0
S 2
EXPECT_COMMIT 你
ASSERT_EFFECTS commit+persist
ASSERT_COMPOSING
ASSERT_PREEDIT hao
ASSERT_PAGE 好|号|毫
ASSERT_SELECTED 0
ENTER
EXPECT_COMMIT 好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
"""

SCRIPTS["s02_partial_commit_long.zscript"] = """# id: s02-partial-commit-long
# schema: pinyin.full
# options: page=7
# user: clean
T tashiwodepengyou
ASSERT_COMPOSING
ASSERT_PREEDIT tashiwodepengyou
ASSERT_PAGE 他是我的朋友|她是我的朋友|他使我的朋友|他时我的朋友|他是我的|她是我的|他是我的碰
S 4
EXPECT_COMMIT 他是我的
ASSERT_EFFECTS commit+persist
ASSERT_COMPOSING
ASSERT_PREEDIT pengyou
ENTER
EXPECT_COMMIT 朋友
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
"""

SCRIPTS["s03_backspace.zscript"] = """# id: s03-backspace
# schema: pinyin.full
# options: page=3
T nihao
ASSERT_PREEDIT nihao
B
ASSERT_PREEDIT niha
ASSERT_COMPOSING
B
ASSERT_PREEDIT nih
ASSERT_PAGE 你会|你回|你还
B
ASSERT_PREEDIT ni
ASSERT_PAGE 你|尼|泥
B
ASSERT_PREEDIT n
B
ASSERT_IDLE
ASSERT_PAGE -
ASSERT_EFFECTS none
"""

SCRIPTS["s04_delete_forward_cursor.zscript"] = """# id: s04-delete-forward-cursor
# schema: pinyin.full
# options: page=3
T nihao
M -2 c
ASSERT_CURSOR 3
ASSERT_PREEDIT nihao
ASSERT_PAGE 你好|拟好|你
DEL
ASSERT_PREEDIT niho
ASSERT_CURSOR 3
ASSERT_PAGE 霓虹|你|尼
B
ASSERT_PREEDIT nio
ASSERT_CURSOR 2
ESC
ASSERT_IDLE
ASSERT_PAGE -
"""

SCRIPTS["s05_cursor_syllable.zscript"] = """# id: s05-cursor-syllable
# schema: pinyin.full
# options: page=3
T nihao
M -1 s
ASSERT_CURSOR 2
ASSERT_PREEDIT nihao
M -1 s
ASSERT_CURSOR 0
M +1 s
ASSERT_CURSOR 2
M +5 s
ASSERT_CURSOR 5
M -5 s
ASSERT_CURSOR 0
M -1 s
ASSERT_CURSOR 0
ASSERT_COMPOSING
ESC
ASSERT_IDLE
"""

SCRIPTS["s06_paging_bounds.zscript"] = """# id: s06-paging-bounds
# schema: pinyin.full
# options: page=3
T nihao
ASSERT_PAGE 你好|拟好|你
ASSERT_SELECTED 0
P +1
ASSERT_PAGE 尼|泥|逆
P +1
ASSERT_PAGE 拟|腻|倪
P +1
ASSERT_PAGE 霓|匿|妮
P +1
ASSERT_PAGE 溺|昵|睨
P +1
ASSERT_PAGE 旎|怩|猊
P +9
ASSERT_PAGE 𫐐|𫠜
P -99
ASSERT_PAGE 你好|拟好|你
P -1
ASSERT_PAGE 你好|拟好|你
ASSERT_SELECTED 0
"""

SCRIPTS["s07_select_out_of_range.zscript"] = """# id: s07-select-out-of-range
# schema: pinyin.full
# options: page=3
T nihao
S 9
ASSERT_EFFECTS none
ASSERT_COMPOSING
ASSERT_PAGE 你好|拟好|你
ASSERT_SELECTED 0
P +1
ASSERT_PAGE 尼|泥|逆
S 99
ASSERT_EFFECTS none
ASSERT_PAGE 尼|泥|逆
P +99
ASSERT_PAGE 𫐐|𫠜
S 2
ASSERT_EFFECTS none
ASSERT_PAGE 𫐐|𫠜
ESC
ASSERT_IDLE
"""

SCRIPTS["s08_cancel.zscript"] = """# id: s08-cancel
# schema: pinyin.full
# options: page=3
T nihao
ASSERT_COMPOSING
ESC
ASSERT_IDLE
ASSERT_PAGE -
ASSERT_EFFECTS none
T shijie
ASSERT_COMPOSING
ESC
ASSERT_IDLE
"""

SCRIPTS["s09_commit_raw.zscript"] = """# id: s09-commit-raw
# schema: pinyin.full
# options: page=3
T ni
ASSERT_PAGE 你|尼|泥
RAW
EXPECT_COMMIT ni
ASSERT_EFFECTS commit
ASSERT_IDLE
ASSERT_PAGE -
T abcd
ASSERT_COMPOSING
RAW
EXPECT_COMMIT abcd
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["s10_enter_commit.zscript"] = """# id: s10-enter-commit
# schema: pinyin.full
# options: page=7
T nihao
ENTER
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
ASSERT_PAGE -
"""

SCRIPTS["s11_page_size_3_select.zscript"] = """# id: s11-page-size-3-select
# schema: pinyin.full
# options: page=3
T nihao
P +1
ASSERT_PAGE 尼|泥|逆
S 2
EXPECT_COMMIT 逆
ASSERT_EFFECTS commit+persist
ASSERT_COMPOSING
ASSERT_PREEDIT hao
ASSERT_PAGE 好|号|毫
ENTER
EXPECT_COMMIT 好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
"""

SCRIPTS["s12_page_size_5.zscript"] = """# id: s12-page-size-5
# schema: pinyin.full
# options: page=5
T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥
P +1
ASSERT_PAGE 逆|拟|腻|倪|霓
S 4
EXPECT_COMMIT 霓
ASSERT_EFFECTS commit+persist
ASSERT_PREEDIT hao
ENTER
EXPECT_COMMIT 好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
"""

SCRIPTS["s13_page_size_7.zscript"] = """# id: s13-page-size-7
# schema: pinyin.full
# options: page=7
T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
P +1
ASSERT_PAGE 腻|倪|霓|匿|妮|溺|昵
S 1
EXPECT_COMMIT 倪
ASSERT_EFFECTS commit+persist
ASSERT_PREEDIT hao
ENTER
EXPECT_COMMIT 好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
"""

SCRIPTS["s14_page_size_9.zscript"] = """# id: s14-page-size-9
# schema: pinyin.full
# options: page=9
T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟|腻|倪
P +1
ASSERT_PAGE 霓|匿|妮|溺|昵|睨|旎|怩|猊
S 5
EXPECT_COMMIT 睨
ASSERT_PREEDIT hao
ESC
ASSERT_IDLE
"""

SCRIPTS["s15_option_hot_update.zscript"] = """# id: s15-option-hot-update
# schema: pinyin.full
# options: page=7
T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
ASSERT_PREEDIT nihao
OPT page=3
ASSERT_PAGE 你好|拟好|你
ASSERT_PREEDIT nihao
ASSERT_COMPOSING
OPT fuzzy=zh-z,ch-c,sh-s
ASSERT_PREEDIT nihao
OPT fuzzy=none page=7
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
OPT traditional=1
ASSERT_PREEDIT nihao
OPT traditional=0 emoji=1 emoji=0
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
ASSERT_PREEDIT nihao
ESC
ASSERT_IDLE
"""

SCRIPTS["s16_single_letter.zscript"] = """# id: s16-single-letter
# schema: pinyin.full
# options: page=3
T a
ASSERT_PAGE 啊|阿|吖
ASSERT_PREEDIT a
ASSERT_COMPOSING
B
ASSERT_IDLE
ASSERT_PAGE -
"""

SCRIPTS["s17_empty_noop.zscript"] = """# id: s17-empty-noop
# schema: pinyin.full
# options: page=3
B
ASSERT_IDLE
ASSERT_PAGE -
ASSERT_EFFECTS none
DEL
ASSERT_IDLE
ASSERT_EFFECTS none
P +1
ASSERT_IDLE
ASSERT_EFFECTS none
S 0
ASSERT_IDLE
ASSERT_EFFECTS none
ENTER
ASSERT_IDLE
ASSERT_EFFECTS none
ESC
ASSERT_IDLE
ASSERT_EFFECTS none
RAW
ASSERT_IDLE
ASSERT_EFFECTS none
T nihao
ASSERT_COMPOSING
"""

SCRIPTS["s18_invalid_char.zscript"] = """# id: s18-invalid-char
# schema: pinyin.full
# options: page=3
T 1
ASSERT_EFFECTS beep
ASSERT_IDLE
ASSERT_PAGE -
T ni
ASSERT_PAGE 你|尼|泥
ASSERT_PREEDIT ni
T 1
ASSERT_EFFECTS beep
ASSERT_PREEDIT ni
ASSERT_PAGE 你|尼|泥
ESC
ASSERT_IDLE
"""

SCRIPTS["s19_long_64_keys.zscript"] = """# id: s19-long-64-keys
# schema: pinyin.full
# options: page=3
T {a64}
ASSERT_PREEDIT {a64}
ASSERT_CURSOR 64
ASSERT_COMPOSING
B
ASSERT_PREEDIT {a63}
ASSERT_CURSOR 63
ESC
ASSERT_IDLE
""".format(a64="a" * 64, a63="a" * 63)

SCRIPTS["s20_raw_overflow.zscript"] = """# id: s20-raw-overflow
# schema: pinyin.full
# options: page=3
T {a130}
ASSERT_PREEDIT {a128}
ASSERT_CURSOR 128
ASSERT_EFFECTS beep
ASSERT_COMPOSING
B
ASSERT_PREEDIT {a127}
ESC
ASSERT_IDLE
""".format(a130="a" * 130, a128="a" * 128, a127="a" * 127)

SCRIPTS["s21_fixture_user.zscript"] = """# id: s21-fixture-user
# schema: pinyin.full
# options: page=3
# user: fixture:user_basic.tsv
T nihao
ASSERT_PAGE 您很好|你好|拟好
S 0
EXPECT_COMMIT 您很好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
"""

SCRIPTS["s22_learn_immediate.zscript"] = """# id: s22-learn-immediate
# schema: pinyin.full
# options: page=7
T nihao
S 1
EXPECT_COMMIT 拟好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
T nihao
S 0
EXPECT_COMMIT 拟好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
"""

SCRIPTS["s23_learn_off.zscript"] = """# id: s23-learn-off
# schema: pinyin.full
# options: page=3;learn=0
T nihao
S 2
EXPECT_COMMIT 你
ASSERT_EFFECTS commit
ASSERT_COMPOSING
ASSERT_PREEDIT hao
ENTER
EXPECT_COMMIT 好
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["s24_move_cursor_insert.zscript"] = """# id: s24-move-cursor-insert
# schema: pinyin.full
# options: page=3
T nihao
M -2 c
ASSERT_CURSOR 3
T X
ASSERT_PREEDIT nihxao
ASSERT_CURSOR 4
B
ASSERT_PREEDIT nihao
ASSERT_CURSOR 3
ESC
ASSERT_IDLE
"""

SCRIPTS["s25_learn_toggle_hot.zscript"] = """# id: s25-learn-toggle-hot
# schema: pinyin.full
# options: page=3
T nihao
OPT learn=0
ASSERT_PREEDIT nihao
ASSERT_COMPOSING
S 0
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit
ASSERT_IDLE
"""


def main():
    os.makedirs(os.path.join(BASE, "fixtures"), exist_ok=True)
    os.makedirs(os.path.join(BASE, "session"), exist_ok=True)
    for name, content in FIXTURES.items():
        with open(os.path.join(BASE, "fixtures", name), "w", encoding="utf-8", newline="\n") as f:
            f.write(content)
    for name, content in SCRIPTS.items():
        with open(os.path.join(BASE, "session", name), "w", encoding="utf-8", newline="\n") as f:
            f.write(content)
    print("wrote {} scripts, {} fixtures".format(len(SCRIPTS), len(FIXTURES)))


if __name__ == "__main__":
    main()
