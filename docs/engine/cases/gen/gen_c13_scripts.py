#!/usr/bin/env python3
"""生成 C13 用户词管理 / 置顶 / 删除墓碑 / 自定义短语 / TSV 导入导出会话脚本。

覆盖：学习前移、置顶/取消置顶、置顶 > 短语 > 普通、短语展示标题与展开上屏、
多行正文、{date}/{time}/{datetime} 变量（CTX 注入 now）、无上下文不展开、
同码多条顺序、超长标题截断、learn=0、拼音代码命中、压过日期触发词、
删除墓碑不复活、导入重学恢复、TSV fixture 往返逐字节一致、导入置顶与短语即时生效、
清空 phrases/pinned/learned/erased、越界 PIN/ERASE noop、简繁不转换短语字面文本。

用法：python docs/engine/cases/gen/gen_c13_scripts.py
"""
import os

BASE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")

HEADER1 = "# Zime 引擎用户层 TSV v1（kind=word 已学词 / pin 置顶 / erase 删除墓碑 / phrase 自定义短语）\n"
HEADER2 = "# 列：kind<TAB>text<TAB>code<TAB>count；word/pin/erase 的 code 为空格分隔的规范音节；text 中 \\t \\n \\r \\\\ 转义\n"
TABLE = "kind\ttext\tcode\tcount\n"

FIXTURES = {
    # 四类齐全的 TSV v1 fixture：标准头 + 标准排序（word→pin→erase→phrase），
    # 导入后再导出应与本文件逐字节一致。
    "c13_user_full.tsv": (
        HEADER1
        + HEADER2
        + TABLE
        + "word\t拟好\tni hao\t3\n"
        + "pin\t您很好\tni hao\t0\n"
        + "erase\t你好\tni hao\t0\n"
        + "phrase\t北京市朝阳区\\n100000\tdz\t0\n"
    ),
    # 导入 word 行以清除“你好”的删除墓碑（重新学习恢复）。
    "c13_word_hello.tsv": (
        HEADER1 + HEADER2 + TABLE + "word\t你好\tni hao\t1\n"
    ),
    # 导入置顶词与短语：会话内即时生效。
    "c13_import_pin_phrase.tsv": (
        HEADER1
        + HEADER2
        + TABLE
        + "pin\t你号\tni hao\t0\n"
        + "phrase\t测试短语\tdz\t0\n"
    ),
    # c13_20 导出字节比对：学习“拟好”一次 → 删除“你好” → 置顶“拟好” → 短语 dz。
    "c13_export_expected.tsv": (
        HEADER1
        + HEADER2
        + TABLE
        + "word\t拟好\tni hao\t1\n"
        + "pin\t拟好\tni hao\t0\n"
        + "erase\t你好\tni hao\t0\n"
        + "phrase\t地址\tdz\t0\n"
    ),
}

SCRIPTS = {}

SCRIPTS["c13_01_learn_to_front.zscript"] = """# id: c13-01-learn-to-front
# schema: pinyin.full
# options: page=7
# user: clean
T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
S 1
EXPECT_COMMIT 拟好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
T nihao
ASSERT_PAGE 拟好|你好|你|尼|泥|逆|拟
S 0
EXPECT_COMMIT 拟好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
"""

SCRIPTS["c13_02_pin_toggle.zscript"] = """# id: c13-02-pin-toggle
# schema: pinyin.full
# options: page=7
# user: clean
T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
PIN 1
ASSERT_PAGE 拟好|你好|你|尼|泥|逆|拟
ASSERT_COMPOSING
PIN 0
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
ASSERT_SELECTED 0
ESC
ASSERT_IDLE
"""

SCRIPTS["c13_03_pin_beats_phrase.zscript"] = """# id: c13-03-pin-beats-phrase
# schema: pinyin.full
# options: page=7
# user: clean
PHRASE nihao 短语正文
T nihao
ASSERT_PAGE 短语正文|你好|拟好|你|尼|泥|逆
PIN 2
ASSERT_PAGE 拟好|短语正文|你好|你|尼|泥|逆
S 0
EXPECT_COMMIT 拟好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
"""

