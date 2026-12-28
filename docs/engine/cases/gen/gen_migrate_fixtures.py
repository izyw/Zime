#!/usr/bin/env python3
"""生成 `engine-compiler migrate` 的旧数据 fixture（docs/engine/cases/fixtures/migrate/）。

目录结构模拟旧 Zime 数据根（`%LOCALAPPDATA%\\Zime`）：
  pinned.tsv / custom_words.tsv / learned_words.tsv / phrases.tsv / userfreq.tsv / suppressed.tsv
  rime/user/installation.yaml
  rime/sync/user-a/pinyin.userdb.txt（本地快照：含正频、负频墓碑与 4 行坏行）
  rime/sync/user-b/pinyin.userdb.txt（另一台设备快照：同键合并、新负频忽略、新正频插入）
  dict_source/（最小 rime-ice 风格词库，供 `engine-compiler build` 产出 `--data` 词典索引）

用法：python docs/engine/cases/gen/gen_migrate_fixtures.py
"""
import os

BASE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "fixtures", "migrate")


def write(rel: str, text: str):
    path = os.path.join(BASE, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


# ---- 旧 Zime 数据（语义见 crates/zime-server/src/main.rs / dict.rs）----

write(
    "rime/user/installation.yaml",
    "distribution_name: Zime\n"
    "installation_id: mig-user-a\n"
    "sync_dir: E:/test/engine/migrate/sync\n",
)

write(
    "rime/sync/user-a/pinyin.userdb.txt",
    "# Rime user dictionary\n"
    "#@/db_name\tpinyin.userdb\n"
    "#@/db_type\tuserdb\n"
    "#@/rime_version\t1.19.0\n"
    "#@/tick\t120\n"
    "#@/user_id\tuser-a\n"
    "ni hao \t你好\tc=5 d=10 t=100\n"
    "zhong guo \t中国\tc=3 d=4 t=200\n"
    "guo jia \t国家\tc=-2 d=1 t=20\n"
    "bad-single-line\n"
    " \t空码\tc=1 d=1 t=1\n"
    "hao \t\tc=1 d=1 t=1\n"
    "hao \t好\tc=0 d=0 t=0\n",
)

write(
    "rime/sync/user-b/pinyin.userdb.txt",
    "# Rime user dictionary\n"
    "#@/db_name\tpinyin.userdb\n"
    "#@/db_type\tuserdb\n"
    "#@/rime_version\t1.19.0\n"
    "#@/tick\t300\n"
    "#@/user_id\tuser-b\n"
    "ni hao \t你好\tc=8 d=2 t=90\n"
    "zhong guo \t中国\tc=2 d=9 t=500\n"
    "guo jia \t国家\tc=-1 d=3 t=30\n"
    "xin shi \t新词\tc=-5 d=1 t=10\n"
    "shang hai \t上海\tc=4 d=7 t=300\n",
)

write(
    "pinned.tsv",
    "# 旧版置顶：拼写<TAB>词；无 TAB 为通配拼写（靠词文本反查读音）\n"
    "zongguo\t总过\n"
    "上海\n"
    "gongyuan\t公园\n",
)

write(
    "custom_words.tsv",
    "gongyuan\t公园\n",
)

write(
    "learned_words.tsv",
    "woxihuanni\t我喜欢你\n"
    "zhongguo\t中国\n",
)

write(
    "phrases.tsv",
    "# 旧版自定义短语：代码<TAB>正文（换行为字面 \\n）\n"
    "sj\t时间\\n第二行\n"
    "rq\t今天是 {date}\n"
    "dz\t北京市朝阳区\\n100000\n"
    "dz\t北京市朝阳区\\n100000\n"
    "bad!\t非法代码\n"
    + "a" * 33 + "\t33 位码太长\n"
    "toolong\t" + "字" * 1001 + "\n"
    "badcode\t含\t制表符\n",
)

write(
    "userfreq.tsv",
    "真好棒\t5\n"
    "真好棒\t9\n"
    "上海\t12\n"
    "公园\t6\n"
    "中国\t2\n"
    "未映射词\t7\n"
    "公园\t0\n"
    "上海\tabc\n"
    "无制表符行\n",
)

write(
    "suppressed.tsv",
    "# 拼写<TAB>词<TAB>时间；拼写 `-` 为通配\n"
    "gongyuan\t公园\t1700000000\n"
    "-\t中国\t1700000000\n",
)

# ---- 最小词典源（与 engine/crates/engine-compiler/tests/compile.rs 的 fixture 同构）----

write(
    "dict_source/rime_ice.dict.yaml",
    "---\nname: rime_ice\nimport_tables:\n  - cn_dicts/8105\n  - cn_dicts/base\n  - cn_dicts/ext\n  - cn_dicts/tencent\n...\n",
)
write(
    "dict_source/cn_dicts/8105.dict.yaml",
    "---\nname: 8105\ncolumns:\n  - text\n  - pinyin\n  - weight\n...\n"
    "去\tqu\t5000000\n公\tgong\t1000000\n园\tyuan\t900000\n玩\twan\t658958\n"
    "完\twan\t1623350\n万\twan\t1201402\n晚\twan\t904532\n"
    "真\tzhen\t1000000\n好\thao\t2000000\n棒\tbang\t800000\n"
    "中\tzhong\t3000000\n国\tguo\t2000000\n总\tzong\t500000\n过\tguo\t900000\n"
    "上\tshang\t3000000\n海\thai\t2000000\n桑\tsang\t300000\n"
    "心\txin\t1500000\n新\txin\t2000000\n行\txing\t800000\n",
)
write(
    "dict_source/cn_dicts/base.dict.yaml",
    "---\nname: base\n...\n"
    "公园\tgong yuan\t490000\n中国\tzhong guo\t5000000\n"
    "总过\tzong guo\t1000\n上海\tshang hai\t4000000\n",
)
write(
    "dict_source/cn_dicts/ext.dict.yaml",
    "---\nname: ext\n...\n真好棒\tzhen hao bang\t100\n",
)
write(
    "dict_source/cn_dicts/tencent.dict.yaml",
    "---\nname: tencent\ncolumns:\n  - text\n  - weight\n...\n去公园玩\t100\n",
)

print("OK migrate fixtures ->", os.path.normpath(BASE))
