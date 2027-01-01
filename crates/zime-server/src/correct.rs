//! 宿主侧拼音辅助表：词频、读音匹配、单字表（按读音查常用字）与拼写切分/模糊音折叠。
//!
//! 词频来自随包的宿主词表目录 `engine/host`（`base.dict.yaml` 多字词权重 + `8105.dict.yaml`
//! 单字权重与读音），后台线程首次加载后常驻；加载失败时查询一律返回 0，
//! 单字表为空，不影响正常输入（排序退化为不按词频/读音校验，长句补充退化为按位置归字）。
//! 拼写切分、音节计数与模糊音折叠为纯规则算法，不依赖词表。纠错由自研引擎会话内部完成。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

const FREQ_MIN_WEIGHT: u32 = 500;

static DICT_DIR: OnceLock<PathBuf> = OnceLock::new();

/// 紧凑词表条目：词与读音都放在 `DictIndex::arenas` 里，只存偏移/长度/权重（16 字节）。
/// 偏移高 4 位是所属 arena 分块下标、低 28 位是块内字节偏移：并行解析出的各分块
/// 不需要拷贝合并进同一块 arena，零拷贝直接拼成索引。
const PART_SHIFT: u32 = 28;
const OFF_MASK: u32 = (1 << PART_SHIFT) - 1;

#[derive(Clone, Copy)]
struct Entry {
    w_off: u32,
    py_off: u32,
    freq: u32,
    w_len: u16,
    py_len: u16,
}

struct DictIndex {
    /// 并行解析的各个分块 arena（末位是合并重复词时追加读音的 extra 块）
    arenas: Vec<String>,
    entries: Vec<Entry>,
    /// 开放寻址哈希表：值 = 条目下标 + 1（0 = 空槽）
    table: Vec<u32>,
    mask: usize,
}

/// 按编码偏移取分块里的字节切片。
#[inline]
fn part_slice<'a>(arenas: &'a [impl AsRef<[u8]>], off: u32, len: usize) -> &'a [u8] {
    let p = (off >> PART_SHIFT) as usize;
    let o = (off & OFF_MASK) as usize;
    &arenas[p].as_ref()[o..o + len]
}

#[inline]
fn hash_word(b: &[u8]) -> u32 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &c in b {
        h ^= c as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (h ^ (h >> 32)) as u32
}

/// 哈希槽位：32 位哈希做 Fibonacci 乘法取高位，落到 2^k-1 掩码。
/// 建表按哈希有序插入，若直接取低位会成簇；乘散后均匀铺开。
#[inline]
fn slot_of(h: u32, mask: usize) -> usize {
    (((h as u64).wrapping_mul(0x9E37_79B1) >> 32) as usize) & mask
}

impl DictIndex {
    #[inline]
    fn word_of(&self, e: &Entry) -> &str {
        // 切片均来自原样写入的合法 UTF-8 词串
        unsafe { std::str::from_utf8_unchecked(part_slice(&self.arenas, e.w_off, e.w_len as usize)) }
    }
    #[inline]
    fn pinyin_of(&self, e: &Entry) -> &str {
        unsafe { std::str::from_utf8_unchecked(part_slice(&self.arenas, e.py_off, e.py_len as usize)) }
    }
    #[inline]
    fn find(&self, word: &str) -> Option<usize> {
        if self.table.is_empty() {
            return None;
        }
        let mask = self.mask;
        let mut i = slot_of(hash_word(word.as_bytes()), mask);
        loop {
            let v = self.table[i];
            if v == 0 {
                return None;
            }
            let idx = (v - 1) as usize;
            if self.word_of(&self.entries[idx]) == word {
                return Some(idx);
            }
            i = (i + 1) & mask;
        }
    }
    #[inline]
    fn freq(&self, word: &str) -> u32 {
        self.find(word).map(|i| self.entries[i].freq).unwrap_or(0)
    }
    #[inline]
    fn pinyin(&self, word: &str) -> Option<&str> {
        let i = self.find(word)?;
        let e = &self.entries[i];
        if e.py_len == 0 {
            return None;
        }
        Some(self.pinyin_of(e))
    }
}

static DICT: OnceLock<DictIndex> = OnceLock::new();

/// 设置词库目录并后台预热词频表与单字表（不阻塞服务启动）。
pub fn init(dict_dir: &std::path::Path) {
    let _ = DICT_DIR.set(dict_dir.to_path_buf());
    let _ = std::thread::Builder::new()
        .name("zime-correct-freq".into())
        .spawn(|| {
            let _ = dict();
            // 单字读音表也从同一份紧凑词表建好，避免首个 CAND 再做一次懒构建
            let _ = char_index();
        });
}

fn dict() -> &'static DictIndex {
    DICT.get_or_init(build_dict)
}

/// 权重列解析：等价于 `str::from_utf8(..)?.trim().parse::<u32>().ok()`（权重都是 ASCII 数字），
/// 手写跳过两端空白与逐位累加，避免每行一次通用解析器调用。
#[inline]
fn parse_weight(b: &[u8]) -> Option<u32> {
    #[inline]
    fn is_ws(c: u8) -> bool {
        matches!(c, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c)
    }
    let mut i = 0usize;
    while i < b.len() && is_ws(b[i]) {
        i += 1;
    }
    let mut j = b.len();
    while j > i && is_ws(b[j - 1]) {
        j -= 1;
    }
    if i < j && b[i] == b'+' {
        i += 1;
    }
    if i >= j {
        return None;
    }
    let mut v: u32 = 0;
    while i < j {
        let c = b[i];
        if !c.is_ascii_digit() {
            return None;
        }
        v = v.checked_mul(10)?.checked_add((c - b'0') as u32)?;
        i += 1;
    }
    Some(v)
}

/// 一个并行解析分块的产物：词条、`词/读音` 共用的字节 arena、以及 (哈希<<32 | 局部下标)。
struct Part {
    arena: Vec<u8>,
    entries: Vec<Entry>,
    hashes: Vec<u64>,
}

/// 解析完整的行区间（以行边界开始/结束），行为与单线程版本一致：
/// 每行 `词 \t 读音 \t ... \t 权重`（≥3 列；读音列取第一个与第二个 tab 之间，权重取最后一列）。
fn parse_lines(buf: &[u8]) -> Part {
    if buf.is_empty() {
        return Part {
            arena: Vec::new(),
            entries: Vec::new(),
            hashes: Vec::new(),
        };
    }
    let est_lines = buf.len() / 28 + 16;
    let mut arena: Vec<u8> = Vec::with_capacity(buf.len() * 3 / 4 + 64);
    let mut entries: Vec<Entry> = Vec::with_capacity(est_lines);
    let mut hashes: Vec<u64> = Vec::with_capacity(est_lines);
    let mut py_buf: Vec<u8> = Vec::with_capacity(64);
    // 整块先过一次 UTF-8 校验（SIMD）：合法时按 ASCII 边界切出的词切片必然也合法
    let buf_utf8 = std::str::from_utf8(buf).is_ok();
    let mut p = 0usize;
    while p < buf.len() {
        let start = p;
        while p < buf.len() && buf[p] != b'\n' {
            p += 1;
        }
        let mut end = p;
        if p < buf.len() {
            p += 1;
        }
        while end > start && buf[end - 1] == b'\r' {
            end -= 1;
        }
        let line = &buf[start..end];
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        // 第一个 tab 前是词；第一个与第二个 tab 之间是读音列（边扫边收集）
        let mut i = 0usize;
        while i < line.len() && line[i] != b'\t' {
            i += 1;
        }
        if i >= line.len() {
            continue;
        }
        let word_b = &line[..i];
        py_buf.clear();
        let mut py_ok = true;
        let mut j = i + 1;
        while j < line.len() && line[j] != b'\t' {
            let c = line[j];
            if c.is_ascii_lowercase() {
                py_buf.push(c);
            } else if c != b' ' && c != b'\'' {
                py_ok = false;
            }
            j += 1;
        }
        if j >= line.len() {
            continue;
        }
        // 权重列取最后一个 tab 之后（三列时就是第二个 tab 之后）
        let mut last = j;
        let mut k = j + 1;
        while k < line.len() {
            if line[k] == b'\t' {
                last = k;
            }
            k += 1;
        }
        let Some(w) = parse_weight(&line[last + 1..]) else { continue };
        let word: &str = if buf_utf8 {
            // 安全：整块为合法 UTF-8，word_b 以 ASCII 的 tab/换行为边界
            unsafe { std::str::from_utf8_unchecked(word_b) }
        } else {
            match std::str::from_utf8(word_b) {
                Ok(s) => s,
                Err(_) => continue,
            }
        };
        if word.len() > u16::MAX as usize {
            continue;
        }
        if py_buf.is_empty() || py_buf.len() > u16::MAX as usize {
            py_ok = false;
        }
        let w_off = arena.len() as u32;
        arena.extend_from_slice(word_b);
        let (py_off, py_len) = if py_ok {
            let off = arena.len() as u32;
            arena.extend_from_slice(&py_buf);
            (off, (arena.len() as u32 - off) as u16)
        } else {
            (0u32, 0u16)
        };
        let idx = entries.len() as u32;
        entries.push(Entry {
            w_off,
            py_off,
            freq: if w >= FREQ_MIN_WEIGHT { w } else { 0 },
            w_len: word.len() as u16,
            py_len,
        });
        hashes.push(((hash_word(word_b) as u64) << 32) | idx as u64);
    }
    Part {
        arena,
        entries,
        hashes,
    }
}

