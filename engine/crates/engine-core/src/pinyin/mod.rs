//! 拼音层：规范拼音音节表 + 全拼切分（P1）+ 模糊音节等价类 + 双拼编码层（P2）。
//!
//! 规范拼音层是唯一事实：词典键、模糊、简拼、纠错与排序都在这一层；
//! 双拼是编码层（`codec`：音节级键位表 + 解码），把键串还原为规范音节后进入同一流水线。

pub mod codec;
pub mod dp_tables;
pub mod fuzzy;
pub mod syllables;

use syllables::SYLLABLES;

pub const MAX_SYLLABLE_LEN: usize = 6;

/// 414 个音节按字典序打包成的键表：每字符 5 bit（`a`=1..`z`=26，第 1 个字符占最高位，
/// 最多 6 字符占 30 bit；空位为 0，因此无需长度字段且数值升序与字典序一致）。
/// 与 `SYLLABLES` 一一对应（单元测试校验）。
const SYLLABLE_KEYS: [u32; 414] = [
    33554432, 42991616, 48234496, 48463872, 49283072, 68157440, 68452352, 68616192,
    68623360, 68648960, 72646656, 72810496, 72817664, 76546048, 76593152, 76593376,
    76594176, 76709888, 77004800, 77011968, 82837504, 89128960, 101711872, 102006784,
    102170624, 102177792, 102203392, 105906176, 106201088, 106364928, 106372096, 109084672,
    109093888, 109099008, 109099232, 109100032, 109215744, 109230080, 109230304, 109346816,
    109557984, 109564928, 109740032, 109741056, 109741344, 109741504, 109741511, 109749248,
    109754368, 109755392, 110100480, 116857856, 117080064, 122683392, 122730496, 122978304,
    123142144, 123174912, 135266304, 135561216, 135725056, 135732224, 135757824, 139460608,
    139755520, 139919360, 139926528, 143654912, 143687680, 143702016, 143703040, 143818752,
    144120832, 144343040, 150412288, 150634496, 156237824, 156284928, 156532736, 156696576,
    156729344, 167772160, 177209344, 182452224, 182681600, 186646528, 202375168, 202833920,
    202841088, 206864384, 207028224, 207035392, 210811904, 217055232, 217743360, 223346688,
    235929600, 236224512, 236388352, 236395520, 236421120, 240123904, 240418816, 240582656,
    240589824, 251075584, 251297792, 256901120, 256933888, 256943104, 256948224, 256948448,
    257196032, 257359872, 257392640, 269484032, 269778944, 269942784, 269949952, 269975552,
    273678336, 273973248, 274137088, 274144256, 284630016, 284852224, 290455552, 290488320,
    290497536, 290502656, 290502880, 290750464, 290914304, 290947072, 344981504, 345014272,
    345028608, 345028832, 345029632, 345145344, 345440256, 345447424, 345487584, 345669632,
    357564416, 357611520, 357728256, 358023168, 370147328, 370442240, 370606080, 370613248,
    370638848, 374341632, 374636544, 374800384, 374807552, 385293312, 385515520, 391118848,
    391151616, 391160832, 391165952, 391166176, 391413760, 391577600, 391610368, 403701760,
    403996672, 404160512, 404167680, 404193280, 407896064, 408190976, 408361984, 412090368,
    412123136, 412137472, 412137696, 412138496, 412254208, 412549120, 412556288, 412778496,
    418381824, 418847744, 419069952, 424673280, 424720384, 425132032, 425164800, 425721856,
    425885696, 437256192, 437551104, 437714944, 437722112, 437747712, 441450496, 441745408,
    441909248, 441916416, 445644800, 445691904, 445692928, 445808640, 446103552, 446110720,
    446332928, 451936256, 452624384, 458227712, 470810624, 471105536, 471269376, 471276544,
    471302144, 475004928, 475299840, 475463680, 475470848, 479199232, 479246336, 479246560,
    479247360, 479363072, 479657984, 479665152, 479887360, 485956608, 486178816, 491782144,
    491829248, 492273664, 492830720, 492994560, 503316480, 525336576, 537919488, 538214400,
    538378240, 538385408, 538411008, 542408704, 542572544, 542579712, 546308096, 546355200,
    546356224, 546471936, 546766848, 546774016, 552599552, 553287680, 558891008, 579862528,
    579895296, 579909632, 579909856, 579910656, 580026368, 580321280, 580328448, 580368608,
    580550656, 592445440, 592492544, 592609280, 592904192, 605487104, 605494272, 605519872,
    609222656, 609681408, 609688576, 613416960, 620174336, 620396544, 625999872, 626032640,
    626046976, 626294784, 626458624, 626491392, 638582784, 638877696, 639041536, 639048704,
    639074304, 642777088, 643235840, 643243008, 645955584, 645964800, 645969920, 645970144,
    645970944, 646086656, 646095872, 646100992, 646101216, 646217728, 646435840, 646610944,
    646611968, 646612256, 646612416, 646612423, 646620160, 646625280, 646626304, 646971392,
    653728768, 653950976, 659554304, 659601408, 659849216, 660013056, 660045824, 672137216,
    672432128, 672595968, 672603136, 672628736, 676331520, 676626432, 676797440, 680525824,
    680572928, 680573952, 680689664, 680991744, 687283200, 687505408, 693108736, 693155840,
    693403648, 693567488, 693600256, 772800512, 773095424, 773259264, 773266432, 777289728,
    777453568, 777460736, 787480576, 793772032, 814743552, 814776320, 814790656, 814790880,
    814791680, 814907392, 815202304, 815209472, 815249632, 815431680, 827326464, 827373568,
    827490304, 827785216, 839909376, 840368128, 840375296, 840400896, 844103680, 848297984,
    848756736, 848763904, 854589440, 855055360, 855277568, 860880896, 860928000, 861044736,
    861339648, 873463808, 873758720, 873922560, 873929728, 873955328, 877658112, 877953024,
    878116864, 878124032, 880836608, 880845824, 880850944, 880851168, 880851968, 880967680,
    880976896, 880982016, 880982240, 881098752, 881309920, 881316864, 881491968, 881492992,
    881493280, 881493440, 881493447, 881501184, 881506304, 881507328, 881852416, 888609792,
    888832000, 894435328, 894482432, 894730240, 894894080, 894926848,
];

