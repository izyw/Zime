//! 协议级基准与引擎体检工具（实机实验脚本之一）。
//!
//! 直接经命名管道与 zime-server 对话，逐项实测：
//! 1. 管道往返 / 新建连接握手 / 候选 / 翻页 / 上屏 的延迟分布（P50/P95/P99/max）；
//! 2. 候选完整性（每页条目数、无重复、翻页可达末页、不越界、长拼写/非法拼写、Emoji 开关）；
//! 3. 四套输入方案（全拼 + 自然码/微软/小鹤双拼）逐词命中；
//! 4. 词库强度（内置常用词/短语/整句语料：首候选命中率、前 9 命中率、整句命中率）；
//! 5. 服务资源占用（内存/句柄/GDI）与长循环后的泄漏增量、多客户端并发可用性；
//! 6. `--restart <server.exe>` 时顺带测「冷启动 → 可服务」耗时。
//!
//! 用法：
//!   zime-bench [--md 输出.md] [--trials N]
//!   zime-bench --restart <server.exe> [--shutdown-after] [--md 输出.md]
//!   zime-bench --spawn   <server.exe> [--md 输出.md]
//!
//! 说明：CAND 的 sink 参数传 0（不回传点击），不影响候选窗显示与候选返回；
//! 结束时会把方案/Emoji 配置恢复为运行前的值。

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const PIPE_NAME: &str = r"\\.\pipe\zime-server";
const PROTO_VERSION: u32 = 5;

// ---------------------------------------------------------------------------
// 管道客户端
// ---------------------------------------------------------------------------

struct Pipe {
    file: std::fs::File,
    buf: Vec<u8>,
}

impl Pipe {
    /// 连接并握手（不打印错误）。
    fn connect() -> Option<Pipe> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(PIPE_NAME)
            .ok()?;
        let mut p = Pipe {
            file,
            buf: Vec::new(),
        };
        let resp = p.request(&format!("HELLO {}\n", PROTO_VERSION))?;
        if resp.starts_with(&format!("OK {} ", PROTO_VERSION)) {
            Some(p)
        } else {
            None
        }
    }

    fn request(&mut self, line: &str) -> Option<String> {
        self.file.write_all(line.as_bytes()).ok()?;
        loop {
            if let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
                let raw: Vec<u8> = self.buf.drain(..=pos).collect();
                return Some(String::from_utf8_lossy(&raw).into_owned());
            }
            let mut tmp = [0u8; 8192];
            let n = self.file.read(&mut tmp).ok()?;
            if n == 0 {
                return None;
            }
            self.buf.extend_from_slice(&tmp[..n]);
        }
    }

    fn ping(&mut self) -> Option<String> {
        self.request("PING\n")
    }

    fn cand(&mut self, spelling: &str) -> Option<Vec<String>> {
        let resp = self.request(&format!("CAND {} 0 0 0\n", hex_encode(spelling)))?;
        parse_list(&resp)
    }

    fn flip(&mut self, forward: bool) -> Option<Vec<String>> {
        let resp = self.request(&format!("FLIP {}\n", if forward { "1" } else { "-1" }))?;
        parse_list(&resp)
    }

    fn commit(&mut self, spelling: &str, idx: usize) -> Option<String> {
        let resp = self.request(&format!("COMMIT {} {}\n", hex_encode(spelling), idx))?;
        hex_decode(resp.strip_prefix("TEXT ")?.trim())
    }

    fn hide(&mut self) -> Option<String> {
        self.request("HIDE\n")
    }

    fn conf(&mut self) -> Option<(String, bool)> {
        let resp = self.request("CONF\n")?;
        let rest = resp.trim().strip_prefix("CONF ")?;
        let mut schema = String::new();
        let mut emoji = false;
        for tok in rest.split_whitespace() {
            if let Some(v) = tok.strip_prefix("schema=") {
                schema = v.to_string();
            } else if let Some(v) = tok.strip_prefix("emoji=") {
                emoji = v == "1";
            }
        }
        Some((schema, emoji))
    }

    fn set(&mut self, key: &str, val: &str) -> Option<String> {
        self.request(&format!("SET {} {}\n", key, val))
    }

    fn shutdown(&mut self) -> Option<String> {
        self.request("SHUTDOWN\n")
    }
}

fn hex_encode(s: &str) -> String {
    s.bytes().map(|b| format!("{:02x}", b)).collect()
}

fn hex_decode(h: &str) -> Option<String> {
    let bytes = h.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let s = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(s, 16).ok()?);
    }
    String::from_utf8(out).ok()
}

