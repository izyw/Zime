//! 临时诊断：长输入切分路径与各路径跨度的重复度。
use std::collections::HashSet;

use engine_core::pinyin::codec::segment_for;
use engine_core::types::CodecKind;

fn main() {
    let raw = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "jintiantianqihenhaowomenyiqiqugongyuanwan".to_string());
    for len in [14usize, 20, 28, 38] {
        let r = &raw[..raw.char_indices().nth(len).map(|(i, _)| i).unwrap_or(raw.len())];
        let paths = segment_for(CodecKind::Full, r, 8);
        let mut pairs = 0usize;
        let mut uniq: HashSet<Vec<u16>> = HashSet::new();
        let ks: Vec<usize> = paths.iter().map(|p| p.ids.len()).collect();
        for p in &paths {
            let k = p.ids.len();
            for i in 0..k {
                for j in (i + 1)..=(i + 12).min(k) {
                    pairs += 1;
                    uniq.insert(p.ids[i..j].to_vec());
                }
            }
        }
        println!(
            "{} chars: paths={} ks={:?} pairs={} uniq_span={}",
            len,
            paths.len(),
            ks,
            pairs,
            uniq.len()
        );
    }
}