/// 输入别名（P3 真机修复）：用户把 `lüe`/`nüe` 常拼作 `lue`/`nue`
/// （上游方案亦以等价规则兼容这种写法），统一映射到规范音节
/// `lve`/`nve`。只影响输入侧匹配，规范 id、音节表与词库键保持不变。
#[inline]
pub fn canonical_input(s: &str) -> &str {
    match s {
        "lue" => "lve",
        "nue" => "nve",
        _ => s,
    }
}

/// 字节串（小写 ASCII，长度 1..=MAX_SYLLABLE_LEN）是否为规范拼音音节（含输入别名）。
/// 与 `syllable_id` 等价，但用打包键二分，避免子串 `&str` 构造与字符串比较。
#[inline]
pub(crate) fn is_syllable_bytes(b: &[u8]) -> bool {
    let b: &[u8] = if b == b"lue" {
        b"lve"
    } else if b == b"nue" {
        b"nve"
    } else {
        b
    };
    let len = b.len();
    if len == 0 || len > MAX_SYLLABLE_LEN {
        return false;
    }
    let mut key = 0u32;
    for (i, &c) in b.iter().enumerate() {
        if !c.is_ascii_lowercase() {
            return false;
        }
        key |= ((c - b'a' + 1) as u32) << (25 - 5 * i);
    }
    SYLLABLE_KEYS.binary_search(&key).is_ok()
}

#[inline]
pub fn syllable_id(s: &str) -> Option<u16> {
    SYLLABLES.binary_search(&canonical_input(s)).ok().map(|i| i as u16)
}

#[inline]
pub fn syllable_str(id: u16) -> Option<&'static str> {
    SYLLABLES.get(id as usize).copied()
}

pub fn syllable_count() -> usize {
    SYLLABLES.len()
}

