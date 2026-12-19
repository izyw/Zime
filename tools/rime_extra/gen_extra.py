# -*- coding: utf-8 -*-
"""生成并安装 Zime 增强词库（zime_extra / zime_extra_pin）到 rime shared 目录。

用法：
  python tools/rime_extra/gen_extra.py            # 只生成 dict 文件到本目录
  python tools/rime_extra/gen_extra.py --install  # 生成 + 安装到 C:/Program Files/Zime/rime/shared

设计：
- 权重高于 rime-ice 的 base/ext/tencent，输入完整拼音时热词/新词/人名排在最前；
- 无注音词条由字表自动注音（columns: text, weight）；多音字特例写在 zime_extra_pin
  （columns: text, pinyin, weight）避免自动注音读错。
"""
import os
import shutil
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SHARED = r"C:\Program Files\Zime\rime\shared"
CN_DICTS = os.path.join(SHARED, "cn_dicts")

# 权重段：越高越靠前。基础词库常见词 2~3 万，tencent 大库 100 起，这里统一 3e5~8e5。
GROUPS = [
    (800000, "人物/时政",
     "特朗普 马斯克 普京 泽连斯基 内塔尼亚胡 马克龙 奥巴马 哈里斯 鲍威尔 黄仁勋 雷军 任正非 "
     "张一鸣 梁文锋 董宇辉 俞敏洪".split()),
    (550000, "科技/AI/新能源",
     "英伟达 台积电 光刻机 半导体 大模型 人工智能 算力 鸿蒙 比亚迪 小米汽车 问界 蔚来 小鹏汽车 "
     "理想汽车 自动驾驶 智能驾驶 新能源 充电桩 续航 混动 增程 通义千问 文心一言 豆包 智谱 "
     "月之暗面 零一万物 机器学习 深度学习 神经网络 大语言模型 智能体 生成式".split()),
    (450000, "影视/游戏/体育/娱乐",
     "黑神话悟空 黑悟空 流浪地球 三体 原神 王者荣耀 和平精英 崩坏星穹铁道 英雄联盟 无畏契约 "
     "三角洲行动 全红婵 孙颖莎 樊振东 王楚钦 郑钦文 潘展乐 谷爱凌 苏炳添 梅西 姆巴佩 哈兰德 "
     "詹姆斯 库里 杜兰特 周杰伦 刀郎 邓紫棋 周深 王菲 刘德华 贾玲 沈腾 吴京 易烊千玺 肖战 "
     "王一博 迪丽热巴 杨幂 赵丽颖 刘亦菲 周星驰 米哈游".split()),
    (400000, "热词/品牌/食品",
     "出包 内卷 躺平 摆烂 破防 社恐 社牛 显眼包 电子榨菜 搭子 饭搭子 旅游搭子 松弛感 情绪价值 多巴胺 "
     "内啡肽 绝绝子 尊嘟假嘟 公主请上车 班味 牛马 脆皮大学生 特种兵旅游 嘴替 精神内耗 内耗 "
     "遥遥领先 赢麻了 摸鱼 打工人 早八 干饭 干饭人 薅羊毛 剁手 吃瓜 吃瓜群众 躺赢 逆袭 瑞幸 "
     "瑞幸咖啡 蜜雪冰城 霸王茶姬 喜茶 奈雪的茶 山姆会员店 盒马 胖东来 得物 闲鱼 携程 飞猪 钉钉 "
     "飞书 腾讯会议 企业微信 剪映 哔哩哔哩 小红书 麻辣烫 螺蛳粉 生椰拿铁 酱香拿铁 淄博烧烤 "
     "天水麻辣烫 预制菜 隔夜菜 轻食 露营".split()),
    (350000, "政策/经济",
     "美联储 降息 加息 通胀 通缩 量化宽松 新质生产力 低空经济 碳中和 碳达峰 延迟退休 个人养老金 "
     "房住不炒 保交楼 专项债 城投债 以旧换新 设备更新 消费券 过境免签 离境退税 单边主义 贸易战 "
     "关税 供应链 产业链".split()),
    (300000, "商业/互联网新词",
     "赋能 闭环 对齐 复盘 迭代 内测 公测 拉新 留存 私域 公域 直播带货 短视频 流量密码 破圈 出圈 "
     "爆款 种草 长尾 下沉市场 性价比 平替 用户画像 护城河 降本增效".split()),
]