/// 把 [0, buf.len()) 按行边界切成至多 n 段（每段以完整行开始/结束）。
fn line_ranges(buf: &[u8], n: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if buf.is_empty() || n <= 1 {
        if !buf.is_empty() {
            out.push((0, buf.len()));
        }
        return out;
    }
    let mut start = 0usize;
    for k in 1..n {
        if start >= buf.len() {
            break;
        }
        let mut p = buf.len() * k / n;
        if p <= start {
            continue;
        }
        while p < buf.len() && buf[p] != b'\n' {
            p += 1;
        }
        if p < buf.len() {
            p += 1; // 切在换行后，下一段从新行开始
        }
        if p > start && p < buf.len() {
            out.push((start, p));
            start = p;
        }
    }
    if start < buf.len() {
        out.push((start, buf.len()));
    }
    out
}

/// 按词哈希的高 24 位做稳定 LSD 基数排序（3 趟 8 位）：只要相同哈希（即相同词）
/// 挨在一起即可判重，低 8 位不参与排序以省一趟；同词哈希相同必然同组。
fn radix_sort_by_hash(v: &mut Vec<u64>) {
    let n = v.len();
    if n <= 1 {
        return;
    }
    let mut tmp: Vec<u64> = vec![0u64; n];
    for shift in [40u32, 48, 56] {
        let mut counts = [0u32; 256];
        for &x in v.iter() {
            counts[((x >> shift) & 0xff) as usize] += 1;
        }
        let mut acc = 0u32;
        for c in counts.iter_mut() {
            let k = *c;
            *c = acc;
            acc += k;
        }
        for &x in v.iter() {
            let b = ((x >> shift) & 0xff) as usize;
            tmp[counts[b] as usize] = x;
            counts[b] += 1;
        }
        std::mem::swap(v, &mut tmp);
    }
}

fn build_dict() -> DictIndex {
    let t_all = std::time::Instant::now();
    let empty = || DictIndex {
        arenas: Vec::new(),
        entries: Vec::new(),
        table: Vec::new(),
        mask: 0,
    };
    let Some(dir) = DICT_DIR.get() else {
        return empty();
    };
    let names = ["base.dict.yaml", "8105.dict.yaml"];
    let mut raw: Vec<Vec<u8>> = Vec::with_capacity(names.len());
    for name in names {
        raw.push(std::fs::read(dir.join(name)).unwrap_or_default());
    }
    if raw.iter().all(|b| b.is_empty()) {
        return empty();
    }
    let t_read = t_all.elapsed();

    // 并行分块解析（按行边界切）：16.6 MB / 550k 行单核约 70ms，按核切块并行后
    // 二十毫秒内完成；各块独立顺序写局部 arena/entries/hashes，合并后再统一排序建表。
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 12);
    let mut jobs: Vec<(usize, usize, usize)> = Vec::new(); // (file_idx, start, end)
    for (fi, buf) in raw.iter().enumerate() {
        let want = if fi == 0 { n_threads } else { 1 };
        for (s, e) in line_ranges(buf, want) {
            jobs.push((fi, s, e));
        }
    }
    let parts: Vec<Part> = std::thread::scope(|sc| {
        let mut handles = Vec::with_capacity(jobs.len());
        for &(fi, s, e) in &jobs {
            let slice = &raw[fi][s..e];
            handles.push(sc.spawn(move || parse_lines(slice)));
        }
        handles
            .into_iter()
            .map(|h| {
                h.join().unwrap_or(Part {
                    arena: Vec::new(),
                    entries: Vec::new(),
                    hashes: Vec::new(),
                })
            })
            .collect()
    });
    drop(raw);
    let t_join = t_all.elapsed();

    // 合并：各分块 arena 零拷贝挂到 arenas（偏移高位记分块号），只拷 entries/hashes 并平移下标
    let total_entries: usize = parts.iter().map(|p| p.entries.len()).sum();
    let mut arenas: Vec<Vec<u8>> = Vec::with_capacity(parts.len() + 1);
    let mut entries: Vec<Entry> = Vec::with_capacity(total_entries);
    let mut hashes: Vec<u64> = Vec::with_capacity(total_entries);
    for (pi, mut part) in parts.into_iter().enumerate() {
        debug_assert!(pi < (1 << (32 - PART_SHIFT)) - 1);
        debug_assert!(part.arena.len() <= OFF_MASK as usize);
        let pbase = (pi as u32) << PART_SHIFT;
        for e in part.entries.iter_mut() {
            e.w_off = pbase | e.w_off;
            if e.py_len != 0 {
                e.py_off = pbase | e.py_off;
            }
        }
        if !entries.is_empty() {
            let e_off = entries.len() as u64;
            for h in part.hashes.iter_mut() {
                *h = (*h & 0xffff_ffff_0000_0000) | ((*h as u32) as u64 + e_off);
            }
        }
        entries.extend_from_slice(&part.entries);
        hashes.extend_from_slice(&part.hashes);
        arenas.push(std::mem::take(&mut part.arena));
    }
    // 重复词合并时追加读音的 extra arena，固定为最后一个分块
    let extra_idx = arenas.len() as u32;
    arenas.push(Vec::new());
    let t_parse = t_all.elapsed();

    // 第二遍：按哈希高位前缀稳定排序（同词相邻），组内合并重复词并建开放寻址表
    radix_sort_by_hash(&mut hashes);
    let t_sort = t_all.elapsed();
    let mut cap = 1024usize;
    while cap < hashes.len() * 3 / 2 {
        cap <<= 1;
    }
    let mut table: Vec<u32> = vec![0u32; cap];
    let mask = cap - 1;
    let mut uniq = 0usize;
    let mut i = 0usize;
    let n = hashes.len();
    // 同词哈希相同，必落在同一 24 位前缀组内；不同前缀之间不会同词
    const PREFIX_SHIFT: u32 = 40;
    while i < n {
        let prefix = hashes[i] >> PREFIX_SHIFT;
        let mut j = i + 1;
        while j < n && (hashes[j] >> PREFIX_SHIFT) == prefix {
            j += 1;
        }
        for k in i..j {
            let idx = (hashes[k] & 0xffff_ffff) as usize;
            let rep: Option<usize> = if k > i {
                let e = &entries[idx];
                let wb = part_slice(&arenas, e.w_off, e.w_len as usize);
                (i..k).find_map(|kk| {
                    let pi = (hashes[kk] & 0xffff_ffff) as usize;
                    let pe = &entries[pi];
                    (pe.w_len == e.w_len
                        && part_slice(&arenas, pe.w_off, pe.w_len as usize) == wb)
                        .then_some(pi)
                })
            } else {
                None
            };
            if let Some(pi) = rep {
                // 重复词：权重取大；读音并入代表条目（无读音直接挂接，有则追加去重）
                let e = entries[idx];
                if e.freq > entries[pi].freq {
                    entries[pi].freq = e.freq;
                }
                if e.py_len != 0 {
                    let pe = entries[pi];
                    if pe.py_len == 0 {
                        entries[pi].py_off = e.py_off;
                        entries[pi].py_len = e.py_len;
                    } else {
                        let combined: Option<Vec<u8>> = {
                            let old = part_slice(&arenas, pe.py_off, pe.py_len as usize);
                            let new_py = part_slice(&arenas, e.py_off, e.py_len as usize);
                            if old.split(|&b| b == b',').any(|x| x == new_py) {
                                None
                            } else {
                                let mut v = Vec::with_capacity(old.len() + 1 + new_py.len());
                                v.extend_from_slice(old);
                                v.push(b',');
                                v.extend_from_slice(new_py);
                                Some(v)
                            }
                        };
                        if let Some(py) = combined {
                            let off = arenas[extra_idx as usize].len() as u32;
                            arenas[extra_idx as usize].extend_from_slice(&py);
                            entries[pi].py_off = (extra_idx << PART_SHIFT) | off;
                            entries[pi].py_len = py.len() as u16;
                        }
                    }
                }
                continue;
            }
            // 建表用完整 32 位哈希
            let h = (hashes[k] >> 32) as u32;
            let mut slot = slot_of(h, mask);
            while table[slot] != 0 {
                slot = (slot + 1) & mask;
            }
            table[slot] = idx as u32 + 1;
            uniq += 1;
        }
        i = j;
    }
    let t_group = t_all.elapsed();
    // 安全：各 arena 的词切片已通过 UTF-8 校验，读音与逗号分隔符为 ASCII，整体必为合法 UTF-8。
    let arenas: Vec<String> = arenas
        .into_iter()
        .map(|v| unsafe { String::from_utf8_unchecked(v) })
        .collect();
    if std::env::var_os("ZIME_PROF").is_some() {
        let total_ms = t_all.elapsed().as_secs_f64() * 1000.0;
        let arena_len: usize = arenas.iter().map(|s| s.len()).sum();
        crate::log(&format!(
            "correct: dict built entries={} uniq={} arena={} table={} ms={:.1} read_ms={:.1} join_ms={:.1} merge_ms={:.1} sort_ms={:.1} group_ms={:.1}",
            entries.len(),
            uniq,
            arena_len,
            table.len(),
            total_ms,
            t_read.as_secs_f64() * 1000.0,
            t_join.as_secs_f64() * 1000.0,
            t_parse.as_secs_f64() * 1000.0,
            t_sort.as_secs_f64() * 1000.0,
            t_group.as_secs_f64() * 1000.0
        ));
    }
    DictIndex {
        arenas,
        entries,
        table,
        mask,
    }
}