/// 一条合法的音节切分路径。`byte_ends[i]` 是第 i 个音节在原始输入中的结束字节偏移（不含）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyllablePath {
    pub ids: Vec<u16>,
    pub byte_ends: Vec<u32>,
}

impl SyllablePath {
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// 输入是否只含允许的字符：ASCII 字母与音节分隔符 `'`。
pub fn is_valid_input(raw: &str) -> bool {
    raw.bytes()
        .all(|b| b.is_ascii_alphabetic() || b == b'\'')
}

/// 一条切分路径在 DP 中的节点：头节点为最前音节，`parent` 指向后缀路径。
/// 用节点链表代替逐路径 `Vec` 克隆，避免长输入下的分配与组合爆炸。
#[derive(Clone, Copy)]
struct SegNode {
    parent: u32,
    id: u16,
    byte_end: u32,
    len: u16,
}

#[inline]
fn same_path(nodes: &[SegNode], a: u32, b: u32) -> bool {
    if nodes[a as usize].len != nodes[b as usize].len {
        return false;
    }
    let mut x = a;
    let mut y = b;
    while x != 0 && y != 0 {
        if nodes[x as usize].id != nodes[y as usize].id {
            return false;
        }
        x = nodes[x as usize].parent;
        y = nodes[y as usize].parent;
    }
    x == y
}

/// 对全拼原始键串做全部合法音节切分（按音节数、id 序稳定排序，最多返回 `max_paths` 条）。
///
/// - 字母大小写不敏感（按小写音节表匹配）。
/// - `'` 强制分隔音节，不进入音节文本。
/// - 含非字母/非 `'` 字符、或无法完整切分时返回空。
pub fn segment(raw: &str, max_paths: usize) -> Vec<SyllablePath> {
    segment_inner(raw, max_paths, None)
}

/// 全拼切分（启用模糊音）：非规范音节串若能在模糊掩码下映射回规范音节
/// （`zuang`+`zh-z`→`zhuang`、`suang`+`sh-s`→`shuang`），也作为单音节切分候选；
/// 精确规范切分仍优先（同音节数按 id 序稳定排序）。双拼不走本函数。
pub fn segment_fuzzy(
    raw: &str,
    max_paths: usize,
    mask: crate::types::FuzzyMask,
) -> Vec<SyllablePath> {
    if mask.bits() == 0 {
        return segment(raw, max_paths);
    }
    segment_inner(raw, max_paths, Some(mask))
}

fn segment_inner(
    raw: &str,
    max_paths: usize,
    fuzzy: Option<crate::types::FuzzyMask>,
) -> Vec<SyllablePath> {
    if max_paths == 0 || raw.is_empty() || !is_valid_input(raw) {
        return Vec::new();
    }
    let mut letters: Vec<u8> = Vec::with_capacity(raw.len());
    let mut byte_pos: Vec<u32> = Vec::with_capacity(raw.len());
    let mut forced_before: Vec<bool> = Vec::with_capacity(raw.len());
    let mut pending_break = false;
    for (i, b) in raw.bytes().enumerate() {
        if b == b'\'' {
            pending_break = !letters.is_empty();
            continue;
        }
        letters.push(b.to_ascii_lowercase());
        byte_pos.push(i as u32);
        forced_before.push(pending_break);
        pending_break = false;
    }
    let n = letters.len();
    if n == 0 {
        return Vec::new();
    }
    // next_break[i]：i 之后（严格大于 i）最近的强制分隔位置，n 表示没有。
    let mut next_break = vec![n; n];
    let mut nb = n;
    for i in (0..n).rev() {
        next_break[i] = nb;
        if forced_before[i] {
            nb = i;
        }
    }

    // 从左后缀做 k-best DP：top[i] 保存从字母位置 i 起按 (音节数, id 序) 最优的 ≤max_paths 条后缀路径。
    // 复杂度 O(n * MAX_SYLLABLE_LEN * max_paths)，无需前向枚举所有偏路径。
    let mut nodes: Vec<SegNode> = Vec::with_capacity(n * 6 + 1);
    nodes.push(SegNode {
        parent: 0,
        id: 0,
        byte_end: 0,
        len: 0,
    });
    let mut top: Vec<Vec<u32>> = vec![Vec::new(); n + 1];
    top[n].push(0);
    for i in (0..n).rev() {
        let mut cands: Vec<u32> = Vec::new();
        let max_len = MAX_SYLLABLE_LEN.min(n - i);
        let limit_end = next_break[i];
        for l in 1..=max_len {
            let end = i + l;
            if end > limit_end {
                break;
            }
            let Ok(tok) = std::str::from_utf8(&letters[i..end]) else {
                continue;
            };
            let Some(id) = syllable_id(tok)
                .or_else(|| fuzzy.and_then(|m| fuzzy::fuzzy_token_id(tok, m)))
            else {
                continue;
            };
            let be = byte_pos[end - 1] + 1;
            for &suffix in &top[end] {
                let idx = nodes.len() as u32;
                let slen = nodes[suffix as usize].len;
                nodes.push(SegNode {
                    parent: suffix,
                    id,
                    byte_end: be,
                    len: slen + 1,
                });
                cands.push(idx);
            }
        }
        if cands.is_empty() {
            continue;
        }
        cands.sort_by(|&a, &b| {
            let na = nodes[a as usize];
            let nb = nodes[b as usize];
            na.len.cmp(&nb.len).then_with(|| {
                let mut x = a;
                let mut y = b;
                while x != 0 && y != 0 {
                    let c = nodes[x as usize].id.cmp(&nodes[y as usize].id);
                    if c != std::cmp::Ordering::Equal {
                        return c;
                    }
                    x = nodes[x as usize].parent;
                    y = nodes[y as usize].parent;
                }
                std::cmp::Ordering::Equal
            })
        });
        cands.dedup_by(|a, b| same_path(&nodes, *a, *b));
        cands.truncate(max_paths);
        top[i] = cands;
    }
    let mut out: Vec<SyllablePath> = Vec::with_capacity(top[0].len());
    for &idx in &top[0] {
        let mut ids = Vec::new();
        let mut byte_ends = Vec::new();
        let mut cur = idx;
        while cur != 0 {
            let nd = nodes[cur as usize];
            ids.push(nd.id);
            byte_ends.push(nd.byte_end);
            cur = nd.parent;
        }
        out.push(SyllablePath { ids, byte_ends });
    }
    out
}

/// 一条“完整音节序列 + 未完成尾音节前缀”的输入解释（P3 真机修复）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncompleteSplit {
    /// 完整部分的规范音节切分（该边界下的一条合法路径）。
    pub path: SyllablePath,
    /// 末尾未完成字母串可补全成的下一音节 id（按音节表 id 升序，非空）。
    pub next_ids: Vec<u16>,
}