/// 解析 `LIST <n> <hex…>`；`OK` 返回空表（FLIP 到边界时服务回 OK）。
fn parse_list(resp: &str) -> Option<Vec<String>> {
    let resp = resp.trim();
    if resp == "OK" {
        return Some(Vec::new());
    }
    let rest = resp.strip_prefix("LIST ")?;
    let mut it = rest.split_whitespace();
    let n: usize = it.next()?.parse().ok()?;
    let mut out = Vec::with_capacity(n);
    for tok in it.take(n) {
        out.push(hex_decode(tok)?);
    }
    if out.len() != n {
        return None;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// 统计
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Stats {
    n: usize,
    min: f64,
    p50: f64,
    p90: f64,
    p95: f64,
    p99: f64,
    max: f64,
    #[allow(dead_code)]
    mean: f64,
}

impl Stats {
    fn of(mut v: Vec<f64>) -> Stats {
        if v.is_empty() {
            return Stats::default();
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = v.len();
        let pct = |p: f64| -> f64 {
            let idx = ((n - 1) as f64 * p).round() as usize;
            v[idx.min(n - 1)]
        };
        Stats {
            n,
            min: v[0],
            p50: pct(0.50),
            p90: pct(0.90),
            p95: pct(0.95),
            p99: pct(0.99),
            max: v[n - 1],
            mean: v.iter().sum::<f64>() / n as f64,
        }
    }
}

/// 微秒 → 毫秒（保留 3 位小数的字符串）。
fn ms(us: f64) -> String {
    format!("{:.3}", us / 1000.0)
}

fn stats_line(label: &str, s: &Stats) -> String {
    format!(
        "| {} | {} | {} | {} | {} | {} | {} | {} |",
        label,
        s.n,
        ms(s.min),
        ms(s.p50),
        ms(s.p90),
        ms(s.p95),
        ms(s.p99),
        ms(s.max)
    )
}

const STATS_HEADER: &str = "| 项目 | 次数 | min(ms) | P50(ms) | P90(ms) | P95(ms) | P99(ms) | max(ms) |\n|---|---:|---:|---:|---:|---:|---:|---:|";

fn time_us<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let t0 = Instant::now();
    let v = f();
    (v, t0.elapsed().as_secs_f64() * 1e6)
}

// ---------------------------------------------------------------------------
// 词库强度语料（全拼）
// ---------------------------------------------------------------------------

/// 常用词/短语/整句（无音调拼音，首候选或前 9 命中即算命中）。
const DICT_CASES: &[(&str, &str)] = &[
    ("nihao", "你好"),
    ("shijie", "世界"),
    ("zhongguo", "中国"),
    ("beijing", "北京"),
    ("shanghai", "上海"),
    ("guangzhou", "广州"),
    ("shenzhen", "深圳"),
    ("women", "我们"),
    ("nimen", "你们"),
    ("tamen", "他们"),
    ("ziji", "自己"),
    ("shenme", "什么"),
    ("weishenme", "为什么"),
    ("zenmeyang", "怎么样"),
    ("jintian", "今天"),
    ("mingtian", "明天"),
    ("zuotian", "昨天"),
    ("xianzai", "现在"),
    ("shijian", "时间"),
    ("difang", "地方"),
    ("dongxi", "东西"),
    ("pengyou", "朋友"),
    ("jiaren", "家人"),
    ("laoshi", "老师"),
    ("xuesheng", "学生"),
    ("xuexiao", "学校"),
    ("gongzuo", "工作"),
    ("shenghuo", "生活"),
    ("shenti", "身体"),
    ("dianying", "电影"),
    ("yinyue", "音乐"),
    ("shouji", "手机"),
    ("diannao", "电脑"),
    ("wangluo", "网络"),
    ("ruanjian", "软件"),
    ("yingjian", "硬件"),
    ("chengxu", "程序"),
    ("shuru", "输入"),
    ("shurufa", "输入法"),
    ("jianpan", "键盘"),
    ("pingmu", "屏幕"),
    ("wendang", "文档"),
    ("ziliao", "资料"),
    ("xinxi", "信息"),
    ("zhishi", "知识"),
    ("wenti", "问题"),
    ("fangfa", "方法"),
    ("jiegou", "结构"),
    ("sheji", "设计"),
    ("shixian", "实现"),
    ("ceshi", "测试"),
    ("youhua", "优化"),
    ("xingneng", "性能"),
    ("sudu", "速度"),
    ("xiaolv", "效率"),
    ("zhiliang", "质量"),
    ("anquan", "安全"),
    ("wending", "稳定"),
    ("kekao", "可靠"),
    ("jianjie", "简洁"),
    ("meiguan", "美观"),
    ("shiyong", "实用"),
    ("qiangda", "强大"),
    ("fangbian", "方便"),
    ("kuaijie", "快捷"),
    ("zhunque", "准确"),
    ("liuchang", "流畅"),
    ("xiangying", "响应"),
    ("jishu", "技术"),
    ("kaifa", "开发"),
    ("kaifazhe", "开发者"),
    ("yonghu", "用户"),
    ("chanpin", "产品"),
    ("gongneng", "功能"),
    ("jiage", "价格"),
    ("shichang", "市场"),
    ("jingji", "经济"),
    ("lishi", "历史"),
    ("wenhua", "文化"),
    ("keji", "科技"),
    ("jiaoyu", "教育"),
    ("yiliao", "医疗"),
    ("lvyou", "旅游"),
    ("meishi", "美食"),
    ("yundong", "运动"),
    ("jiankang", "健康"),
    ("xingfu", "幸福"),
    ("kuaile", "快乐"),
    ("gaoxing", "高兴"),
    ("xihuan", "喜欢"),
    ("aiqing", "爱情"),
    ("jiating", "家庭"),
    ("haizi", "孩子"),
    ("fumu", "父母"),
    ("xiongdi", "兄弟"),
    ("jiemei", "姐妹"),
    ("tongxue", "同学"),
    ("tongshi", "同事"),
    ("gongsi", "公司"),
    ("qiye", "企业"),
    ("jingli", "经理"),
    ("yuangong", "员工"),
    ("xiangmu", "项目"),
    ("renwu", "任务"),
    ("mubiao", "目标"),
    ("jihua", "计划"),
    ("jieguo", "结果"),
    ("yuanyin", "原因"),
    ("tiaojian", "条件"),
    ("huanjing", "环境"),
    ("ziyuan", "资源"),
    ("nengli", "能力"),
    ("jingyan", "经验"),
    ("jihui", "机会"),
    ("tiaozhan", "挑战"),
    ("kunnan", "困难"),
    ("xiwang", "希望"),
    ("mengxiang", "梦想"),
    ("weilai", "未来"),
    ("guoqu", "过去"),
    ("kaishi", "开始"),
    ("jieshu", "结束"),
    ("jixu", "继续"),
    ("wancheng", "完成"),
    ("chenggong", "成功"),
    ("shibai", "失败"),
    ("nuli", "努力"),
    ("jianchi", "坚持"),
    ("fazhan", "发展"),
    ("jinbu", "进步"),
    ("bianhua", "变化"),
    ("gaibian", "改变"),
    ("jiejue", "解决"),
    ("chuli", "处理"),
    ("fenxi", "分析"),
    ("zongjie", "总结"),
    ("xuexi", "学习"),
    ("yuedu", "阅读"),
    ("xiezuo", "写作"),
    ("fanyi", "翻译"),
    ("lianxi", "练习"),
    ("fuxi", "复习"),
    ("kaoshi", "考试"),
    ("kafei", "咖啡"),
    ("pingguo", "苹果"),
    ("xiangjiao", "香蕉"),
    ("chifan", "吃饭"),
    ("shuijiao", "睡觉"),
    ("qichuang", "起床"),
    ("shuaya", "刷牙"),
    ("xilian", "洗脸"),
    ("shangban", "上班"),
    ("xiaban", "下班"),
    ("jiaban", "加班"),
    ("fangjia", "放假"),
    ("zhoumo", "周末"),
    ("xingqi", "星期"),
    ("shengri", "生日"),
    ("chunjie", "春节"),
    ("zhongqiu", "中秋"),
    ("guoqing", "国庆"),
    ("dianhua", "电话"),
    ("weixin", "微信"),
    ("youxiang", "邮箱"),
    ("mima", "密码"),
    ("zhanghao", "账号"),
    ("zhuce", "注册"),
    ("denglu", "登录"),
    ("xiazai", "下载"),
    ("shangchuan", "上传"),
    ("anzhuang", "安装"),
    ("xiezai", "卸载"),
    ("gengxin", "更新"),
    ("shengji", "升级"),
    ("beifen", "备份"),
    ("huifu", "恢复"),
    ("renminbi", "人民币"),
    ("gaotie", "高铁"),
    ("feiji", "飞机"),
    ("huoche", "火车"),
    ("qiche", "汽车"),
    ("zixingche", "自行车"),
    ("ditie", "地铁"),
    ("gongjiao", "公交"),
    ("yifanfengshun", "一帆风顺"),
    ("wanshiruyi", "万事如意"),
    ("xinniankuaile", "新年快乐"),
    ("xinxiangshicheng", "心想事成"),
    ("wuhuabamen", "五花八门"),
    ("qianfangbaiji", "千方百计"),
    ("zhonghuarenmingongheguo", "中华人民共和国"),
    // 整句（检验长拼写切分与语言模型）
    ("woaini", "我爱你"),
    ("nizaiganshenme", "你在干什么"),
    ("wobuzhidao", "我不知道"),
    ("tashiwodepengyou", "他是我的朋友"),
    ("womenmingtianjian", "我们明天见"),
    ("xiexieni", "谢谢你"),
    ("duibuqi", "对不起"),
    ("meiguanxi", "没关系"),
    ("jintiantianqihenhao", "今天天气很好"),
    ("womenyiqiqugongyuanwan", "我们一起去公园玩"),
    ("woxiangheniyiqichifan", "我想和你一起吃饭"),
    ("jintianshiwodeshengri", "今天是我的生日"),
];

// ---------------------------------------------------------------------------
// 双拼编码（按 rime 方案文件里的 speller/algebra 规则整理）
// ---------------------------------------------------------------------------

fn is_syllable(s: &str) -> bool {
    const SY: &str = " a ai an ang ao ba bai ban bang bao bei ben beng bi bian biao bie bin bing bo bu \
ca cai can cang cao ce cen ceng cha chai chan chang chao che chen cheng chi chong chou chu chua chuai chuan chuang chui chun chuo ci cong cou cu cuan cui cun cuo \
da dai dan dang dao de dei den deng di dia dian diao die ding diu dong dou du duan dui dun duo \
e ei en eng er fa fan fang fei fen feng fo fou fu \
ga gai gan gang gao ge gei gen geng gong gou gu gua guai guan guang gui gun guo \
ha hai han hang hao he hei hen heng hong hou hu hua huai huan huang hui hun huo \
ji jia jian jiang jiao jie jin jing jiong jiu ju juan jue jun \
ka kai kan kang kao ke ken keng kong kou ku kua kuai kuan kuang kui kun kuo \
la lai lan lang lao le lei leng li lia lian liang liao lie lin ling liu lo long lou lu luan lue lun luo lv \
ma mai man mang mao me mei men meng mi mian miao mie min ming miu mo mou mu \
na nai nan nang nao ne nei nen neng ni nian niang niao nie nin ning niu nong nou nu nuan nue nun nuo nv \
o ou pa pai pan pang pao pei pen peng pi pian piao pie pin ping po pou pu \
qi qia qian qiang qiao qie qin qing qiong qiu qu quan que qun \
ran rang rao re ren reng ri rong rou ru rua ruan rui run ruo \
sa sai san sang sao se sen seng sha shai shan shang shao she shei shen sheng shi shou shu shua shuai shuan shuang shui shun shuo si song sou su suan sui sun suo \
ta tai tan tang tao te teng ti tian tiao tie ting tong tou tu tuan tui tun tuo \
wa wai wan wang wei wen weng wo wu \
xi xia xian xiang xiao xie xin xing xiong xiu xu xuan xue xun \
ya yan yang yao ye yi yin ying yo yong you yu yuan yue yun \
za zai zan zang zao ze zei zen zeng zha zhai zhan zhang zhao zhe zhen zheng zhi zhong zhou zhu zhua zhuai zhuan zhuang zhui zhun zhuo zi zong zou zu zuan zui zun zuo ";
    SY.split_whitespace().any(|x| x == s)
}

/// 贪心最长匹配切分拼音串（库内词均为标准拼写，最长匹配足够）。
fn split_syllables(py: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < py.len() {
        let mut matched = None;
        for len in (1..=6).rev() {
            if i + len <= py.len() && py.is_char_boundary(i + len) {
                let cand = &py[i..i + len];
                if is_syllable(cand) {
                    matched = Some(cand);
                    break;
                }
            }
        }
        match matched {
            Some(s) => {
                out.push(s);
                i += s.len();
            }
            None => break,
        }
    }
    out
}

fn split_initial(syl: &str) -> (&str, &str) {
    for ini in ["zh", "ch", "sh"] {
        if syl.starts_with(ini) {
            return (&syl[..2], &syl[2..]);
        }
    }
    let first = &syl[..1];
    if !"aoe".contains(first) && syl.len() > 1 {
        (first, &syl[1..])
    } else {
        ("", syl)
    }
}

fn final_key(schema: &str, fin: &str) -> Option<&'static str> {
    let table: &[(&str, &str)] = match schema {
        "double_pinyin" => &[
            ("iu", "q"),
            ("ia", "w"),
            ("ua", "w"),
            ("uan", "r"),
            ("van", "r"),
            ("ue", "t"),
            ("ve", "t"),
            ("ing", "y"),
            ("uai", "y"),
            ("uo", "o"),
            ("un", "p"),
            ("vn", "p"),
            ("ong", "s"),
            ("iong", "s"),
            ("iang", "d"),
            ("uang", "d"),
            ("en", "f"),
            ("eng", "g"),
            ("ang", "h"),
            ("ian", "m"),
            ("an", "j"),
            ("iao", "c"),
            ("ao", "k"),
            ("ai", "l"),
            ("ei", "z"),
            ("ie", "x"),
            ("ui", "v"),
            ("ou", "b"),
            ("in", "n"),
        ],
        "double_pinyin_mspy" => &[
            ("iu", "q"),
            ("ia", "w"),
            ("ua", "w"),
            ("er", "r"),
            ("uan", "r"),
            ("ue", "t"),
            ("ve", "t"),
            ("v", "y"),
            ("uai", "y"),
            ("uo", "o"),
            ("un", "p"),
            ("vn", "p"),
            ("ong", "s"),
            ("iong", "s"),
            ("iang", "d"),
            ("uang", "d"),
            ("en", "f"),
            ("eng", "g"),
            ("ang", "h"),
            ("ian", "m"),
            ("an", "j"),
            ("iao", "c"),
            ("ao", "k"),
            ("ai", "l"),
            ("ei", "z"),
            ("ie", "x"),
            ("ui", "v"),
            ("ou", "b"),
            ("in", "n"),
            ("ing", ";"),
        ],
        "double_pinyin_flypy" => &[
            ("iu", "q"),
            ("ei", "w"),
            ("uan", "r"),
            ("ue", "t"),
            ("ve", "t"),
            ("un", "y"),
            ("uo", "o"),
            ("ie", "p"),
            ("ong", "s"),
            ("iong", "s"),
            ("ing", "k"),
            ("uai", "k"),
            ("ai", "d"),
            ("en", "f"),
            ("eng", "g"),
            ("iang", "l"),
            ("uang", "l"),
            ("ang", "h"),
            ("ian", "m"),
            ("an", "j"),
            ("ou", "z"),
            ("ia", "x"),
            ("ua", "x"),
            ("iao", "n"),
            ("ao", "c"),
            ("ui", "v"),
            ("in", "b"),
        ],
        _ => &[],
    };
    table.iter().find(|(k, _)| *k == fin).map(|(_, v)| *v)
}

fn map_initial(schema: &str, ini: &str) -> String {
    match (schema, ini) {
        (_, "zh") => "v".to_string(),
        (_, "ch") => "i".to_string(),
        (_, "sh") => "u".to_string(),
        _ => ini.to_string(),
    }
}

fn encode_syllable(schema: &str, syl: &str) -> Option<String> {
    if syl == "er" {
        return Some("er".to_string());
    }
    let (ini, fin) = split_initial(syl);
    if ini.is_empty() {
        // 零声母：a/o/e 双写；其余取「首字母 + 韵母键」（微软双拼前加 o）
        if fin.len() == 1 {
            return Some(match schema {
                "double_pinyin_mspy" => format!("o{}", fin),
                _ => format!("{}{}", fin, fin),
            });
        }
        let first = &fin[..1];
        let key = final_key(schema, fin).unwrap_or(&fin[1..]);
        return Some(match schema {
            "double_pinyin_mspy" => format!("o{}", key),
            _ => format!("{}{}", first, key),
        });
    }
    let fk = final_key(schema, fin).unwrap_or(fin);
    Some(format!("{}{}", map_initial(schema, ini), fk))
}

fn dp_encode(schema: &str, pinyin: &str) -> Option<String> {
    let syls = split_syllables(pinyin);
    if syls.is_empty() || syls.concat() != pinyin {
        return None;
    }
    let mut out = String::new();
    for s in syls {
        out.push_str(&encode_syllable(schema, s)?);
    }
    Some(out)
}

/// 三套双拼的逐词用例（只选各音节都带声母的词，避免零声母键位歧义）。
const DP_WORDS: &[(&str, &str)] = &[
    ("nihao", "你好"),
    ("shijie", "世界"),
    ("zhongguo", "中国"),
    ("ceshi", "测试"),
    ("shurufa", "输入法"),
    ("jintian", "今天"),
    ("mingtian", "明天"),
    ("shijian", "时间"),
    ("gongzuo", "工作"),
    ("pengyou", "朋友"),
    ("laoshi", "老师"),
    ("xuesheng", "学生"),
    ("xuexiao", "学校"),
    ("diannao", "电脑"),
    ("shouji", "手机"),
    ("wangluo", "网络"),
    ("ruanjian", "软件"),
    ("chengxu", "程序"),
    ("sudu", "速度"),
    ("shuru", "输入"),
    ("pinyin", "拼音"),
    ("mingxing", "明星"),
    ("beijing", "北京"),
    ("shanghai", "上海"),
    ("guangzhou", "广州"),
    ("shenzhen", "深圳"),
    ("chenggong", "成功"),
    ("jiankang", "健康"),
    ("xingfu", "幸福"),
];

// ---------------------------------------------------------------------------
// 进程资源（Toolhelp 找 pid + psapi 内存 + 句柄/GDI）
// ---------------------------------------------------------------------------

fn find_pids(exe_name: &str) -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut pe).is_ok();
        while ok {
            let n = pe
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(pe.szExeFile.len());
            let name = String::from_utf16_lossy(&pe.szExeFile[..n]);
            if name.eq_ignore_ascii_case(exe_name) {
                out.push(pe.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut pe).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

#[derive(Clone, Copy, Default)]
struct ProcStat {
    pid: u32,
    ws_mb: f64,
    private_mb: f64,
    handles: u32,
    gdi: u32,
    user_ms: f64,
    kernel_ms: f64,
}

fn proc_stat(pid: u32) -> ProcStat {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{
        GetGuiResources, GetProcessHandleCount, GetProcessTimes, OpenProcess, GR_GDIOBJECTS,
        PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
    };
    let mut st = ProcStat {
        pid,
        ..Default::default()
    };
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else {
            return st;
        };
        let mut pmc = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        if GetProcessMemoryInfo(h, &mut pmc, pmc.cb).is_ok() {
            st.ws_mb = pmc.WorkingSetSize as f64 / 1048576.0;
            st.private_mb = pmc.PagefileUsage as f64 / 1048576.0;
        }
        let mut hc = 0u32;
        if GetProcessHandleCount(h, &mut hc).is_ok() {
            st.handles = hc;
        }
        st.gdi = GetGuiResources(h, GR_GDIOBJECTS);
        let mut c = windows::Win32::Foundation::FILETIME::default();
        let mut e = windows::Win32::Foundation::FILETIME::default();
        let mut k = windows::Win32::Foundation::FILETIME::default();
        let mut u = windows::Win32::Foundation::FILETIME::default();
        if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok() {
            let ft = |f: windows::Win32::Foundation::FILETIME| -> f64 {
                ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10000.0
            };
            st.kernel_ms = ft(k);
            st.user_ms = ft(u);
        }
        let _ = CloseHandle(h);
    }
    st
}

fn server_stats_text() -> String {
    let pids = find_pids("zime-server.exe");
    if pids.is_empty() {
        return "未找到 zime-server.exe 进程".to_string();
    }
    pids.iter()
        .map(|&pid| {
            let s = proc_stat(pid);
            format!(
                "pid={} 工作集 {:.1} MB / 私有 {:.1} MB / 句柄 {} / GDI {}",
                s.pid, s.ws_mb, s.private_mb, s.handles, s.gdi
            )
        })
        .collect::<Vec<_>>()
        .join("；")
}

// ---------------------------------------------------------------------------
// 冷启动 / 停止服务
// ---------------------------------------------------------------------------

fn stop_existing_server() -> bool {
    let Some(mut p) = Pipe::connect() else {
        return false;
    };
    let _ = p.shutdown();
    drop(p);
    for _ in 0..400 {
        if Pipe::connect().is_none() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

fn spawn_server_and_wait(exe: &Path) -> Option<(f64, Pipe)> {
    let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let t0 = Instant::now();
    let mut cmd = Command::new(exe);
    cmd.current_dir(&dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let _child = cmd.spawn().ok()?;
    loop {
        if let Some(p) = Pipe::connect() {
            return Some((t0.elapsed().as_secs_f64() * 1000.0, p));
        }
        if t0.elapsed() > Duration::from_secs(20) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

// ---------------------------------------------------------------------------
// 报告
// ---------------------------------------------------------------------------

struct Rep {
    md: String,
}

impl Rep {
    fn new() -> Rep {
        Rep { md: String::new() }
    }
    fn add(&mut self, s: &str) {
        println!("{}", s);
        self.md.push_str(s);
        self.md.push('\n');
    }
}

// ---------------------------------------------------------------------------
// 各测试段
// ---------------------------------------------------------------------------

fn sec_latency(rep: &mut Rep, p: &mut Pipe, trials: usize) {
    rep.add("## 2. 管道与引擎延迟（协议级，单位 ms）\n");
    rep.add("所有延迟均为「发出请求 → 读到完整响应行」的墙钟时间；先热身 10 次再采样。\n");

    // 2.1 PING（持久连接，纯 IPC 基线）
    for _ in 0..10 {
        let _ = p.ping();
    }
    let mut v = Vec::with_capacity(trials * 5);
    for _ in 0..trials * 5 {
        let (_, us) = time_us(|| p.ping());
        v.push(us);
    }
    rep.add(STATS_HEADER);
    rep.add(&stats_line("PING（持久连接）", &Stats::of(v)));

    // 2.2 每次新建连接（旧探针行为：开管道 + HELLO + PING + 关闭）
    let mut v = Vec::with_capacity(trials * 2);
    for _ in 0..trials * 2 {
        let (_, us) = time_us(|| {
            if let Some(mut q) = Pipe::connect() {
                let _ = q.ping();
            }
        });
        v.push(us);
    }
    rep.add(&stats_line("新建连接+HELLO+PING+关闭", &Stats::of(v)));

    // 2.3 CAND 各拼写长度（持久连接）
    let spellings: &[(&str, &str)] = &[
        ("a", "a"),
        ("ni", "ni"),
        ("nih", "nih"),
        ("nihao", "nihao"),
        ("shijie", "shijie"),
        ("zhongguo", "zhongguo"),
        ("jintiantianqihenhao", "jintiantianqihenhao"),
    ];
    let mut cand_stats: Vec<(&str, Stats)> = Vec::new();
    for (label, sp) in spellings {
        for _ in 0..5 {
            let _ = p.cand(sp);
        }
        let mut v = Vec::with_capacity(trials);
        for _ in 0..trials {
            let (r, us) = time_us(|| p.cand(sp));
            if r.is_some() {
                v.push(us);
            }
        }
        let s = Stats::of(v);
        rep.add(&stats_line(&format!("CAND \"{}\"（持久连接）", label), &s));
        cand_stats.push((label, s));
    }
    let _ = cand_stats;

    // 2.4 CAND 每次新建连接（旧探针行为）
    for _ in 0..3 {
        let _ = p.hide();
    }
    let mut v = Vec::with_capacity(trials);
    for _ in 0..trials {
        let (_, us) = time_us(|| {
            if let Some(mut q) = Pipe::connect() {
                let _ = q.cand("nihao");
            }
        });
        v.push(us);
    }
    rep.add(&stats_line(
        "CAND \"nihao\"（每次新建连接，旧探针行为）",
        &Stats::of(v),
    ));

    // 2.5 FLIP（先 CAND "shi" 再翻页）
    let _ = p.cand("shi");
    let mut v = Vec::with_capacity(trials);
    for i in 0..trials {
        let (r, us) = time_us(|| p.flip(i % 2 == 0));
        if r.is_some() {
            v.push(us);
        }
    }
    rep.add(&stats_line("FLIP 翻页（持久连接）", &Stats::of(v)));

    // 2.6 COMMIT（先 CAND 再上屏；持久连接）
    let mut v = Vec::with_capacity(trials);
    let mut v_pair = Vec::with_capacity(trials);
    for _ in 0..trials {
        // 单测 COMMIT：先单独 CAND（不计时），再测 COMMIT
        let _ = p.cand("nihao");
        let (r, us4) = time_us(|| p.commit("nihao", 0));
        if r.is_some() {
            v.push(us4);
        }
        let _ = p.hide();
        // 模拟一次完整上屏：CAND + COMMIT 同连接（两次往返）
        let (_, us2) = time_us(|| {
            let _ = p.cand("nihao");
            let _ = p.commit("nihao", 0);
        });
        v_pair.push(us2);
    }
    rep.add(&stats_line("COMMIT \"nihao\" #0（CAND 之后，持久连接）", &Stats::of(v)));
    rep.add(&stats_line("CAND+COMMIT 两次往返（新探针，持久连接）", &Stats::of(v_pair)));

    // 2.7 旧探针等效：CAND 新连接 + COMMIT 新连接
    let mut v = Vec::with_capacity(trials);
    for _ in 0..trials {
        let (_, us) = time_us(|| {
            if let Some(mut q) = Pipe::connect() {
                let _ = q.cand("nihao");
            }
            if let Some(mut q) = Pipe::connect() {
                let _ = q.commit("nihao", 0);
            }
        });
        v.push(us);
    }
    rep.add(&stats_line(
        "CAND+COMMIT 两次往返（旧探针：每次新建连接）",
        &Stats::of(v),
    ));
    rep.add("");
}

fn sec_completeness(rep: &mut Rep, p: &mut Pipe) {
    rep.add("## 3. 候选完整性（协议级）\n");
    let spellings: &[&str] = &[
        "a", "ni", "hao", "shi", "yi", "de", "wo", "nihao", "shijie", "zhongguo", "jintian",
        "tianqi", "xuexiao", "jisuanji", "shurufa",
    ];
    rep.add("| 拼写 | 第1页候选数 | 总页数 | 各页候选数 | 跨页去重后候选总数 | 首页候选（前 5） |");
    rep.add("|---|---:|---:|---|---:|---|");
    let mut issues: Vec<String> = Vec::new();
    for sp in spellings {
        let Some(first) = p.cand(sp) else {
            issues.push(format!("{}: CAND 失败", sp));
            continue;
        };
        if first.is_empty() {
            issues.push(format!("{}: 首页为空", sp));
            continue;
        }
        let mut page_sizes = vec![first.len()];
        let mut seen: HashSet<String> = first.iter().cloned().collect();
        let mut dup_in_page = first.len() != seen.len();
        let mut cur = first.clone();
        let mut pages = 1usize;
        for _ in 0..30 {
            let Some(next) = p.flip(true) else {
                issues.push(format!("{}: FLIP 返回异常", sp));
                break;
            };
            if next.is_empty() || next == cur {
                break; // 到末页（继续往后翻保持同一页）
            }
            let set: HashSet<String> = next.iter().cloned().collect();
            if set.len() != next.len() {
                dup_in_page = true;
            }
            for x in &next {
                seen.insert(x.clone());
            }
            page_sizes.push(next.len());
            cur = next;
            pages += 1;
        }
        if pages == 1 {
            // 末页标记没有直接回传，若第一次 FLIP 就返回相同内容说明只有一页
        }
        // 回到第 1 页（再往前翻到边界），供下一项用
        for _ in 0..pages {
            let _ = p.flip(false);
        }
        if dup_in_page {
            issues.push(format!("{}: 同页内存在重复候选", sp));
        }
        if page_sizes.iter().any(|&n| n == 0 || n > 9) {
            issues.push(format!("{}: 存在空页或单页超过 9 项 {:?}", sp, page_sizes));
        }
        let head: Vec<String> = first.iter().take(5).cloned().collect();
        rep.add(&format!(
            "| {} | {} | {} | {:?} | {} | {} |",
            sp,
            first.len(),
            pages,
            page_sizes,
            seen.len(),
            head.join(" / ")
        ));
    }
    let _ = p.hide();

    // 边界行为
    rep.add("\n**边界与健壮性**\n");
    let mut checks: Vec<(&str, bool, String)> = Vec::new();
    // 首页往前翻不越界
    let base = p.cand("shi").unwrap_or_default();
    let back = p.flip(false).unwrap_or_default();
    let back_ok = !back.is_empty() && back == base;
    checks.push(("首页按上一页 → 仍停在首页（不越界、不空）", back_ok, format!("{:?}", back.iter().take(3).collect::<Vec<_>>())));
    let _ = p.hide();

    // 大写 / 混写
    let up = p.cand("NIHAO").unwrap_or_default();
    let mixed = p.cand("NihAo").unwrap_or_default();
    checks.push((
        "大写拼写 NIHAO → 正常出候选（对大小写健壮）",
        up.first().map(|s| s.as_str()) == Some("你好"),
        format!("{:?}", up.iter().take(3).collect::<Vec<_>>()),
    ));
    checks.push((
        "混写 NihAo → 正常出候选",
        mixed.first().map(|s| s.as_str()) == Some("你好"),
        format!("{:?}", mixed.iter().take(3).collect::<Vec<_>>()),
    ));
    let _ = p.hide();

    // 未知拼写 / 超长拼写 / 空拼写
    let unk = p.cand("zzzzzz").unwrap_or_default();
    checks.push((
        "未知拼写 zzzzzz → 有返回且不为空（原样上屏兜底）",
        !unk.is_empty(),
        format!("{:?}", unk.iter().take(3).collect::<Vec<_>>()),
    ));
    let _ = p.hide();
    let long: String = std::iter::repeat('a').take(64).collect();
    let long_r = p.cand(&long);
    checks.push((
        "64 个字母超长拼写 → 有响应不乱码",
        long_r.as_ref().map(|v| v.len() <= 9).unwrap_or(false),
        format!("候选数 {:?}", long_r.map(|v| v.len())),
    ));
    let _ = p.hide();
    let empty = p.request("CAND  0 0 0\n");
    checks.push((
        "空拼写 CAND → 格式合法（LIST 0 或 ERR）",
        empty
            .as_deref()
            .map(|s| s.starts_with("LIST ") || s.starts_with("ERR"))
            .unwrap_or(false),
        format!("{:?}", empty.as_deref().map(|s| s.trim())),
    ));
    let _ = p.hide();

    // 翻到最后停住不越界
    let _ = p.cand("shi");
    let mut prev = Vec::new();
    let mut last_stable = false;
    for _ in 0..40 {
        let cur = p.flip(true).unwrap_or_default();
        if !prev.is_empty() && cur == prev && !cur.is_empty() {
            last_stable = true;
            break;
        }
        prev = cur;
    }
    checks.push((
        "连续翻页 40 次内停在末页（末页非空、不循环回首页）",
        last_stable,
        format!("末页候选 {:?}", prev.iter().take(3).collect::<Vec<_>>()),
    ));
    let _ = p.hide();

    for (name, ok, detail) in &checks {
        rep.add(&format!(
            "- [{}] {}（{}）",
            if *ok { "PASS" } else { "FAIL" },
            name,
            detail
        ));
    }
    if issues.is_empty() {
        rep.add("- [PASS] 分页扫描：无重复、无空页、单页不超过 9 项");
    } else {
        for i in &issues {
            rep.add(&format!("- [FAIL] {}", i));
        }
    }
    rep.add("");
}

fn sec_emoji(rep: &mut Rep, p: &mut Pipe) {
    rep.add("## 4. Emoji 开关与配置往返\n");
    let Some((schema0, emoji0)) = p.conf() else {
        rep.add("- [FAIL] CONF 读取失败\n");
        return;
    };
    let mut lines: Vec<String> = Vec::new();
    // 关 → 开 → 关
    let sample_on = |p: &mut Pipe, on: bool| -> (usize, Vec<String>, Vec<String>) {
        let _ = p.set("emoji", if on { "1" } else { "0" });
        let mut total_emoji = 0usize;
        let mut first_list = Vec::new();
        let mut last_list = Vec::new();
        for (i, sp) in ["weixiao", "haha", "nihao"].iter().enumerate() {
            let _ = p.hide();
            let list = p.cand(sp).unwrap_or_default();
            let cnt = list
                .iter()
                .map(|s| {
                    s.chars()
                        .filter(|c| (*c as u32) > 0x2000 && !('\u{4e00}'..='\u{9fff}').contains(c))
                        .count()
                })
                .sum::<usize>();
            total_emoji += cnt;
            if i == 0 {
                first_list = list.clone();
            }
            if i == 2 {
                last_list = list.clone();
            }
        }
        let _ = p.hide();
        (total_emoji, first_list, last_list)
    };
    let (e_on, w_on, _) = sample_on(p, true);
    let conf_on = p.conf();
    let (e_off, w_off, _) = sample_on(p, false);
    let conf_off = p.conf();
    lines.push(format!(
        "emoji=1 时三个样例候选中 emoji 字符数：{}；weixiao 前 5 候选 {:?}",
        e_on,
        w_on.iter().take(5).collect::<Vec<_>>()
    ));
    lines.push(format!(
        "emoji=0 时同样样例：{}；weixiao 前 5 候选 {:?}",
        e_off,
        w_off.iter().take(5).collect::<Vec<_>>()
    ));
    let ok = conf_on.map(|c| c.1) == Some(true) && conf_off.map(|c| c.1) == Some(false);
    for l in &lines {
        rep.add(&format!("- {}", l));
    }
    rep.add(&format!(
        "- [{}] SET emoji 1/0 生效且 CONF 反映一致",
        if ok { "PASS" } else { "FAIL" }
    ));
    // 恢复原值
    let _ = p.set("emoji", if emoji0 { "1" } else { "0" });
    let _ = p.set("schema", &schema0);
    rep.add("");
}

fn sec_schemas(rep: &mut Rep, p: &mut Pipe) {
    rep.add("## 5. 四套输入方案（切换 → 首候选/前 9 命中 → 延迟）\n");
    let Some((schema0, _emoji0)) = p.conf() else {
        rep.add("- [FAIL] CONF 读取失败\n");
        return;
    };
    let schemas: &[(&str, &str)] = &[
        ("rime_ice", "全拼"),
        ("double_pinyin", "双拼·自然码"),
        ("double_pinyin_mspy", "双拼·微软"),
        ("double_pinyin_flypy", "双拼·小鹤"),
    ];
    rep.add("| 方案 | 切换后首次 CAND(ms) | 用例数 | 首候选命中 | 前9命中 | 说明 |");
    rep.add("|---|---:|---:|---:|---:|---|");
    for (id, label) in schemas {
        let t0 = Instant::now();
        let set_ok = p.set("schema", id).map(|r| r.starts_with("OK")).unwrap_or(false);
        let _ = p.hide();
        // 切方案后的第一发 CAND（计延迟）
        let _ = p.cand("nihao");
        let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let conf_ok = p.conf().map(|c| c.0 == *id).unwrap_or(false);
        let mut total = 0usize;
        let mut top1 = 0usize;
        let mut top9 = 0usize;
        let mut misses: Vec<String> = Vec::new();
        for (py, want) in DP_WORDS {
            let code = if *id == "rime_ice" {
                py.to_string()
            } else {
                match dp_encode(id, py) {
                    Some(c) => c,
                    None => {
                        misses.push(format!("{}:编码失败", py));
                        continue;
                    }
                }
            };
            let _ = p.hide();
            let list = p.cand(&code).unwrap_or_default();
            total += 1;
            if list.first().map(|s| s.as_str()) == Some(*want) {
                top1 += 1;
            } else if let Some(pos) = list.iter().position(|s| s == want) {
                let _ = pos;
            }
            if list.iter().any(|s| s == want) {
                top9 += 1;
            } else {
                misses.push(format!("{}→{} 得 {:?}", code, want, list.iter().take(3).collect::<Vec<_>>()));
            }
        }
        let _ = p.hide();
        let detail = if !set_ok || !conf_ok {
            format!("SET/CONF 不一致（set={} conf={}）", set_ok, conf_ok)
        } else if misses.is_empty() {
            "全部命中".to_string()
        } else {
            format!("未命中 {} 项：{}", misses.len(), misses.iter().take(3).cloned().collect::<Vec<_>>().join("；"))
        };
        rep.add(&format!(
            "| {}（{}） | {:.1} | {} | {} | {} | {} |",
            label, id, first_ms, total, top1, top9, detail
        ));
    }
    // 恢复原方案
    let _ = p.set("schema", &schema0);
    let restored = p.conf().map(|c| c.0 == schema0).unwrap_or(false);
    rep.add(&format!(
        "\n- [{}] 测完恢复原方案 {}（CONF 校验 {}）\n",
        if restored { "PASS" } else { "FAIL" },
        schema0,
        restored
    ));
}

fn sec_dict(rep: &mut Rep, p: &mut Pipe) {
    rep.add("## 6. 词库强度（全拼 rime-ice，内置常用词/成语/整句语料）\n");
    // 确保是全拼
    let _ = p.set("schema", "rime_ice");
    let total = DICT_CASES.len();
    let mut top1 = 0usize;
    let mut top9 = 0usize;
    let mut avg_cand = 0usize;
    let mut misses: Vec<String> = Vec::new();
    let mut non_top1: Vec<String> = Vec::new();
    for (py, want) in DICT_CASES {
        let _ = p.hide();
        let list = p.cand(py).unwrap_or_default();
        avg_cand += list.len();
        if list.first().map(|s| s.as_str()) == Some(*want) {
            top1 += 1;
        } else if let Some(pos) = list.iter().position(|s| s == want) {
            non_top1.push(format!("{}（排第 {}）", want, pos + 1));
        }
        if list.iter().any(|s| s == want) {
            top9 += 1;
        } else {
            misses.push(format!(
                "{}: 期望「{}」，首候选 {:?}",
                py,
                want,
                list.iter().take(4).collect::<Vec<_>>()
            ));
        }
    }
    let _ = p.hide();
    let pct = |a: usize, b: usize| if b == 0 { 0.0 } else { a as f64 * 100.0 / b as f64 };
    rep.add(&format!("- 用例总数：{}", total));
    rep.add(&format!(
        "- 首候选命中：{} / {}（{:.1}%）",
        top1, total, pct(top1, total)
    ));
    rep.add(&format!(
        "- 前 9 候选命中：{} / {}（{:.1}%）",
        top9, total, pct(top9, total)
    ));
    rep.add(&format!("- 平均每页候选数：{:.1}", avg_cand as f64 / total as f64));
    if !non_top1.is_empty() {
        rep.add(&format!(
            "- 在前 9 但非首候选（{} 项）：{}",
            non_top1.len(),
            non_top1.join("、")
        ));
    }
    if !misses.is_empty() {
        rep.add(&format!("- 前 9 未命中（{} 项）：", misses.len()));
        for m in misses.iter().take(15) {
            rep.add(&format!("  - {}", m));
        }
    } else {
        rep.add("- 前 9 未命中：0 项");
    }
    rep.add("");
}

fn sec_stress_resources(rep: &mut Rep, p: &mut Pipe) {
    rep.add("## 7. 压力循环与资源泄漏检查\n");
    let before = server_stats_text();
    let pids = find_pids("zime-server.exe");
    let st0 = pids.first().map(|&pid| proc_stat(pid)).unwrap_or_default();
    let t0 = Instant::now();
    let rounds = 1500usize;
    let mut errors = 0usize;
    for i in 0..rounds {
        let _ = p.hide();
        let r1 = p.cand("nihao").is_some();
        let r2 = p.flip(i % 2 == 0).is_some();
        let r3 = p.commit("nihao", 0).is_some();
        if !(r1 && r2 && r3) {
            errors += 1;
        }
    }
    let _ = p.hide();
    let dt = t0.elapsed().as_secs_f64();
    let after = server_stats_text();
    let st1 = pids.first().map(|&pid| proc_stat(pid)).unwrap_or_default();
    rep.add(&format!(
        "- 连续 {} 轮（每轮 HIDE+CAND+FLIP+COMMIT）：{:.2} s，请求数 {}，失败 {}",
        rounds,
        dt,
        rounds * 4,
        errors
    ));
    rep.add(&format!("- 压力前：{}", before));
    rep.add(&format!("- 压力后：{}", after));
    rep.add(&format!(
        "- 增量：工作集 {:+.1} MB，私有内存 {:+.1} MB，句柄 {:+.0}，GDI {:+.0}，服务 CPU 用户态 {:+.0} ms / 内核态 {:+.0} ms",
        st1.ws_mb - st0.ws_mb,
        st1.private_mb - st0.private_mb,
        st1.handles as f64 - st0.handles as f64,
        st1.gdi as f64 - st0.gdi as f64,
        st1.user_ms - st0.user_ms,
        st1.kernel_ms - st0.kernel_ms
    ));
    let leak_ok = (st1.handles as i64 - st0.handles as i64) <= 5
        && (st1.gdi as i64 - st0.gdi as i64) <= 2
        && errors == 0;
    rep.add(&format!(
        "- [{}] 无请求失败，句柄/GDI 无泄漏",
        if leak_ok { "PASS" } else { "FAIL" }
    ));
    rep.add("");
}

fn sec_concurrency(rep: &mut Rep, p: &mut Pipe) {
    rep.add("## 8. 多客户端并发（模拟多个宿主进程各持一条长连接）\n");
    // 主连接先确认可用
    let ok_a = p.ping().is_some();
    let mut b = Pipe::connect();
    let mut lines = Vec::new();
    let mut pass = false;
    if let Some(ref mut b) = b {
        let pb = b.ping();
        let cb = b.cand("shijie");
        let pa = p.ping();
        let ca = p.cand("shijie");
        pass = pb.is_some() && pa.is_some() && cb.is_some() && ca.is_some();
        lines.push(format!(
            "连接 A 保持打开时，连接 B 连接成功：B PING={} CAND={:?}；A 随后 PING={} CAND={:?}",
            pb.is_some(),
            cb.as_ref().map(|v| v.iter().take(2).collect::<Vec<_>>()),
            pa.is_some(),
            ca.as_ref().map(|v| v.iter().take(2).collect::<Vec<_>>()),
        ));
    } else {
        lines.push("连接 A 保持打开时，第二条连接无法建立（旧版单连接服务的行为）".to_string());
    }
    for l in &lines {
        rep.add(&format!("- {}", l));
    }
    rep.add(&format!(
        "- [{}] 多客户端同时保持长连接互不阻塞",
        if pass { "PASS" } else { "FAIL（旧服务单连接，优化后应 PASS）" }
    ));
    let _ = ok_a;
    drop(b);
    let _ = p.hide();
    rep.add("");
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut md_path: Option<PathBuf> = None;
    let mut trials: usize = 100;
    let mut restart: Option<PathBuf> = None;
    let mut spawn: Option<PathBuf> = None;
    let mut shutdown_after = false;
    let mut tag = String::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--md" => {
                md_path = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--trials" => {
                trials = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(100);
                i += 1;
            }
            "--restart" => {
                restart = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--spawn" => {
                spawn = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--shutdown-after" => shutdown_after = true,
            "--tag" => {
                tag = args.get(i + 1).cloned().unwrap_or_default();
                i += 1;
            }
            other => {
                eprintln!("未知参数：{}", other);
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let mut rep = Rep::new();
    let stamp = {
        // 仅用于报告头，不引入时间库：用本地日期时间由外部传入或留空
        std::env::var("ZIME_BENCH_STAMP").unwrap_or_default()
    };
    rep.add("# Zime 协议级基准与引擎体检报告\n");
    if !tag.is_empty() {
        rep.add(&format!("- 标记：{}", tag));
    }
    if !stamp.is_empty() {
        rep.add(&format!("- 时间：{}", stamp));
    }
    let cpu = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default();
    let cores = std::env::var("NUMBER_OF_PROCESSORS").unwrap_or_default();
    rep.add(&format!("- 环境：{}，逻辑核心 {}", cpu, cores));

    let mut cold_ms: Option<f64> = None;
    let mut pipe = if let Some(exe) = &restart {
        if stop_existing_server() {
            rep.add(&format!("- 已停止原有服务，重启目标：{}", exe.display()));
        }
        match spawn_server_and_wait(exe) {
            Some((msv, p)) => {
                cold_ms = Some(msv);
                p
            }
            None => {
                eprintln!("无法启动或连接服务：{}", exe.display());
                std::process::exit(1);
            }
        }
    } else if let Some(exe) = &spawn {
        if let Some(p) = Pipe::connect() {
            p
        } else {
            match spawn_server_and_wait(exe) {
                Some((msv, p)) => {
                    cold_ms = Some(msv);
                    p
                }
                None => {
                    eprintln!("无法启动或连接服务：{}", exe.display());
                    std::process::exit(1);
                }
            }
        }
    } else {
        match Pipe::connect() {
            Some(p) => p,
            None => {
                eprintln!(
                    "连不上 {}：请先让输入法激活一次（或运行 zime-sim --e2e），或用 --spawn/--restart 指定 zime-server.exe",
                    PIPE_NAME
                );
                std::process::exit(1);
            }
        }
    };

    // 握手版本与服务信息
    let hello = pipe.request(&format!("HELLO {}\n", PROTO_VERSION)).unwrap_or_default();
    let pid_list = find_pids("zime-server.exe");
    rep.add(&format!(
        "- 服务：握手 `{}`，进程 pid {:?}，{}",
        hello.trim(),
        pid_list,
        server_stats_text()
    ));
    // 读取原始配置留作恢复兜底
    let conf0 = pipe.conf();

    rep.add("\n## 1. 冷启动（服务进程启动 → 可接受请求）\n");
    match cold_ms {
        Some(v) => rep.add(&format!(
            "- 冷启动到 HELLO 成功：{:.1} ms（含 librime 加载 / 词库就绪）",
            v
        )),
        None => rep.add("- 本次未重启服务（用 --restart <zime-server.exe> 可测冷启动）"),
    }

    sec_latency(&mut rep, &mut pipe, trials);
    sec_completeness(&mut rep, &mut pipe);
    sec_emoji(&mut rep, &mut pipe);
    sec_schemas(&mut rep, &mut pipe);
    sec_dict(&mut rep, &mut pipe);
    sec_stress_resources(&mut rep, &mut pipe);
    sec_concurrency(&mut rep, &mut pipe);

    // 无论如何恢复运行前的配置
    if let Some((schema0, emoji0)) = conf0.clone() {
        let _ = pipe.set("schema", &schema0);
        let _ = pipe.set("emoji", if emoji0 { "1" } else { "0" });
        let _ = pipe.hide();
        let restored = pipe
            .conf()
            .map(|c| c.0 == schema0 && c.1 == emoji0)
            .unwrap_or(false);
        rep.add(&format!(
            "## 9. 收尾\n- [{}] 配置恢复为 schema={} emoji={}（CONF 复核 {}）",
            if restored { "PASS" } else { "FAIL" },
            schema0,
            emoji0 as u8,
            restored
        ));
    }
    if shutdown_after {
        let _ = pipe.shutdown();
        drop(pipe);
        let mut stopped = false;
        for _ in 0..200 {
            if Pipe::connect().is_none() {
                stopped = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        rep.add(&format!(
            "- 已按 --shutdown-after 停止服务：{}",
            if stopped { "是" } else { "否（超时）" }
        ));
    }

    if let Some(path) = md_path {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match std::fs::write(&path, &rep.md) {
            Ok(()) => println!("\n报告已写入：{}", path.display()),
            Err(e) => eprintln!("写入报告失败 {}: {}", path.display(), e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dp_encoder_known_codes() {
        assert_eq!(dp_encode("double_pinyin", "nihao").as_deref(), Some("nihk"));
        assert_eq!(dp_encode("double_pinyin", "shijie").as_deref(), Some("uijx"));
        assert_eq!(dp_encode("double_pinyin", "zhongguo").as_deref(), Some("vsgo"));
        assert_eq!(dp_encode("double_pinyin", "shurufa").as_deref(), Some("uurufa"));
        assert_eq!(dp_encode("double_pinyin", "ceshi").as_deref(), Some("ceui"));
        assert_eq!(dp_encode("double_pinyin", "mingxing").as_deref(), Some("myxy"));
        assert_eq!(dp_encode("double_pinyin", "beijing").as_deref(), Some("bzjy"));
        assert_eq!(dp_encode("double_pinyin", "laoshi").as_deref(), Some("lkui"));
        assert_eq!(dp_encode("double_pinyin", "diannao").as_deref(), Some("dmnk"));
        assert_eq!(dp_encode("double_pinyin_flypy", "nihao").as_deref(), Some("nihc"));
        assert_eq!(dp_encode("double_pinyin_flypy", "shijie").as_deref(), Some("uijp"));
        assert_eq!(dp_encode("double_pinyin_flypy", "mingxing").as_deref(), Some("mkxk"));
        assert_eq!(dp_encode("double_pinyin_flypy", "beijing").as_deref(), Some("bwjk"));
        assert_eq!(dp_encode("double_pinyin_flypy", "laoshi").as_deref(), Some("lcui"));
        assert_eq!(dp_encode("double_pinyin_flypy", "pinyin").as_deref(), Some("pbyb"));
        assert_eq!(dp_encode("double_pinyin_flypy", "xingfu").as_deref(), Some("xkfu"));
        assert_eq!(dp_encode("double_pinyin_flypy", "diannao").as_deref(), Some("dmnc"));
        assert_eq!(dp_encode("double_pinyin_mspy", "mingxing").as_deref(), Some("m;x;"));
        assert_eq!(dp_encode("double_pinyin_mspy", "beijing").as_deref(), Some("bzj;"));
        assert_eq!(dp_encode("double_pinyin_mspy", "nihao").as_deref(), Some("nihk"));
        assert_eq!(dp_encode("double_pinyin_mspy", "xingfu").as_deref(), Some("x;fu"));
    }

    #[test]
    fn dp_corpus_splits() {
        // 双拼逐词用例的拼音必须能被贪心切分且三套方案都能编码出定长码
        for (py, _) in DP_WORDS {
            let s = split_syllables(py);
            assert_eq!(s.concat(), *py, "拼音切分失败: {}", py);
            for schema in ["double_pinyin", "double_pinyin_mspy", "double_pinyin_flypy"] {
                let code = dp_encode(schema, py).unwrap_or_else(|| panic!("{} 编码失败: {}", schema, py));
                assert_eq!(code.len(), s.len() * 2, "{} {} → {}", schema, py, code);
            }
        }
    }
}