/// 查一个候选词的频率权重（未知词 / 未加载完成时返回 0）。
pub fn freq(word: &str) -> u32 {
    dict().freq(word)
}

/// 该词是否已被主词典（base / 8105）收录。
pub fn in_dict(word: &str) -> bool {
    dict().find(word).is_some()
}

/// 汉字判定：CJK 统一表意文字所有区块（含扩展 A–I 与兼容表意文字）。
/// 宿主所有「是不是汉字」的地方统一走这里，避免漏掉基本区以外的生僻字
/// （8105 字表里有 287 个扩展区字，如 㞎 / 𰻝 / 𤭢 / 𩽾）。
pub fn is_han_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2EBEF
            | 0x2EBF0..=0x2EE5F
            | 0x2F800..=0x2FA1F
            | 0x30000..=0x323AF
    )
}

/// 音节别名归一：输入里的 `lue` / `nue` 视作词库规范拼写 `lve` / `nve`
/// （与引擎输入别名、rime 的 `derive/^([nl])ve$/$1ue/` 一致）。
/// 词典读音表按规范拼写建键，查表与读音比较前都要先归一。
pub fn canonical_syllable(s: &str) -> &str {
    match s {
        "lue" => "lve",
        "nue" => "nve",
        _ => s,
    }
}

/// 整串拼写的音节别名归一：能切成合法音节时逐音节替换，切不动时原样返回。
pub fn canonical_spelling(s: &str) -> String {
    match split_syllables(s) {
        Some(syls) => syls.iter().map(|x| canonical_syllable(x)).collect(),
        None => s.to_string(),
    }
}

/// 按读音（无声调拼音音节）查常用单字：按词典词频降序，最多返回 `limit` 个。
/// 长句输入时用来给候选栏补充「每个音节对应的常用字」，解决长串拼音里翻不到某个字的问题。
pub fn syllable_chars(syl: &str, limit: usize) -> Vec<String> {
    syllable_chars_slice(syl, limit).to_vec()
}

/// 同上，但直接返回常驻表切片（零拷贝）；热路径遍历常用字时用它避免每次构造 Vec。
pub fn syllable_chars_slice(syl: &str, limit: usize) -> &'static [String] {
    if limit == 0 {
        return &[];
    }
    match char_index().get(canonical_syllable(syl)) {
        Some(v) => {
            let n = v.len().min(limit);
            &v[..n]
        }
        None => &[],
    }
}

/// 该单字是否读作该音节（按主词典单字读音表）。
/// 用于把候选词里出现过的字归到对应音节的补充字表，保证刚在词里看到的字能以单字选到。
pub fn syllable_has_char(syl: &str, ch: &str) -> bool {
    char_index()
        .get(canonical_syllable(syl))
        .map(|v| v.iter().any(|c| c == ch))
        .unwrap_or(false)
}

/// 单字读音表是否已加载（词典目录已设置且读到字表）。
pub fn syllable_index_ready() -> bool {
    !char_index().is_empty()
}

/// 音节 → 常用单字表（按词频降序）。首次使用时从主词典一次性建好。
static CHAR_INDEX: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();

fn char_index() -> &'static HashMap<String, Vec<String>> {
    CHAR_INDEX.get_or_init(|| {
        let t_all = std::time::Instant::now();
        let d = dict();
        let mut tmp: HashMap<String, Vec<(u32, &str)>> = HashMap::new();
        for e in &d.entries {
            // 汉字单字 UTF-8 长度为 3（基本区等）或 4（扩展区）；直接跳过其余（纯拼音词）
            if e.w_len != 3 && e.w_len != 4 {
                continue;
            }
            let w = d.word_of(e);
            let mut cs = w.chars();
            let Some(c) = cs.next() else { continue };
            if cs.next().is_some() || !is_han_char(c) || e.py_len == 0 {
                continue;
            }
            for p in d.pinyin_of(e).split(',') {
                if !is_syllable(p) {
                    continue;
                }
                tmp.entry(canonical_syllable(p).to_string())
                    .or_default()
                    .push((e.freq, w));
            }
        }
        let out: HashMap<String, Vec<String>> = tmp
            .into_iter()
            .map(|(k, mut v)| {
                v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
                v.dedup_by(|a, b| a.1 == b.1);
                (k, v.into_iter().map(|x| x.1.to_string()).collect())
            })
            .collect();
        if std::env::var_os("ZIME_PROF").is_some() {
            crate::log(&format!(
                "correct: char_index built syls={} ms={:.1}",
                out.len(),
                t_all.elapsed().as_secs_f64() * 1000.0
            ));
        }
        out
    })
}