/// 返回所有以 `tail` 为**真前缀**的规范音节 id（按音节表 id 升序）。
/// `tail` 须为非空小写 ASCII 字母；不是任何音节真前缀时返回空。
pub fn syllables_with_prefix(tail: &[u8]) -> Vec<u16> {
    let mut out = Vec::new();
    if tail.is_empty() || tail.len() >= MAX_SYLLABLE_LEN {
        return out;
    }
    if !tail.iter().all(|b| b.is_ascii_lowercase()) {
        return out;
    }
    for (id, s) in SYLLABLES.iter().enumerate() {
        let sb = s.as_bytes();
        if sb.len() > tail.len() && &sb[..tail.len()] == tail {
            out.push(id as u16);
        }
    }
    out
}

/// 枚举把 `raw` 解释为「至少一个完整音节 + 末尾一个未完成音节前缀」的所有切分
/// （如 `buz` → 完整 `bu` + 尾串 `z`；`buzhengch` → `bu+zheng` + `ch`）。
///
/// - 尾串必须是某个规范音节的**真前缀**（完整音节本身不算未完成，完整切分成功时不需要本函数）；
/// - 尾串内部不得跨越 `'` 强制分隔（`bu'zh` 合法，`buz'h` 非法）；
/// - 完整部分按 `segment` 取至多 `max_paths` 条路径（如 `xianz` 同时给出 `xian` 与 `xi+an`）；
/// - 按完整部分字节长度降序返回（完整部分越长越优先），最多 `max_splits` 条。
pub fn incomplete_splits(raw: &str, max_paths: usize, max_splits: usize) -> Vec<IncompleteSplit> {
    let mut out = Vec::new();
    if max_paths == 0 || max_splits == 0 || raw.is_empty() || !is_valid_input(raw) {
        return out;
    }
    let mut letters: Vec<u8> = Vec::with_capacity(raw.len());
    let mut byte_pos: Vec<u32> = Vec::with_capacity(raw.len());
    let mut forced_before: Vec<bool> = Vec::with_capacity(raw.len());
    let mut pending_break = false;
    for (i, b) in raw.bytes().enumerate() {
        if b == b'\'' {
            pending_break = !letters.is_empty();
            continue;
        }
        letters.push(b.to_ascii_lowercase());
        byte_pos.push(i as u32);
        forced_before.push(pending_break);
        pending_break = false;
    }
    let n = letters.len();
    if n < 2 {
        return out;
    }
    for p in (1..n).rev() {
        if forced_before[p + 1..].iter().any(|&x| x) {
            continue;
        }
        let next_ids = syllables_with_prefix(&letters[p..]);
        if next_ids.is_empty() {
            continue;
        }
        let prefix_end = byte_pos[p - 1] + 1;
        let paths = segment(&raw[..prefix_end as usize], max_paths);
        for path in paths {
            if out.len() >= max_splits {
                return out;
            }
            out.push(IncompleteSplit {
                path,
                next_ids: next_ids.clone(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllable_table_sorted() {
        assert!(SYLLABLES.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(syllable_id("nihao"), None);
        assert_eq!(syllable_str(syllable_id("hao").unwrap()), Some("hao"));
    }

    #[test]
    fn syllable_keys_match_table() {
        assert_eq!(SYLLABLE_KEYS.len(), SYLLABLES.len());
        assert!(SYLLABLE_KEYS.windows(2).all(|w| w[0] < w[1]));
        for (i, &s) in SYLLABLES.iter().enumerate() {
            let b = s.as_bytes();
            assert!(b.len() <= MAX_SYLLABLE_LEN);
            let mut key = 0u32;
            for (j, &c) in b.iter().enumerate() {
                key |= ((c - b'a' + 1) as u32) << (25 - 5 * j);
            }
            assert_eq!(SYLLABLE_KEYS[i], key, "音节 {} 键不一致", s);
            assert!(is_syllable_bytes(b), "音节 {} 应命中", s);
            assert_eq!(syllable_id(s), Some(i as u16));
        }
        assert!(!is_syllable_bytes(b""));
        assert!(!is_syllable_bytes(b"zz"));
        assert!(!is_syllable_bytes(b"a1"));
        assert!(!is_syllable_bytes(b"aaaaaaa"));
        assert!(is_syllable_bytes(b"shuang"));
        assert!(!is_syllable_bytes(b"shuangz"));
    }

    #[test]
    fn input_alias_lue_nue() {
        // lue/nue 是 lve/nve 的输入别名：同 id、字节判定为真、切分首条即规范音节
        assert_eq!(syllable_id("lue"), syllable_id("lve"));
        assert_eq!(syllable_id("nue"), syllable_id("nve"));
        assert_eq!(syllable_str(syllable_id("lue").unwrap()), Some("lve"));
        assert_eq!(syllable_str(syllable_id("nue").unwrap()), Some("nve"));
        assert!(is_syllable_bytes(b"lue") && is_syllable_bytes(b"nue"));
        assert!(is_syllable_bytes(b"lve") && is_syllable_bytes(b"nve"));
        assert_eq!(seq_ids(&segment("lue", 8)[0]), vec!["lve"]);
        assert_eq!(seq_ids(&segment("nue", 8)[0]), vec!["nve"]);
        assert_eq!(seq_ids(&segment("lueguo", 8)[0]), vec!["lve", "guo"]);
        assert_eq!(seq_ids(&segment("nuedai", 8)[0]), vec!["nve", "dai"]);
        // 原切分仍在（别名不吞掉 lu+e / nu+e）
        let seqs: Vec<Vec<&str>> = segment("lue", 8).iter().map(seq_ids).collect();
        assert!(seqs.contains(&vec!["lu", "e"]));
        // 其它含 ue 的音节不受影响
        assert_eq!(syllable_str(syllable_id("jue").unwrap()), Some("jue"));
        assert_eq!(syllable_str(syllable_id("yue").unwrap()), Some("yue"));
    }

    #[test]
    fn segment_basic() {
        let p = segment("nihao", 8);
        // 最短切分在前：ni+hao（两音节），其后是 ni+ha+o（"o" 也是合法音节）
        let ids: Vec<&str> = p[0].ids.iter().map(|&i| syllable_str(i).unwrap()).collect();
        assert_eq!(ids, vec!["ni", "hao"]);
        assert_eq!(p[0].byte_ends, vec![2, 5]);
        assert!(p.iter().any(|q| q.ids.len() == 3));
        assert!(segment("zzzz", 8).is_empty());
        assert!(segment("ni hao", 8).is_empty());
    }

    #[test]
    fn segment_fuzzy_maps_noncanonical_syllables() {
        // zuang 不是规范音节：精确切分只有 zu+ang；启用 zh-z 后出现单音节 zhuang
        let exact = segment("zuang", 8);
        assert_eq!(exact[0].len(), 2);
        use crate::types::FuzzyMask;
        let zh = FuzzyMask::from_bits(FuzzyMask::ZH_Z);
        let sh = FuzzyMask::from_bits(FuzzyMask::SH_S);
        let ch = FuzzyMask::from_bits(FuzzyMask::CH_C);
        let mapped = segment_fuzzy("zuang", 8, zh);
        assert_eq!(seq_ids(&mapped[0]), vec!["zhuang"]);
        assert_eq!(seq_ids(&segment_fuzzy("suang", 8, sh)[0]), vec!["shuang"]);
        assert_eq!(seq_ids(&segment_fuzzy("cuai", 8, ch)[0]), vec!["chuai"]);
        // 未开启对应模糊组时不映射
        assert_eq!(segment_fuzzy("zuang", 8, sh)[0].len(), 2);
    }

    #[test]
    fn segment_ambiguous() {
        let p = segment("xian", 8);
        let seqs: Vec<Vec<&str>> = p
            .iter()
            .map(|p| p.ids.iter().map(|&i| syllable_str(i).unwrap()).collect())
            .collect();
        assert!(seqs.contains(&vec!["xi", "an"]));
        assert!(seqs.contains(&vec!["xian"]));
    }

    #[test]
    fn segment_apostrophe() {
        let p = segment("xi'an", 8);
        assert_eq!(p.len(), 1);
        let seqs: Vec<&str> = p[0].ids.iter().map(|&i| syllable_str(i).unwrap()).collect();
        assert_eq!(seqs, vec!["xi", "an"]);
        assert_eq!(p[0].byte_ends, vec![2, 5]);

        let q = segment("xian'an", 8);
        // 所有切分都必须在强制分隔位置（字母边界 4，即 "xian|an" 的竖线处）断开
        assert!(q.iter().all(|p| p.byte_ends.contains(&4)));
        let seqs: Vec<Vec<&str>> = q
            .iter()
            .map(|p| p.ids.iter().map(|&i| syllable_str(i).unwrap()).collect())
            .collect();
        assert!(seqs.contains(&vec!["xian", "an"]));
        assert!(seqs.contains(&vec!["xi", "an", "an"]));
    }

    #[test]
    fn case_insensitive() {
        let p = segment("NiHao", 8);
        assert_eq!(p[0].ids, segment("nihao", 8)[0].ids);
        let seqs: Vec<&str> = p[0].ids.iter().map(|&i| syllable_str(i).unwrap()).collect();
        assert_eq!(seqs, vec!["ni", "hao"]);
    }

    /// 暴力枚举所有合法切分，按 (音节数, id 序列) 排序，用于校验 k-best DP 的完备性与次序。
    fn segment_bruteforce(raw: &str) -> Vec<(Vec<u16>, Vec<u32>)> {
        let mut letters: Vec<u8> = Vec::new();
        let mut byte_pos: Vec<u32> = Vec::new();
        let mut split: Vec<bool> = Vec::new();
        let mut pending = false;
        for (i, b) in raw.bytes().enumerate() {
            if b == b'\'' {
                pending = !letters.is_empty();
                continue;
            }
            letters.push(b.to_ascii_lowercase());
            byte_pos.push(i as u32);
            split.push(pending);
            pending = false;
        }
        fn go(
            i: usize,
            letters: &[u8],
            byte_pos: &[u32],
            split: &[bool],
            ids: &mut Vec<u16>,
            ends: &mut Vec<u32>,
            out: &mut Vec<(Vec<u16>, Vec<u32>)>,
        ) {
            if i == letters.len() {
                out.push((ids.clone(), ends.clone()));
                return;
            }
            for l in 1..=MAX_SYLLABLE_LEN.min(letters.len() - i) {
                let end = i + l;
                // 区间 (i, end] 内若有强制分隔（第 k 个字母前），则该音节跨过了分隔符。
                if (i + 1..end).any(|k| split[k]) {
                    break;
                }
                let Ok(tok) = std::str::from_utf8(&letters[i..end]) else {
                    continue;
                };
                let Some(id) = syllable_id(tok) else {
                    continue;
                };
                ids.push(id);
                ends.push(byte_pos[end - 1] + 1);
                go(end, letters, byte_pos, split, ids, ends, out);
                ids.pop();
                ends.pop();
            }
        }
        let mut out = Vec::new();
        let mut ids = Vec::new();
        let mut ends = Vec::new();
        // 强制分隔位置 k 表示字母 k-1 与 k 不能在同一音节内；go 内用 (i+1..end) 检查跨越。
        go(0, &letters, &byte_pos, &split, &mut ids, &mut ends, &mut out);
        out.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.0.cmp(&b.0)));
        out
    }

    #[test]
    fn segment_matches_bruteforce() {
        let pieces = ["ni", "hao", "xi", "an", "xian", "a", "e", "o", "zh", "ang", "zhuang", "lv", "n", "g", "sh", "i"];
        let mut seed: u64 = 0x5eed_1234_abcd_9876;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for _ in 0..400 {
            let parts = 1 + next() % 3;
            let mut s = String::new();
            for j in 0..parts {
                if j > 0 && next() % 5 == 0 {
                    s.push('\'');
                }
                s.push_str(pieces[next() % pieces.len()]);
            }
            let brute = segment_bruteforce(&s);
            for max_paths in [1usize, 2, 3, 8, 32] {
                let got = segment(&s, max_paths);
                let expect: Vec<(Vec<u16>, Vec<u32>)> = brute.iter().take(max_paths).cloned().collect();
                let got_pairs: Vec<(Vec<u16>, Vec<u32>)> = got.iter().map(|p| (p.ids.clone(), p.byte_ends.clone())).collect();
                assert_eq!(got_pairs, expect, "raw={s:?} max_paths={max_paths}");
            }
        }
    }

    fn seq_ids(p: &SyllablePath) -> Vec<&'static str> {
        p.ids.iter().map(|&i| syllable_str(i).unwrap()).collect()
    }

    #[test]
    fn syllables_with_prefix_basic() {
        let n = syllables_with_prefix(b"zh");
        let strs: Vec<&str> = n.iter().map(|&i| syllable_str(i).unwrap()).collect();
        assert!(strs.contains(&"zha") && strs.contains(&"zheng") && strs.contains(&"zhuo"));
        assert!(strs.iter().all(|s| s.starts_with("zh") && s.len() > 2));
        // 完整音节本身须再长于尾串才算“真前缀”：`zhi` 可以补成 `zh...`? 实际无更长音节以 zhi 开头；
        // `zhe` 可补成 `zhei`/`zhen`/`zheng` 等。
        assert!(syllables_with_prefix(b"zhi").is_empty());
        let zhe: Vec<&str> = syllables_with_prefix(b"zhe")
            .iter()
            .map(|&i| syllable_str(i).unwrap())
            .collect();
        assert!(zhe.contains(&"zhen") && zhe.contains(&"zhei") && zhe.contains(&"zheng"));
        // 不是任何音节前缀 / 非小写字母
        assert!(syllables_with_prefix(b"v").is_empty());
        assert!(syllables_with_prefix(b"zx").is_empty());
        assert!(syllables_with_prefix(b"Z").is_empty());
        assert!(syllables_with_prefix(b"").is_empty());
    }

    #[test]
    fn incomplete_splits_basic() {
        // buz：完整部分 bu，尾串 z 匹配 z*/zh*
        let sp = incomplete_splits("buz", 8, 8);
        assert_eq!(sp.len(), 1);
        assert_eq!(seq_ids(&sp[0].path), vec!["bu"]);
        let next: Vec<&str> = sp[0].next_ids.iter().map(|&i| syllable_str(i).unwrap()).collect();
        assert!(next.contains(&"zai") && next.contains(&"zhi") && next.contains(&"zheng") && next.contains(&"zuo"));

        // buzh：完整部分 bu，尾串 zh 只匹配 zh*
        let sp = incomplete_splits("buzh", 8, 8);
        assert_eq!(sp.len(), 1);
        assert_eq!(seq_ids(&sp[0].path), vec!["bu"]);
        let next: Vec<&str> = sp[0].next_ids.iter().map(|&i| syllable_str(i).unwrap()).collect();
        assert!(next.contains(&"zha") && next.contains(&"zheng"));
        assert!(next.iter().all(|s| s.starts_with("zh") && s.len() > 2));

        // buzhengc / buzhengch：完整部分 bu+zheng，尾串 c / ch
        for (raw, must) in [("buzhengc", "chang"), ("buzhengch", "chang"), ("buzhengch", "cheng")] {
            let sp = incomplete_splits(raw, 8, 8);
            assert_eq!(sp.len(), 1, "{raw}");
            assert_eq!(seq_ids(&sp[0].path), vec!["bu", "zheng"], "{raw}");
            let next: Vec<&str> = sp[0].next_ids.iter().map(|&i| syllable_str(i).unwrap()).collect();
            assert!(next.contains(&must), "{raw} 应匹配 {must}: {next:?}");
        }

        // shejih：完整部分 she+ji，尾串 h 匹配 h*
        let sp = incomplete_splits("shejih", 8, 8);
        assert!(sp.iter().any(|s| seq_ids(&s.path) == vec!["she", "ji"]
            && s.next_ids.iter().any(|&i| syllable_str(i) == Some("hao"))));

        // xianz：完整部分有两个合法切分（xian / xi+an）
        let sp = incomplete_splits("xianz", 8, 8);
        let seqs: Vec<Vec<&str>> = sp.iter().map(|s| seq_ids(&s.path)).collect();
        assert!(seqs.contains(&vec!["xian"]) && seqs.contains(&vec!["xi", "an"]));

        // 分隔符：bu'zh 合法；buz'h（尾串跨分隔）不合法
        let sp = incomplete_splits("bu'zh", 8, 8);
        assert_eq!(sp.len(), 1);
        assert_eq!(seq_ids(&sp[0].path), vec!["bu"]);
        assert!(incomplete_splits("buz'h", 8, 8).is_empty());

        // 无完整音节 / 尾串不是音节前缀 / 单字母：不产生解释
        for raw in ["z", "zh", "b", "hello", "github", "zzzz", "ni hao", ""] {
            assert!(incomplete_splits(raw, 8, 8).is_empty(), "{raw} 不应有解释");
        }
        // ok：`o` 是完整音节 + 尾串 k
        let sp = incomplete_splits("ok", 8, 8);
        assert_eq!(sp.len(), 1);
        assert_eq!(seq_ids(&sp[0].path), vec!["o"]);
    }
}