SCRIPTS["c13_04_phrase_basic.zscript"] = """# id: c13-04-phrase-basic
# schema: pinyin.full
# options: page=6
# user: clean
PHRASE dz 地址
T dz
ASSERT_PAGE 地址|导致|电子|多种|动作|打造
ASSERT_SELECTED 0
S 0
EXPECT_COMMIT 地址
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_05_phrase_multiline.zscript"] = """# id: c13-05-phrase-multiline
# schema: pinyin.full
# options: page=3
# user: clean
PHRASE dz 北京市朝阳区\\n100000
T dz
ASSERT_PAGE 北京市朝阳区|地址|导致
S 0
EXPECT_COMMIT 北京市朝阳区\\n100000
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_06_phrase_context.zscript"] = """# id: c13-06-phrase-context
# schema: pinyin.full
# options: page=7
# user: clean
CTX now=2026-12-28T09:05
PHRASE rq 今天 {date} {time} {datetime}
T rq
ASSERT_PAGE 今天 {date} {time} {dateti…|2026-12-28|2026/12/28|2026.12.28|20261228|2026年12月28日
S 0
EXPECT_COMMIT 今天 2026-12-28 09:05 2026-12-28 09:05
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_07_phrase_noctx.zscript"] = """# id: c13-07-phrase-noctx
# schema: pinyin.full
# options: page=1
# user: clean
PHRASE rq 今日 {date} {time}
T rq
ASSERT_PAGE 今日 {date} {time}
S 0
EXPECT_COMMIT 今日 {date} {time}
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_08_phrase_order.zscript"] = """# id: c13-08-phrase-order
# schema: pinyin.full
# options: page=2
# user: clean
PHRASE dm 一条
PHRASE dm 二条
T dm
ASSERT_PAGE 一条|二条
S 1
EXPECT_COMMIT 二条
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_09_phrase_title_trunc.zscript"] = """# id: c13-09-phrase-title-trunc
# schema: pinyin.full
# options: page=1
# user: clean
PHRASE cd 一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十\\n第二行
T cd
ASSERT_PAGE 一二三四五六七八九十一二三四五六七八九十一二三四…
S 0
EXPECT_COMMIT 一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十\\n第二行
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_10_phrase_learn_off.zscript"] = """# id: c13-10-phrase-learn-off
# schema: pinyin.full
# options: page=1;learn=0
# user: clean
PHRASE dz 地址
T dz
ASSERT_PAGE 地址
S 0
EXPECT_COMMIT 地址
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_11_phrase_pinyin_code.zscript"] = """# id: c13-11-phrase-pinyin-code
# schema: pinyin.full
# options: page=7
# user: clean
PHRASE nihao 短语正文
T nihao
ASSERT_PAGE 短语正文|你好|拟好|你|尼|泥|逆
S 0
EXPECT_COMMIT 短语正文
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_12_phrase_over_date.zscript"] = """# id: c13-12-phrase-over-date
# schema: pinyin.full
# options: page=1
# user: clean
CTX now=2026-12-28T09:05
PHRASE rq 今天
T rq
ASSERT_PAGE 今天
S 0
EXPECT_COMMIT 今天
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_13_erase_tombstone.zscript"] = """# id: c13-13-erase-tombstone
# schema: pinyin.full
# options: page=7
# user: clean
T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
ERASE 0
ASSERT_PAGE 拟好|你|尼|泥|逆|拟|腻
ASSERT_COMPOSING
ESC
ASSERT_IDLE
T nihao
ASSERT_PAGE 拟好|你|尼|泥|逆|拟|腻
ESC
ASSERT_IDLE
"""

SCRIPTS["c13_14_erase_import_recover.zscript"] = """# id: c13-14-erase-import-recover
# schema: pinyin.full
# options: page=7
# user: clean
T nihao
ERASE 0
ASSERT_PAGE 拟好|你|尼|泥|逆|拟|腻
ESC
ASSERT_IDLE
T nihao
ASSERT_PAGE 拟好|你|尼|泥|逆|拟|腻
IMPORT c13_word_hello.tsv
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
S 0
EXPECT_COMMIT 你好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
"""

SCRIPTS["c13_15_import_pin_phrase.zscript"] = """# id: c13-15-import-pin-phrase
# schema: pinyin.full
# options: page=7
# user: clean
T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
IMPORT c13_import_pin_phrase.tsv
ASSERT_PAGE 你号|你好|拟好|你|尼|泥|逆
ESC
ASSERT_IDLE
T dz
ASSERT_PAGE 测试短语|地址|导致|电子|多种|动作|打造
ESC
ASSERT_IDLE
"""

SCRIPTS["c13_16_clear_phrases.zscript"] = """# id: c13-16-clear-phrases
# schema: pinyin.full
# options: page=1;abbrev=0
# user: clean
PHRASE zz 测试短语
T zz
ASSERT_PAGE 测试短语
CLEAR phrases
ASSERT_PAGE ZZZ
CLEAR phrases
ASSERT_PAGE ZZZ
ESC
ASSERT_IDLE
"""

SCRIPTS["c13_17_clear_kinds.zscript"] = """# id: c13-17-clear-kinds
# schema: pinyin.full
# options: page=7
# user: clean
T nihao
S 1
EXPECT_COMMIT 拟好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
T nihao
ASSERT_PAGE 拟好|你好|你|尼|泥|逆|拟
PIN 0
ASSERT_PAGE 拟好|你好|你|尼|泥|逆|拟
CLEAR pinned
ASSERT_PAGE 拟好|你好|你|尼|泥|逆|拟
CLEAR learned
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
PHRASE nihao 短语正文
ASSERT_PAGE 短语正文|你好|拟好|你|尼|泥|逆
CLEAR phrases
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
CLEAR all
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
ESC
ASSERT_IDLE
"""

SCRIPTS["c13_18_clear_erased.zscript"] = """# id: c13-18-clear-erased
# schema: pinyin.full
# options: page=7
# user: clean
T nihao
ERASE 0
ASSERT_PAGE 拟好|你|尼|泥|逆|拟|腻
CLEAR erased
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
ESC
ASSERT_IDLE
"""

SCRIPTS["c13_19_fixture_roundtrip.zscript"] = """# id: c13-19-fixture-roundtrip
# schema: pinyin.full
# options: page=7
# user: tsv:c13_user_full.tsv
T nihao
ASSERT_PAGE 您很好|拟好|你|尼|泥|逆|拟
ASSERT_EXPORT c13_user_full.tsv
ESC
ASSERT_IDLE
T dz
ASSERT_PAGE 北京市朝阳区|地址|导致|电子|多种|动作|打造
S 0
EXPECT_COMMIT 北京市朝阳区\\n100000
ASSERT_EFFECTS commit
ASSERT_IDLE
"""

SCRIPTS["c13_20_export_bytes.zscript"] = """# id: c13-20-export-bytes
# schema: pinyin.full
# options: page=7
# user: clean
T nihao
S 1
EXPECT_COMMIT 拟好
ASSERT_EFFECTS commit+persist
ASSERT_IDLE
T nihao
ASSERT_PAGE 拟好|你好|你|尼|泥|逆|拟
ERASE 1
ASSERT_PAGE 拟好|你|尼|泥|逆|拟|腻
PIN 0
PHRASE dz 地址
ASSERT_EXPORT c13_export_expected.tsv
ESC
ASSERT_IDLE
"""

SCRIPTS["c13_21_invalid_ops_noop.zscript"] = """# id: c13-21-invalid-ops-noop
# schema: pinyin.full
# options: page=7
# user: clean
T nihao
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
PIN 99
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
ERASE 9
ASSERT_PAGE 你好|拟好|你|尼|泥|逆|拟
ASSERT_EFFECTS none
ASSERT_SELECTED 0
ESC
ASSERT_IDLE
"""

SCRIPTS["c13_22_traditional_phrase.zscript"] = """# id: c13-22-traditional-phrase
# schema: pinyin.full
# options: page=1;traditional=1
# user: clean
PHRASE dz 这个地址
T dz
ASSERT_PAGE 这个地址
S 0
EXPECT_COMMIT 这个地址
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