/// 候选词的读音是否与当前拼写一致：`Some(true)` 一致，`Some(false)` 不一致（引擎的
/// 模糊音/邻键纠错候选），`None` 未知（词典查不到该词或该词读音不可用）。
/// 只在全拼方案调用；拼写会先去掉撇号等非字母数字字符再与词典读音比较。
pub fn pinyin_matches(word: &str, spelling: &str) -> Option<bool> {
    let pinyin = dict().pinyin(word)?;
    // 热路径通常已经是纯小写字母数字的拼写：零分配直接比较；
    // 只有含大写/分隔符（需要清洗）或 lue/nue 别名（需要按音节归一）时才构造规范形。
    if !spelling.is_empty()
        && spelling.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        if spelling.contains("lue") || spelling.contains("nue") {
            let want = canonical_spelling(spelling);
            return Some(pinyin.split(',').any(|p| p == want));
        }
        return Some(pinyin.split(',').any(|p| p == spelling));
    }
    let want: String = spelling
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if want.is_empty() {
        return None;
    }
    let want = canonical_spelling(&want);
    Some(pinyin.split(',').any(|p| p == want))
}

/// 词的逐字读音能否对上拼写：拼写切成与字数相同的合法音节，且每个字都能读作对应音节
/// （多音字任取其一；允许拼写有多种音节切分，任一逐字对得上即算匹配）。
/// 用于自造词（词典查不到整词读音，如「今天天气很好」）的学习校验：拼写与读音对不上
/// （如把「给握」记在 `ggeiwo` 下、「我西望」记在 `woxiwwang` 下）的词不应被收录或注入。
/// 词表未就绪（加载失败/测试环境）时无法校验，返回 true 放行，不阻塞正常学习。
pub fn chars_match_spelling(word: &str, spelling: &str) -> bool {
    if !syllable_index_ready() {
        return true;
    }
    let chars: Vec<char> = word.chars().collect();
    if chars.is_empty() || !chars.iter().all(|&c| is_han_char(c)) {
        return false;
    }
    let cleaned: String = spelling
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if cleaned.is_empty() || !cleaned.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    let b = cleaned.as_bytes();
    // 逐字回溯：第 ci 个字配第 ci 个音节（切分歧义如 fangan = fang+an / fan+gan 全试）。
    fn dfs(b: &[u8], i: usize, chars: &[char], ci: usize) -> bool {
        if ci == chars.len() {
            return i == b.len();
        }
        let left = b.len() - i;
        let remain = chars.len() - ci;
        if left < remain || left > remain * 6 {
            return false;
        }
        let mut j = b.len().min(i + 6);
        while j > i {
            if let Ok(syl) = std::str::from_utf8(&b[i..j]) {
                if is_syllable(syl) && syllable_has_char(syl, &chars[ci].to_string()) {
                    if dfs(b, j, chars, ci + 1) {
                        return true;
                    }
                }
            }
            j -= 1;
        }
        false
    }
    dfs(b, 0, &chars, 0)
}

/// 尾音补全前缀命中：候选词某个读音以当前拼写为真前缀（用户少打末尾一个字母，
/// 如 `zhonggu`→`中国`、`jintia`→`今天`）。词典查不到读音返回 None。
/// 用于让引擎的尾音补全词与精确匹配词同层，不被宿主当作模糊/邻键纠错降级。
pub fn pinyin_has_prefix_match(word: &str, spelling: &str) -> Option<bool> {
    let pinyin = dict().pinyin(word)?;
    Some(pinyin_list_has_prefix(&pinyin, spelling))
}

/// 纯判定：逗号分隔的多读音串中是否存在一个以拼写为真前缀的读音。
fn pinyin_list_has_prefix(pinyin: &str, spelling: &str) -> bool {
    let want: String = if !spelling.is_empty()
        && spelling
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        if spelling.contains("lue") || spelling.contains("nue") {
            canonical_spelling(spelling)
        } else {
            spelling.to_string()
        }
    } else {
        let cleaned: String = spelling
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if cleaned.is_empty() {
            return false;
        }
        canonical_spelling(&cleaned)
    };
    pinyin.split(',').any(|p| {
        let py = if p.contains("lue") || p.contains("nue") {
            canonical_spelling(p)
        } else {
            p.to_string()
        };
        py.len() > want.len() && py.starts_with(&want)
    })
}

/// 宿主方案 id 对应的双拼编码类型（全拼 / 未知返回 None）。
pub fn double_pinyin_kind(schema: &str) -> Option<engine_core::CodecKind> {
    use engine_core::CodecKind;
    match schema {
        "double_pinyin" => Some(CodecKind::DoublePinyinZiran),
        "double_pinyin_mspy" => Some(CodecKind::DoublePinyinMs),
        "double_pinyin_flypy" => Some(CodecKind::DoublePinyinXiaohe),
        _ => None,
    }
}

