//! 模糊音（P2）：8 组位掩码 → 规范拼音音节的等价类。
//!
//! 语义与现版宿主的归一化折叠一致：对音节应用启用组的折叠规则，
//! 折叠结果相同的音节互为模糊等价：
//! - 声母：`zh→z`、`ch→c`、`sh→s`、`n→l`（不含 `ng`）、`f→h`；
//! - 韵尾：`ang→an`、`eng→en`、`ing→in`。
//!
//! 等价关系对全部启用组取闭包（组间可叠加：`zh-z` + `an-ang` 下
//! `zhan/zan/zhang/zang` 同属一类）。模糊只作用于规范拼音层的完整音节，
//! 不改变解码与切分；`FuzzyMask::NONE` 时每个音节只等价于自身。

use super::{syllable_count, syllable_id, syllable_str};
use crate::types::FuzzyMask;

/// 单音节在某组规则下的“伙伴”字节串（双向变换，未校验是否为合法音节）。
fn partner_bytes(s: &str, bit: u16) -> Option<([u8; 8], usize)> {
    let b = s.as_bytes();
    let n = b.len();
    if n == 0 || n > 6 {
        return None;
    }
    let mut out = [0u8; 8];
    match bit {
        FuzzyMask::ZH_Z => {
            if n >= 2 && b[0] == b'z' && b[1] == b'h' {
                out[0] = b'z';
                out[1..n - 1].copy_from_slice(&b[2..]);
                Some((out, n - 1))
            } else if b[0] == b'z' {
                out[0] = b'z';
                out[1] = b'h';
                out[2..n + 1].copy_from_slice(&b[1..]);
                Some((out, n + 1))
            } else {
                None
            }
        }
        FuzzyMask::CH_C => {
            if n >= 2 && b[0] == b'c' && b[1] == b'h' {
                out[0] = b'c';
                out[1..n - 1].copy_from_slice(&b[2..]);
                Some((out, n - 1))
            } else if b[0] == b'c' {
                out[0] = b'c';
                out[1] = b'h';
                out[2..n + 1].copy_from_slice(&b[1..]);
                Some((out, n + 1))
            } else {
                None
            }
        }
        FuzzyMask::SH_S => {
            if n >= 2 && b[0] == b's' && b[1] == b'h' {
                out[0] = b's';
                out[1..n - 1].copy_from_slice(&b[2..]);
                Some((out, n - 1))
            } else if b[0] == b's' {
                out[0] = b's';
                out[1] = b'h';
                out[2..n + 1].copy_from_slice(&b[1..]);
                Some((out, n + 1))
            } else {
                None
            }
        }
        FuzzyMask::N_L => {
            if b[0] == b'n' {
                out[0] = b'l';
                out[1..n].copy_from_slice(&b[1..]);
                Some((out, n))
            } else if b[0] == b'l' {
                out[0] = b'n';
                out[1..n].copy_from_slice(&b[1..]);
                Some((out, n))
            } else {
                None
            }
        }
        FuzzyMask::F_H => {
            if b[0] == b'f' {
                out[0] = b'h';
                out[1..n].copy_from_slice(&b[1..]);
                Some((out, n))
            } else if b[0] == b'h' {
                out[0] = b'f';
                out[1..n].copy_from_slice(&b[1..]);
                Some((out, n))
            } else {
                None
            }
        }
        FuzzyMask::AN_ANG => {
            if n >= 3 && b.ends_with(b"ang") {
                out[..n - 1].copy_from_slice(&b[..n - 1]);
                Some((out, n - 1))
            } else if n >= 2 && b.ends_with(b"an") {
                out[..n].copy_from_slice(b);
                out[n] = b'g';
                Some((out, n + 1))
            } else {
                None
            }
        }
        FuzzyMask::EN_ENG => {
            if n >= 3 && b.ends_with(b"eng") {
                out[..n - 1].copy_from_slice(&b[..n - 1]);
                Some((out, n - 1))
            } else if n >= 2 && b.ends_with(b"en") {
                out[..n].copy_from_slice(b);
                out[n] = b'g';
                Some((out, n + 1))
            } else {
                None
            }
        }
        FuzzyMask::IN_ING => {
            if n >= 3 && b.ends_with(b"ing") {
                out[..n - 1].copy_from_slice(&b[..n - 1]);
                Some((out, n - 1))
            } else if n >= 2 && b.ends_with(b"in") {
                out[..n].copy_from_slice(b);
                out[n] = b'g';
                Some((out, n + 1))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// 音节 `id` 在组 `bit` 下的伙伴音节 id（不存在或等于自身时返回 None）。
fn partner_id(id: u16, bit: u16) -> Option<u16> {
    let s = syllable_str(id)?;
    let (buf, n) = partner_bytes(s, bit)?;
    let t = std::str::from_utf8(&buf[..n]).ok()?;
    syllable_id(t).filter(|&p| p != id)
}

/// 全部 8 个模糊组（按位序）。
const GROUPS: [u16; 8] = [
    FuzzyMask::ZH_Z,
    FuzzyMask::CH_C,
    FuzzyMask::SH_S,
    FuzzyMask::N_L,
    FuzzyMask::F_H,
    FuzzyMask::AN_ANG,
    FuzzyMask::EN_ENG,
    FuzzyMask::IN_ING,
];

/// 非规范音节串在模糊掩码下能否映射回一个规范音节 id（如 `zuang` 在 `zh-z` 下 → `zhuang`、
/// `len` 在 `n-l` 下 → `nen`）。仅在 `syllable_id(tok)` 失败时调用，避免改写规范音节。
/// 按 `GROUPS` 定序取首个命中，结果确定。
pub(crate) fn fuzzy_token_id(tok: &str, mask: FuzzyMask) -> Option<u16> {
    if tok.is_empty() || mask.bits() == 0 {
        return None;
    }
    let b = tok.as_bytes();
    if b.len() > 6 {
        return None;
    }
    for &bit in &GROUPS {
        if !mask.contains(bit) {
            continue;
        }
        let Some((out, n)) = partner_bytes(tok, bit) else {
            continue;
        };
        let Ok(partner) = std::str::from_utf8(&out[..n]) else {
            continue;
        };
        if let Some(id) = syllable_id(partner) {
            return Some(id);
        }
    }
    None
}

/// 某模糊掩码下的音节等价类表（在 `Session::new` / 模糊选项变化时构建一次）。
#[derive(Clone, Debug)]
pub struct FuzzyTable {
    mask: FuzzyMask,
    /// `offsets[id]..offsets[id + 1]` 是音节 `id` 的等价类（含自身，升序）在 `ids` 中的区间。
    offsets: Vec<u16>,
    ids: Vec<u16>,
}

impl FuzzyTable {
    /// 构建等价类表；`FuzzyMask::NONE` 时每个音节单独一类。
    pub fn new(mask: FuzzyMask) -> FuzzyTable {
        let n = syllable_count();
        let mut parent: Vec<u16> = (0..=n as u16).collect();
        fn find(parent: &mut [u16], mut x: u16) -> u16 {
            while parent[x as usize] != x {
                parent[x as usize] = parent[parent[x as usize] as usize];
                x = parent[x as usize];
            }
            x
        }
        for &bit in &GROUPS {
            if !mask.contains(bit) {
                continue;
            }
            for id in 0..n as u16 {
                if let Some(p) = partner_id(id, bit) {
                    let ra = find(&mut parent, id);
                    let rb = find(&mut parent, p);
                    if ra != rb {
                        // 小的 root 优先，保证结果与音节遍历顺序无关的确定性
                        let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
                        parent[hi as usize] = lo;
                    }
                }
            }
        }
        let mut root_of = vec![0u16; n];
        for id in 0..n {
            root_of[id] = find(&mut parent, id as u16);
        }
        // 每个 root 的成员（升序，因为 id 递增遍历）
        let mut by_root: Vec<Vec<u16>> = vec![Vec::new(); n];
        for (id, &r) in root_of.iter().enumerate() {
            by_root[r as usize].push(id as u16);
        }
        let mut offsets = Vec::with_capacity(n + 1);
        let mut ids: Vec<u16> = Vec::with_capacity(n * 2);
        for &r in &root_of {
            offsets.push(ids.len() as u16);
            ids.extend_from_slice(&by_root[r as usize]);
        }
        offsets.push(ids.len() as u16);
        FuzzyTable { mask, offsets, ids }
    }

    #[inline]
    pub fn mask(&self) -> FuzzyMask {
        self.mask
    }

    /// 是否有任何模糊组生效（关闭时流水线走精确路径）。
    #[inline]
    pub fn enabled(&self) -> bool {
        self.mask.bits() != 0
    }

    /// 音节 `id` 的等价类（含自身，升序）。
    #[inline]
    pub fn class(&self, id: u16) -> &[u16] {
        let i = id as usize;
        if i + 1 >= self.offsets.len() {
            return &[];
        }
        &self.ids[self.offsets[i] as usize..self.offsets[i + 1] as usize]
    }
}

/// 独立参照实现：与宿主的归一化折叠完全一致（用于校验等价类定义，不参与运行期路径）。
#[cfg(test)]
fn host_fold(syl: &str, mask: FuzzyMask) -> String {
    let mut s = syl.to_string();
    if mask.contains(FuzzyMask::IN_ING) && s.ends_with("ing") {
        s.truncate(s.len() - 1);
    } else if mask.contains(FuzzyMask::EN_ENG) && s.ends_with("eng") {
        s.truncate(s.len() - 1);
    } else if mask.contains(FuzzyMask::AN_ANG) && s.ends_with("ang") {
        s.truncate(s.len() - 1);
    }
    if mask.contains(FuzzyMask::ZH_Z) && s.starts_with("zh") {
        s.remove(1);
    } else if mask.contains(FuzzyMask::CH_C) && s.starts_with("ch") {
        s.remove(1);
    } else if mask.contains(FuzzyMask::SH_S) && s.starts_with("sh") {
        s.remove(1);
    } else if mask.contains(FuzzyMask::N_L) && s.starts_with('n') && !s.starts_with("ng") {
        s.replace_range(0..1, "l");
    } else if mask.contains(FuzzyMask::F_H) && s.starts_with('f') {
        s.replace_range(0..1, "h");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class_strs(t: &FuzzyTable, syl: &str) -> Vec<&'static str> {
        let id = syllable_id(syl).unwrap();
        t.class(id).iter().map(|&i| syllable_str(i).unwrap()).collect()
    }

    #[test]
    fn none_mask_is_identity() {
        let t = FuzzyTable::new(FuzzyMask::NONE);
        assert!(!t.enabled());
        for id in 0..syllable_count() as u16 {
            assert_eq!(t.class(id), &[id]);
        }
    }

    #[test]
    fn single_groups() {
        let t = FuzzyTable::new(FuzzyMask::from_bits(FuzzyMask::ZH_Z));
        assert!(t.enabled());
        assert_eq!(class_strs(&t, "zhong"), vec!["zhong", "zong"]);
        assert_eq!(class_strs(&t, "zong"), vec!["zhong", "zong"]);
        assert_eq!(class_strs(&t, "zi"), vec!["zhi", "zi"]);
        assert_eq!(class_strs(&t, "zhi"), vec!["zhi", "zi"]);
        // 无伙伴或无关音节保持单元素类
        assert_eq!(class_strs(&t, "zhua"), vec!["zhua"]);
        assert_eq!(class_strs(&t, "guo"), vec!["guo"]);

        let t = FuzzyTable::new(FuzzyMask::from_bits(FuzzyMask::CH_C));
        assert_eq!(class_strs(&t, "chi"), vec!["chi", "ci"]);
        assert_eq!(class_strs(&t, "chang"), vec!["cang", "chang"]);

        let t = FuzzyTable::new(FuzzyMask::from_bits(FuzzyMask::SH_S));
        assert_eq!(class_strs(&t, "shang"), vec!["sang", "shang"]);
        assert_eq!(class_strs(&t, "shi"), vec!["shi", "si"]);

        let t = FuzzyTable::new(FuzzyMask::from_bits(FuzzyMask::N_L));
        assert_eq!(class_strs(&t, "lai"), vec!["lai", "nai"]);
        assert_eq!(class_strs(&t, "nv"), vec!["lv", "nv"]);
        assert_eq!(class_strs(&t, "la"), vec!["la", "na"]);

        let t = FuzzyTable::new(FuzzyMask::from_bits(FuzzyMask::F_H));
        assert_eq!(class_strs(&t, "fei"), vec!["fei", "hei"]);
        assert_eq!(class_strs(&t, "fu"), vec!["fu", "hu"]);
        // 宿主规则只有 f→h 折叠：hui 无 f 开头的合法伙伴
        assert_eq!(class_strs(&t, "hui"), vec!["hui"]);
        assert_eq!(class_strs(&t, "hou"), vec!["fou", "hou"]);

        let t = FuzzyTable::new(FuzzyMask::from_bits(FuzzyMask::AN_ANG));
        assert_eq!(class_strs(&t, "fang"), vec!["fan", "fang"]);
        assert_eq!(class_strs(&t, "jiang"), vec!["jian", "jiang"]);
        assert_eq!(class_strs(&t, "xiang"), vec!["xian", "xiang"]);

        let t = FuzzyTable::new(FuzzyMask::from_bits(FuzzyMask::EN_ENG));
        assert_eq!(class_strs(&t, "sheng"), vec!["shen", "sheng"]);
        assert_eq!(class_strs(&t, "en"), vec!["en", "eng"]);

        let t = FuzzyTable::new(FuzzyMask::from_bits(FuzzyMask::IN_ING));
        assert_eq!(class_strs(&t, "ying"), vec!["yin", "ying"]);
        assert_eq!(class_strs(&t, "qing"), vec!["qin", "qing"]);
    }

    #[test]
    fn groups_compose() {
        let mask = FuzzyMask::from_bits(FuzzyMask::ZH_Z | FuzzyMask::AN_ANG);
        let t = FuzzyTable::new(mask);
        assert_eq!(class_strs(&t, "zhan"), vec!["zan", "zang", "zhan", "zhang"]);
        assert_eq!(class_strs(&t, "zhang"), vec!["zan", "zang", "zhan", "zhang"]);
        assert_eq!(class_strs(&t, "zang"), vec!["zan", "zang", "zhan", "zhang"]);
        assert_eq!(class_strs(&t, "zan"), vec!["zan", "zang", "zhan", "zhang"]);
        // 不同组独立叠加
        let mask = FuzzyMask::from_bits(FuzzyMask::SH_S | FuzzyMask::IN_ING);
        let t = FuzzyTable::new(mask);
        assert_eq!(class_strs(&t, "sheng"), vec!["seng", "sheng"]);
        assert_eq!(class_strs(&t, "xing"), vec!["xin", "xing"]);
    }

    /// 完备性：对多种掩码，类等价关系必须与宿主折叠参照实现逐音节对一致。
    #[test]
    fn classes_match_host_fold_definition() {
        let masks = [
            FuzzyMask::NONE,
            FuzzyMask::from_bits(FuzzyMask::ZH_Z),
            FuzzyMask::from_bits(FuzzyMask::CH_C),
            FuzzyMask::from_bits(FuzzyMask::SH_S),
            FuzzyMask::from_bits(FuzzyMask::N_L),
            FuzzyMask::from_bits(FuzzyMask::F_H),
            FuzzyMask::from_bits(FuzzyMask::AN_ANG),
            FuzzyMask::from_bits(FuzzyMask::EN_ENG),
            FuzzyMask::from_bits(FuzzyMask::IN_ING),
            FuzzyMask::from_bits(FuzzyMask::ZH_Z | FuzzyMask::CH_C | FuzzyMask::SH_S),
            FuzzyMask::from_bits(FuzzyMask::AN_ANG | FuzzyMask::EN_ENG | FuzzyMask::IN_ING),
            FuzzyMask::from_bits(FuzzyMask::ZH_Z | FuzzyMask::AN_ANG | FuzzyMask::N_L | FuzzyMask::IN_ING),
            FuzzyMask::from_bits(0x00ff),
        ];
        let n = syllable_count();
        for &mask in &masks {
            let t = FuzzyTable::new(mask);
            let folded: Vec<String> = (0..n)
                .map(|i| host_fold(syllable_str(i as u16).unwrap(), mask))
                .collect();
            for a in 0..n {
                let expect: Vec<u16> = (0..n)
                    .filter(|&b| folded[b] == folded[a])
                    .map(|b| b as u16)
                    .collect();
                assert_eq!(t.class(a as u16), &expect[..], "mask={:?} syllable={}", mask, syllable_str(a as u16).unwrap());
            }
        }
    }
}