# 多音字/特殊读音（手写注音，避免字表自动注音读错）。
PIN = [
    ("拜登", "bai deng", 800000),
    ("拜登", "bi den", 700000),   # 别名：用户按英文习惯打 biden 也能出「拜登」
    ("哪吒", "ne zha", 500000),
    ("单依纯", "shan yi chun", 400000),
    ("钟睒睒", "zhong shan shan", 400000),
    ("转化率", "zhuan hua lv", 300000),
]


def build():
    seen = {}
    lines = []
    for weight, label, words in GROUPS:
        for w in words:
            if w in seen:
                raise SystemExit("重复词条：%s（%s / %s）" % (w, seen[w], label))
            seen[w] = label
            lines.append("%s\t%d" % (w, weight))
    head = (
        "# Zime 增强词库（新词 / 热词 / 人名 / 品牌 / 新术语）\n"
        "# 由 Zime 随安装包内置；import_tables 里排在其余词库之前，重复词条以这里的高权重为准。\n"
        "# 无注音词条由字表自动注音；多音字特例见 zime_extra_pin.dict.yaml。\n"
        "---\n"
        "name: zime_extra\n"
        "version: \"1.2.3\"\n"
        "sort: by_weight\n"
        "columns:\n"
        "  - text\n"
        "  - weight\n"
        "...\n"
    )
    out = os.path.join(HERE, "zime_extra.dict.yaml")
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write(head)
        f.write("\n".join(lines) + "\n")

    pin_head = (
        "# Zime 增强词库 · 手写注音（多音字特例与英文式别名）\n"
        "---\n"
        "name: zime_extra_pin\n"
        "version: \"1.2.3\"\n"
        "sort: by_weight\n"
        "columns:\n"
        "  - text\n"
        "  - pinyin\n"
        "  - weight\n"
        "...\n"
    )
    out2 = os.path.join(HERE, "zime_extra_pin.dict.yaml")
    with open(out2, "w", encoding="utf-8", newline="\n") as f:
        f.write(pin_head)
        for w, py, wt in PIN:
            f.write("%s\t%s\t%d\n" % (w, py, wt))
    print("生成 %s（%d 词）与 %s（%d 词）" % (out, len(lines), out2, len(PIN)))


def install():
    for name in ("zime_extra.dict.yaml", "zime_extra_pin.dict.yaml"):
        shutil.copy2(os.path.join(HERE, name), os.path.join(CN_DICTS, name))
        print("安装", name)
    src = os.path.join(SHARED, "rime_ice.dict.yaml")
    s = open(src, encoding="utf-8").read()
    if "cn_dicts/zime_extra " in s or "cn_dicts/zime_extra\n" in s:
        print("rime_ice.dict.yaml 已含 zime_extra，跳过")
        return
    marker = "import_tables:\n"
    assert marker in s, "找不到 import_tables 段"
    ins = (
        "import_tables:\n"
        "  - cn_dicts/zime_extra      # Zime 增强词库（热词/人名/品牌/新术语，高权重）\n"
        "  - cn_dicts/zime_extra_pin  # Zime 增强词库 · 手写注音（多音字特例）\n"
    )
    s = s.replace(marker, ins, 1)
    open(src, "w", encoding="utf-8", newline="\n").write(s)
    print("已更新", src)


if __name__ == "__main__":
    build()
    if "--install" in sys.argv:
        install()