/// 双拼键串解码为规范音节路径（每键两字符一音节；`lo` 一码多音节时给出多条路径）。
/// 非双拼方案、未完成键串（奇数键）或键位表不存在的码返回空。
pub fn dp_syllable_paths(schema: &str, spelling: &str) -> Vec<Vec<String>> {
    let Some(kind) = double_pinyin_kind(schema) else {
        return Vec::new();
    };
    if spelling.is_empty()
        || !spelling
            .bytes()
            .all(|b| b.is_ascii_alphabetic() || b == b'\'' || b == b';')
    {
        return Vec::new();
    }
    let mut out: Vec<Vec<String>> = Vec::new();
    for p in engine_core::pinyin::codec::decode(spelling, kind, 8) {
        let mut syls = Vec::with_capacity(p.ids.len());
        let mut ok = true;
        for id in p.ids {
            match engine_core::syllable_str(id) {
                Some(s) => syls.push(s.to_string()),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && !syls.is_empty() && !out.contains(&syls) {
            out.push(syls);
            if out.len() >= 8 {
                break;
            }
        }
    }
    out
}

/// 双拼键串解码出的首条规范音节路径（音节是静态音节表的 `&'static str`，不分配字符串）。
/// 与 `dp_syllable_paths().into_iter().next()` 同口径：按路径顺序取首条每个音节 id 都能
/// 映射到静态音节表且非空的路径（单条路径有未知 id 时跳过它，和 `dp_syllable_paths` 一致）。
pub fn dp_first_syllables(schema: &str, spelling: &str) -> Option<Vec<&'static str>> {
    let kind = double_pinyin_kind(schema)?;
    if spelling.is_empty()
        || !spelling
            .bytes()
            .all(|b| b.is_ascii_alphabetic() || b == b'\'' || b == b';')
    {
        return None;
    }
    engine_core::pinyin::codec::decode(spelling, kind, 8)
        .into_iter()
        .find_map(|p| {
            let mut syls = Vec::with_capacity(p.ids.len());
            for id in p.ids {
                syls.push(engine_core::syllable_str(id)?);
            }
            if syls.is_empty() {
                None
            } else {
                Some(syls)
            }
        })
}

/// 纯判定：候选词读音串（逗号分隔多读音）是否与任一规范拼音串一致。
/// `lue/nue` 别名按规范音节归一后再比；不依赖词典，便于单测。
pub fn pinyin_matches_spellings(pinyin: &str, spellings: &[String]) -> bool {
    pinyin.split(',').any(|p| {
        spellings.iter().any(|s| p == s)
            || {
                let c = canonical_spelling(p);
                spellings.iter().any(|s| s == c.as_str())
            }
    })
}

/// 候选词读音是否与任一规范拼音串一致（双拼键串解码后的精确匹配用）。
pub fn pinyin_matches_any(word: &str, spellings: &[String]) -> Option<bool> {
    let pinyin = dict().pinyin(word)?;
    Some(pinyin_matches_spellings(pinyin, spellings))
}

/// 模糊音折叠器：把词典读音与输入拼写按当前模糊规则归一到同一「规范形」再比较，
/// 使模糊音开启时各变体（如 mingming / minmin）互相视为精确匹配，排序不再被精确匹配差异打散。
/// 规则必须与旧宿主适配层的模糊代码一一对应（`zh=z`/`zcs`/`nl`/`fh`/`ng` 等）。
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FuzzyFold {
    zh_z: bool,
    ch_c: bool,
    sh_s: bool,
    n_l: bool,
    f_h: bool,
    an_ang: bool,
    en_eng: bool,
    in_ing: bool,
}

impl FuzzyFold {
    /// 从配置里的逗号分隔模糊音代码构造折叠器（空串 / 未知代码 → 恒等折叠）。
    pub fn from_csv(csv: &str) -> Self {
        let csv = csv.trim();
        if csv.is_empty() {
            return Self::default();
        }
        let codes: Vec<&str> = csv.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        if codes.is_empty() {
            return Self::default();
        }
        let has = |xs: &[&str]| codes.iter().any(|c| xs.contains(c));
        FuzzyFold {
            zh_z: has(&["zh=z", "zh-z", "z-zh", "zcs"]),
            ch_c: has(&["ch=c", "ch-c", "c-ch", "zcs"]),
            sh_s: has(&["sh=s", "sh-s", "s-sh", "zcs"]),
            n_l: has(&["n=l", "n-l", "l-n", "nl"]),
            f_h: has(&["f=h", "f-h", "h-f", "fh"]),
            an_ang: has(&["an=ang", "an-ang", "ang-an", "ng"]),
            en_eng: has(&["en=eng", "en-eng", "eng-en", "ng"]),
            in_ing: has(&["in=ing", "in-ing", "ing-in", "ng"]),
        }
    }

    /// 没有任何模糊规则生效（等于原精确比较）。
    pub fn is_inert(&self) -> bool {
        !(self.zh_z || self.ch_c || self.sh_s || self.n_l || self.f_h || self.an_ang || self.en_eng || self.in_ing)
    }

    /// 归一单个音节：声母（zh→z、ch→c、sh→s、n→l、f→h）与韵尾（ang→an、eng→en、ing→in）。
    fn fold_syl(&self, syl: &str) -> String {
        let mut s = canonical_syllable(syl).to_string();
        if self.in_ing && s.ends_with("ing") {
            s.truncate(s.len() - 1);
        } else if self.en_eng && s.ends_with("eng") {
            s.truncate(s.len() - 1);
        } else if self.an_ang && s.ends_with("ang") {
            s.truncate(s.len() - 1);
        }
        if self.zh_z && s.starts_with("zh") {
            s.remove(1);
        } else if self.ch_c && s.starts_with("ch") {
            s.remove(1);
        } else if self.sh_s && s.starts_with("sh") {
            s.remove(1);
        } else if self.n_l && s.starts_with('n') && !s.starts_with("ng") {
            s.replace_range(0..1, "l");
        } else if self.f_h && s.starts_with('f') {
            s.replace_range(0..1, "h");
        }
        s
    }

    /// 把（无空格）拼音串归一到规范形：小数音节切分，切不动就原样返回（英文等非拼音不参与折叠）。
    pub fn fold_spelling(&self, spelling: &str) -> String {
        let cleaned: String = spelling
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if self.is_inert() {
            return cleaned;
        }
        match split_syllables(&cleaned) {
            Some(syls) => syls.iter().map(|s| self.fold_syl(s)).collect(),
            None => cleaned,
        }
    }

    /// 归一词典读音串（无空格，可能是多音字逗号分隔的多个读音之一）。
    fn fold_pinyin(&self, py: &str) -> String {
        if self.is_inert() {
            return py.to_string();
        }
        match split_syllables(py) {
            Some(syls) => syls.iter().map(|s| self.fold_syl(s)).collect(),
            None => py.to_string(),
        }
    }

    /// 候选词读音是否与（已折叠的）拼写匹配：`Some(true)` 一致，`Some(false)` 不一致，`None` 未知。
    pub fn matches_folded(&self, word: &str, folded_want: &str) -> Option<bool> {
        let pinyin = dict().pinyin(word)?;
        if folded_want.is_empty() {
            return None;
        }
        Some(pinyin.split(',').any(|p| self.fold_pinyin(p) == folded_want))
    }

    /// 尾音补全在模糊音口径下命中：折叠后读音以折叠后拼写为真前缀。
    pub fn has_prefix_match_folded(&self, word: &str, folded_want: &str) -> Option<bool> {
        let pinyin = dict().pinyin(word)?;
        if folded_want.is_empty() {
            return None;
        }
        Some(pinyin.split(',').any(|p| {
            let f = self.fold_pinyin(p);
            f.len() > folded_want.len() && f.starts_with(folded_want)
        }))
    }
}

/// 纯判定：给定候选词读音串（逗号分隔多读音）与输入拼写，是否属于模糊音命中
/// （精确读音与拼写不一致，但按模糊规则折叠后一致）。不依赖词典，便于单测。
#[allow(dead_code)]
pub fn fuzzy_hit_with_pinyin(pinyin: &str, spelling: &str, fuzzy: &FuzzyFold) -> bool {
    if fuzzy.is_inert() || pinyin.is_empty() || spelling.is_empty() {
        return false;
    }
    let folded_want = fuzzy.fold_spelling(spelling);
    pinyin
        .split(',')
        .any(|p| p != spelling && fuzzy.fold_pinyin(p) == folded_want)
}

thread_local! {
    /// 音节切分复用缓冲：(dp, prev, 区间输出)。
    /// 键路径每次按键都要切分拼写，复用后不再每键分配三个临时 Vec。
    static SPLIT_SCRATCH: std::cell::RefCell<(Vec<usize>, Vec<usize>, Vec<(u32, u32)>)> =
        const { std::cell::RefCell::new((Vec::new(), Vec::new(), Vec::new())) };
}

/// 切分核心：最少音节数 DP + 回溯，把各音节的字节区间 `[start, end)` 按序写入 `out`
/// （先清空）。输入非纯小写字母或切不动返回 false。`dp`/`prev` 由调用方复用。
fn split_core(
    s: &str,
    dp: &mut Vec<usize>,
    prev: &mut Vec<usize>,
    out: &mut Vec<(u32, u32)>,
) -> bool {
    out.clear();
    let b = s.as_bytes();
    if b.is_empty() || !b.iter().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    let n = b.len();
    dp.clear();
    dp.resize(n + 1, usize::MAX);
    prev.clear();
    prev.resize(n + 1, 0);
    dp[0] = 0;
    for j in 1..=n {
        let lo = j.saturating_sub(6);
        for i in lo..j {
            if dp[i] == usize::MAX {
                continue;
            }
            let slice = &s[i..j];
            if is_syllable(slice) && dp[i] + 1 < dp[j] {
                dp[j] = dp[i] + 1;
                prev[j] = i;
            }
        }
    }
    if dp[n] == usize::MAX {
        return false;
    }
    // 回溯得到逆序区间，再原地反转成正序（每项 `(start, end)` 自身方向不变）。
    let mut j = n;
    while j > 0 {
        let i = prev[j];
        out.push((i as u32, j as u32));
        j = i;
    }
    out.reverse();
    true
}

/// 以字节区间形式切分（复用线程局部缓冲，零分配）：`f` 收到按序的音节区间。
/// 不可切分（空串/非小写字母/切不动）返回 None。闭包内不得再重入切分（重入时退回局部缓冲）。
pub fn with_split_ranges<R>(s: &str, f: impl FnOnce(&[(u32, u32)]) -> R) -> Option<R> {
    SPLIT_SCRATCH.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            let (dp, prev, ranges) = &mut *guard;
            if !split_core(s, dp, prev, ranges) {
                return None;
            }
            Some(f(ranges))
        } else {
            // 极少数重入场景（闭包内再次切分）：退回局部缓冲，行为不变。
            let (mut dp, mut prev, mut ranges) = (Vec::new(), Vec::new(), Vec::new());
            if !split_core(s, &mut dp, &mut prev, &mut ranges) {
                return None;
            }
            Some(f(&ranges))
        }
    })
}

/// 把无空格拼写切成最少个数的合法音节（DP 回溯）；切不动返回 None。
pub fn split_syllables(s: &str) -> Option<Vec<&str>> {
    with_split_ranges(s, |ranges| {
        ranges
            .iter()
            .map(|&(a, b)| &s[a as usize..b as usize])
            .collect()
    })
}

/// 标准汉语拼音音节表（无声调、ü 写作 v 的拼写亦接受）。
const SYLLABLES: &[&str] = &[
    "a", "ai", "an", "ang", "ao",
    "ba", "bai", "ban", "bang", "bao", "bei", "ben", "beng", "bi", "bian", "biao", "bie",
    "bin", "bing", "bo", "bu",
    "ca", "cai", "can", "cang", "cao", "ce", "cen", "ceng", "cha", "chai", "chan", "chang",
    "chao", "che", "chen", "cheng", "chi", "chong", "chou", "chu", "chua", "chuai", "chuan",
    "chuang", "chui", "chun", "chuo", "ci", "cong", "cou", "cu", "cuan", "cui", "cun", "cuo",
    "da", "dai", "dan", "dang", "dao", "de", "dei", "den", "deng", "di", "dia", "dian", "diao",
    "die", "ding", "diu", "dong", "dou", "du", "duan", "dui", "dun", "duo",
    "e", "ei", "en", "eng", "er",
    "fa", "fan", "fang", "fei", "fen", "feng", "fo", "fou", "fu",
    "ga", "gai", "gan", "gang", "gao", "ge", "gei", "gen", "geng", "gong", "gou", "gu", "gua",
    "guai", "guan", "guang", "gui", "gun", "guo",
    "ha", "hai", "han", "hang", "hao", "he", "hei", "hen", "heng", "hong", "hou", "hu", "hua",
    "huai", "huan", "huang", "hui", "hun", "huo",
    "ji", "jia", "jian", "jiang", "jiao", "jie", "jin", "jing", "jiong", "jiu", "ju", "juan",
    "jue", "jun",
    "ka", "kai", "kan", "kang", "kao", "ke", "kei", "ken", "keng", "kong", "kou", "ku", "kua",
    "kuai", "kuan", "kuang", "kui", "kun", "kuo",
    "la", "lai", "lan", "lang", "lao", "le", "lei", "leng", "li", "lia", "lian", "liang", "liao",
    "lie", "lin", "ling", "liu", "long", "lou", "lu", "luan", "lue", "lun", "luo", "lv", "lve",
    "ma", "mai", "man", "mang", "mao", "me", "mei", "men", "meng", "mi", "mian", "miao", "mie",
    "min", "ming", "miu", "mo", "mou", "mu",
    "na", "nai", "nan", "nang", "nao", "ne", "nei", "nen", "neng", "ni", "nian", "niang", "niao",
    "nie", "nin", "ning", "niu", "nong", "nou", "nu", "nuan", "nue", "nuo", "nv", "nve",
    "o", "ou",
    "pa", "pai", "pan", "pang", "pao", "pei", "pen", "peng", "pi", "pian", "piao", "pie", "pin",
    "ping", "po", "pou", "pu",
    "qi", "qia", "qian", "qiang", "qiao", "qie", "qin", "qing", "qiong", "qiu", "qu", "quan",
    "que", "qun",
    "ran", "rang", "rao", "re", "ren", "reng", "ri", "rong", "rou", "ru", "rua", "ruan", "rui",
    "run", "ruo",
    "sa", "sai", "san", "sang", "sao", "se", "sen", "seng", "sha", "shai", "shan", "shang",
    "shao", "she", "shei", "shen", "sheng", "shi", "shou", "shu", "shua", "shuai", "shuan",
    "shuang", "shui", "shun", "shuo", "si", "song", "sou", "su", "suan", "sui", "sun", "suo",
    "ta", "tai", "tan", "tang", "tao", "te", "teng", "ti", "tian", "tiao", "tie", "ting", "tong",
    "tou", "tu", "tuan", "tui", "tun", "tuo",
    "wa", "wai", "wan", "wang", "wei", "wen", "weng", "wo", "wu",
    "xi", "xia", "xian", "xiang", "xiao", "xie", "xin", "xing", "xiong", "xiu", "xu", "xuan",
    "xue", "xun",
    "ya", "yan", "yang", "yao", "ye", "yi", "yin", "ying", "yo", "yong", "you", "yu", "yuan",
    "yue", "yun",
    "za", "zai", "zan", "zang", "zao", "ze", "zei", "zen", "zeng", "zha", "zhai", "zhan",
    "zhang", "zhao", "zhe", "zhei", "zhen", "zheng", "zhi", "zhong", "zhou", "zhu", "zhua",
    "zhuai", "zhuan", "zhuang", "zhui", "zhun", "zhuo", "zi", "zong", "zou", "zu", "zuan", "zui",
    "zun", "zuo",
];

fn is_syllable(s: &str) -> bool {
    SYLLABLES.binary_search(&s).is_ok()
}

/// 是否为某个规范音节的（真或完整）前缀，供未完成末尾音节兜底判断。
fn is_syllable_prefix(s: &str) -> bool {
    if s.is_empty() || s.len() > 6 {
        return false;
    }
    let idx = SYLLABLES.partition_point(|x| *x < s);
    SYLLABLES.get(idx).map_or(false, |x| x.starts_with(s))
}

/// 排序用音节数：允许末尾音节是某个规范音节的真前缀（少打了最后一个字母，
/// 如 `jintia` 本意「今天」= jin+tian，若要求完整音节会按 jin+ti+a 误算成 3 音节，
/// 把补全词压到超长组合短语之后）；其余部分仍按完整音节最少切分。
pub fn syllable_count_for_rank(s: &str) -> usize {
    let b = s.as_bytes();
    let n = b.len();
    if n > 0 && b.iter().all(|c| c.is_ascii_lowercase()) {
        let mut dp = vec![usize::MAX; n + 1];
        dp[0] = 0;
        for i in 0..n {
            if dp[i] == usize::MAX {
                continue;
            }
            let max = (i + 6).min(n);
            for j in (i + 1..=max).rev() {
                let Ok(slice) = std::str::from_utf8(&b[i..j]) else {
                    continue;
                };
                if is_syllable(slice) || (j == n && is_syllable_prefix(slice)) {
                    if dp[i] + 1 < dp[j] {
                        dp[j] = dp[i] + 1;
                    }
                }
            }
        }
        if dp[n] != usize::MAX {
            return dp[n];
        }
    }
    syllable_count(s)
}


/// 输入串是否可能是（完整的或正在输入的）拼音前缀：整串能按合法音节切分，最后一段可以是音节前缀。
/// 用于区分纯英文输入（okr/pdf/wifi/hello/chrome 等）与半截拼音（zhongg/bu 等）；
/// `bug` 同时是 `buguo` 的前缀，按拼音前缀处理，避免打断中文输入。
pub fn is_pinyin_prefix(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if !s.bytes().all(|b| b.is_ascii_lowercase() || b == 0x27) {
        return false;
    }
    for seg in s.split('\'') {
        if seg.is_empty() {
            continue;
        }
        let b = seg.as_bytes();
        let n = b.len();
        let mut dp = vec![false; n + 1];
        dp[0] = true;
        for i in 0..n {
            if !dp[i] {
                continue;
            }
            let max = (i + 6).min(n);
            for j in (i + 1..=max).rev() {
                let Ok(slice) = std::str::from_utf8(&b[i..j]) else { continue };
                if j == n {
                    if is_syllable(slice) || is_syllable_prefix(slice) {
                        dp[n] = true;
                    }
                } else if is_syllable(slice) {
                    dp[j] = true;
                }
            }
        }
        if !dp[n] {
            return false;
        }
    }
    true
}

/// 把拼写切成合法音节，返回最少音节个数（DP，按音节表可完全切分时）。
/// 音节边界有歧义时取最少音节数的切分：如 `baoxiangongsi` 是 bao+xian+gong+si（4 音），
/// 不能按最长匹配切成 bao+xiang+o+n+g+si（× 多出 2 个音）；`xian` 仍算 1 个音。
/// 整串不能完全切成合法音节时退回逐字符最长匹配计数（仍用于单/多音节判断）。
pub fn syllable_count(s: &str) -> usize {
    let b = s.as_bytes();
    let n = b.len();
    if n > 0 && b.iter().all(|c| c.is_ascii_lowercase()) {
        let mut dp = vec![usize::MAX; n + 1];
        dp[n] = 0;
        for i in (0..n).rev() {
            let max = (i + 6).min(n);
            for j in (i + 1..=max).rev() {
                if let Ok(slice) = std::str::from_utf8(&b[i..j]) {
                    if is_syllable(slice) && dp[j] != usize::MAX {
                        let v = dp[j] + 1;
                        if v < dp[i] {
                            dp[i] = v;
                        }
                    }
                }
            }
        }
        if dp[0] != usize::MAX {
            return dp[0];
        }
    }
    let mut i = 0usize;
    let mut count = 0usize;
    while i < n {
        let mut step = 1usize;
        let max = (i + 6).min(n);
        for j in (i + 1..=max).rev() {
            if let Ok(slice) = std::str::from_utf8(&b[i..j]) {
                if is_syllable(slice) {
                    step = j - i;
                    break;
                }
            }
        }
        i += step;
        count += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllables_sorted() {
        for w in SYLLABLES.windows(2) {
            assert!(w[0] < w[1], "音节表未排序: {} >= {}", w[0], w[1]);
        }
    }

    #[test]
    fn syllable_count_for_rank_allows_partial_tail() {
        assert_eq!(syllable_count_for_rank("jintia"), 2);
        assert_eq!(syllable_count_for_rank("meiyo"), 2);
        assert_eq!(syllable_count_for_rank("pengyo"), 2);
        assert_eq!(syllable_count_for_rank("zhonggu"), 2);
        assert_eq!(syllable_count_for_rank("dianhu"), 2);
        assert_eq!(syllable_count_for_rank("xian"), 1);
        assert_eq!(syllable_count_for_rank("anniu"), 2);
        assert_eq!(syllable_count_for_rank("baoxiangongsi"), 4);
    }

    #[test]
    fn pinyin_list_prefix_match_is_strictly_longer() {
        assert!(pinyin_list_has_prefix("zhongguo,zhonggu", "zhonggu"));
        assert!(!pinyin_list_has_prefix("zhonggu", "zhonggu"));
        assert!(pinyin_list_has_prefix("zhihui", "zhihu"));
        assert!(pinyin_list_has_prefix("jintian", "jintia"));
        assert!(pinyin_list_has_prefix("dianhua", "dianhu"));
        assert!(pinyin_list_has_prefix("nihao", "niha"));
        assert!(!pinyin_list_has_prefix("moshi", "mushi"));
        assert!(!pinyin_list_has_prefix("zhongguo", ""));
    }

    #[test]
    fn syllable_counts() {
        assert_eq!(syllable_count("shi"), 1);
        assert_eq!(syllable_count("xian"), 1);
        assert_eq!(syllable_count("anniu"), 2);
        assert_eq!(syllable_count("zhuangtai"), 2);
    }

    #[test]
    fn syllable_boundary_ambiguity() {
        // 最长匹配会把 xian+gong 的 g 吃成 xiang，多算出 2 个音；DP 取最少音节切分
        assert_eq!(syllable_count("baoxiangongsi"), 4);
        assert_eq!(syllable_count("youxianzerengongsi"), 6);
        assert_eq!(syllable_count("youxiangongsi"), 4);
        assert_eq!(syllable_count("gufenyouxiangongsi"), 6);
        assert_eq!(syllable_count("xianzai"), 2);
        assert_eq!(syllable_count("fangan"), 2);
        // 非法拼写仍能给出非零计数
        assert!(syllable_count("nihk") >= 1);
    }

    #[test]
    fn fuzzy_hit_with_pinyin_marks_only_real_fuzzy_matches() {
        let zh_z = FuzzyFold::from_csv("zh=z");
        assert!(fuzzy_hit_with_pinyin("zhi", "zi", &zh_z));
        assert!(!fuzzy_hit_with_pinyin("zhi", "zhi", &zh_z));
        assert!(!fuzzy_hit_with_pinyin("zhi", "zi", &FuzzyFold::from_csv("")));
        assert!(!fuzzy_hit_with_pinyin("", "zi", &zh_z));
        assert!(!fuzzy_hit_with_pinyin("zhi", "", &zh_z));
        let all = FuzzyFold::from_csv("zh=z,ch=c,sh=s,n=l,f=h,an=ang,en=eng,in=ing");
        assert!(fuzzy_hit_with_pinyin("zhongguo", "zongguo", &all));
        assert!(!fuzzy_hit_with_pinyin("zhongguo", "zhongguo", &all));
    }

    #[test]
    fn fuzzy_fold_equivalence() {
        // 空规则：恒等
        let off = FuzzyFold::from_csv("");
        assert!(off.is_inert());
        assert_eq!(off.fold_spelling("mingming"), "mingming");

        // 仅开 in=ing：mingming 与 minmin 折成同一个规范形
        let ng = FuzzyFold::from_csv("in=ing");
        assert!(!ng.is_inert());
        assert_eq!(ng.fold_spelling("mingming"), "minmin");
        assert_eq!(ng.fold_spelling("minmin"), "minmin");
        assert_eq!(ng.fold_spelling("jin"), "jin");
        assert_eq!(ng.fold_spelling("jing"), "jin");

        // 全开（设置界面「对称档」）：各变体折成同一形式
        let all = FuzzyFold::from_csv("zh=z,ch=c,sh=s,n=l,f=h,an=ang,en=eng,in=ing");
        assert_eq!(all.fold_spelling("zhuangtai"), all.fold_spelling("zuangtai"));
        assert_eq!(all.fold_spelling("nengliang"), all.fold_spelling("lengliang"));
        assert_eq!(all.fold_spelling("zhongguo"), "zongguo");
        assert_eq!(all.fold_spelling("shurufa"), "suruha");
        assert_eq!(all.fold_spelling("chumen"), "cumen");
        assert_eq!(all.fold_spelling("fenghuang"), "henhuan");

        // 旧版整档代码也要生效
        let old = FuzzyFold::from_csv("zcs,nl,fh,ng");
        assert!(!old.is_inert());
        assert_eq!(old.fold_spelling("zhongguo"), "zongguo");
        assert_eq!(old.fold_spelling("mingming"), "minmin");
        assert_eq!(old.fold_spelling("nengliang"), "lenlian");
    }

    #[test]
    fn split_syllables_dp() {
        assert_eq!(split_syllables("mingming"), Some(vec!["ming", "ming"]));
        assert_eq!(split_syllables("zhuangtai"), Some(vec!["zhuang", "tai"]));
        assert_eq!(split_syllables("baoxiangongsi"), Some(vec!["bao", "xian", "gong", "si"]));
        assert_eq!(split_syllables("zzz"), None);
    }

    #[test]
    fn chars_match_spelling_checks_each_syllable() {
        // 词表未加载（纯规则单测环境）时放行；真实词典环境由 regress/运行时用例覆盖正反例。
        if !syllable_index_ready() {
            return;
        }
        // 逐字读音对得上：多字多音、多音字、切分歧义
        assert!(chars_match_spelling("给你", "geini"));
        assert!(chars_match_spelling("今天天气很好", "jintiantianqihenhao"));
        assert!(chars_match_spelling("方案", "fangan"));
        // 拼写与读音不一致 / 拆不成音节 / 字数与音节数不等
        assert!(!chars_match_spelling("给握", "ggeiwo"));
        assert!(!chars_match_spelling("我西望", "woxiwwang"));
        assert!(!chars_match_spelling("问提", "wentri"));
        assert!(!chars_match_spelling("你好", "nihaoa"));
        assert!(!chars_match_spelling("你好", "nihao"));
        assert!(!chars_match_spelling("", "nihao"));
        assert!(!chars_match_spelling("给握", ""));
        assert!(!chars_match_spelling("给握", "geiwo"));
        assert!(!chars_match_spelling("あ", "a"));
    }

    #[test]
    fn han_char_covers_extensions() {
        // 基本区与扩展 A/B/G（8105 字表里的生僻字）
        assert!(is_han_char('中') && is_han_char('㞎') && is_han_char('𤭢') && is_han_char('𰻝'));
        assert!(is_han_char('𩽾') && is_han_char('䅟') && is_han_char('𬭛'));
        assert!(!is_han_char('a') && !is_han_char('1') && !is_han_char('，') && !is_han_char('😀'));
    }

    #[test]
    fn double_pinyin_decode_paths() {
        // 自然码：nihk -> ni hao；uijm -> shi jian；uijx -> shi jie；vsgo -> zhong guo
        assert_eq!(
            dp_syllable_paths("double_pinyin", "nihk"),
            vec![vec!["ni".to_string(), "hao".to_string()]]
        );
        assert_eq!(
            dp_syllable_paths("double_pinyin", "uijm"),
            vec![vec!["shi".to_string(), "jian".to_string()]]
        );
        assert_eq!(
            dp_syllable_paths("double_pinyin", "uijx"),
            vec![vec!["shi".to_string(), "jie".to_string()]]
        );
        assert_eq!(
            dp_syllable_paths("double_pinyin", "vsgo"),
            vec![vec!["zhong".to_string(), "guo".to_string()]]
        );
        // 小鹤：nihc -> ni hao；uijp -> shi jie
        assert_eq!(
            dp_syllable_paths("double_pinyin_flypy", "nihc"),
            vec![vec!["ni".to_string(), "hao".to_string()]]
        );
        assert_eq!(
            dp_syllable_paths("double_pinyin_flypy", "uijp"),
            vec![vec!["shi".to_string(), "jie".to_string()]]
        );
        // 微软：uijx -> shi jie；nihk -> ni hao
        assert_eq!(
            dp_syllable_paths("double_pinyin_mspy", "uijx"),
            vec![vec!["shi".to_string(), "jie".to_string()]]
        );
        assert_eq!(
            dp_syllable_paths("double_pinyin_mspy", "nihk"),
            vec![vec!["ni".to_string(), "hao".to_string()]]
        );
        // 单音节码
        assert_eq!(
            dp_syllable_paths("double_pinyin", "ni"),
            vec![vec!["ni".to_string()]]
        );
        // 多路径：lo 解码出的每条路径都是单音节，供匹配时任一命中
        let lo = dp_syllable_paths("double_pinyin", "lo");
        assert!(!lo.is_empty());
        assert!(lo.iter().all(|p| p.len() == 1));
        // 未完成奇数键 / 非法字符 / 全拼方案 / 空串 -> 空
        assert!(dp_syllable_paths("double_pinyin", "nih").is_empty());
        assert!(dp_syllable_paths("double_pinyin", "ni1").is_empty());
        assert!(dp_syllable_paths("rime_ice", "nihk").is_empty());
        assert!(dp_syllable_paths("double_pinyin", "").is_empty());
        // 全拼 DP 对双拼键串会误切（旧实现把 nihk 当 3 音节导致 word_tier 错位）；
        // 双拼排序改用上面的解码路径，不再依赖 syllable_count。
        assert_ne!(syllable_count("nihk"), 2);
    }

    #[test]
    fn double_pinyin_pinyin_match_variants() {
        let s = |xs: &[&str]| -> Vec<String> { xs.iter().map(|x| x.to_string()).collect() };
        assert!(pinyin_matches_spellings("nihao", &s(&["nihao"])));
        // 真实多读音用逗号分隔：任一条一致即命中
        assert!(pinyin_matches_spellings("ge,ge", &s(&["ge"])));
        assert!(!pinyin_matches_spellings("ni,hao", &s(&["nihao"])));
        // lue/nue 归一：词典读音与规范音节路径互认
        assert!(pinyin_matches_spellings("lue", &s(&["lve"])));
        assert!(pinyin_matches_spellings("nuedai", &s(&["nvedai"])));
        assert!(pinyin_matches_spellings("nvedai", &s(&["nvedai"])));
        // 多路径任一命中（lo 可解 luo / lo）
        let lo: Vec<String> = dp_syllable_paths("double_pinyin", "lo")
            .into_iter()
            .map(|p| p.concat())
            .collect();
        assert!(pinyin_matches_spellings("luo", &lo));
    }

    #[test]
    fn lue_nue_input_alias() {
        // lue/nue 是 lve/nve 的输入别名：切分保持 1 音节，读音比较/查表前归一
        assert_eq!(split_syllables("lue"), Some(vec!["lue"]));
        assert_eq!(split_syllables("lueguo"), Some(vec!["lue", "guo"]));
        assert_eq!(split_syllables("nuedai"), Some(vec!["nue", "dai"]));
        assert_eq!(canonical_syllable("lue"), "lve");
        assert_eq!(canonical_syllable("nue"), "nve");
        assert_eq!(canonical_syllable("luo"), "luo");
        assert_eq!(canonical_spelling("lueguo"), "lveguo");
        assert_eq!(canonical_spelling("nuedai"), "nvedai");
        assert_eq!(canonical_spelling("hello"), "hello");
        // 模糊折叠也归一到同一规范形（lue 与 lve 等价）
        let ng = FuzzyFold::from_csv("in=ing");
        assert_eq!(ng.fold_spelling("lue"), "lve");
        assert_eq!(ng.fold_spelling("lueguo"), "lveguo");
    }

    #[test]
    fn split_ranges_match_split_syllables_and_dp_first_matches_paths() {
        // 区间切分（复用缓冲）与 split_syllables 结果一致；不可切分时同为 None
        for s in ["mingming", "zhuangtai", "baoxiangongsi", "lueguo", "a"] {
            let want = split_syllables(s).unwrap();
            let got: Vec<&str> = with_split_ranges(s, |rs| {
                rs.iter().map(|&(a, b)| &s[a as usize..b as usize]).collect()
            })
            .unwrap();
            assert_eq!(got, want, "{s}");
        }
        assert!(split_syllables("zzz").is_none());
        assert!(with_split_ranges("zzz", |_| ()).is_none());
        assert!(with_split_ranges("", |_| ()).is_none());
        // 双拼首路径（静态音节、零字符串分配）与 dp_syllable_paths 首条一致
        for (schema, code) in [
            ("double_pinyin", "nihk"),
            ("double_pinyin_mspy", "nihk"),
            ("double_pinyin_flypy", "nihc"),
            ("double_pinyin", "lo"),
        ] {
            let first = dp_first_syllables(schema, code).unwrap();
            let paths = dp_syllable_paths(schema, code);
            let want: Vec<&str> = paths[0].iter().map(|s| s.as_str()).collect();
            assert_eq!(first, want, "{schema} {code}");
        }
        assert!(dp_first_syllables("rime_ice", "nihao").is_none());
        assert!(dp_first_syllables("double_pinyin", "nih").is_none());
    }
    #[test]
    fn pinyin_prefix_filters_english_lookalikes() {
        for w in ["women", "zhong", "zhongg", "bug", "nihao", "zhongguo", "lue"] {
            assert!(super::is_pinyin_prefix(w), "应视为拼音前缀: {w}");
        }
        for w in ["okr", "pdf", "wifi", "hello", "chrome", "deepseek", "aigc", "chatgpt", ""] {
            assert!(!super::is_pinyin_prefix(w), "应视为纯英文: {w}");
        }
    }

}
