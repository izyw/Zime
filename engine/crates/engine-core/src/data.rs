//! 编译产物读取：manifest + 词典二进制（mmap，零反序列化）。
//!
//! 格式 v2（与 `engine-compiler` 的写出端一致，见 `docs/engine/design.md §6`）：
//! - 全部小端；文件头字段手动按字节读取，不依赖结构体布局。
//! - manifest v2 = v1 头部/方案表 + 尾部扩展产物表（tag u8、file、hash、size），
//!   扩展产物按 tag 登记（标点/符号/Emoji/英文/简繁等，见各功能模块常量）。
//! - 打开时只校验 magic / 版本 / 长度 / 偏移边界；完整 SHA-256 仅在
//!   `WorkspaceOptions::verify_hashes = true` 或 `engine-compiler verify` 时计算，
//!   避免冷启动触碰整份词典（冷启动预算 ≤ 10 ms）。

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use memmap2::Mmap;

use crate::types::{
    CodecKind, DataVersion, OpenError, SchemaError, SchemaId, SchemaInfo, WorkspaceOptions,
};

pub const MANIFEST_FILE: &str = "manifest.bin";
pub const MANIFEST_MAGIC: &[u8; 4] = b"ZMAN";
pub const MANIFEST_VERSION: u32 = 2;

pub const LEX_MAGIC: &[u8; 4] = b"ZLEX";
pub const LEX_VERSION: u32 = 1;

pub const LEX_HEADER_LEN: usize = 96;
pub const LEX_KEY_REC_LEN: usize = 12;
pub const LEX_ENTRY_LEN: usize = 8;
pub const LEX_WORD_REC_LEN: usize = 8;
pub const LEX_WORD_SINGLE_FLAG: u8 = 1;

/// LEX 文件头各字段偏移（字节）。
pub mod lex_offsets {
    pub const MAGIC: usize = 0;
    pub const VERSION: usize = 4;
    pub const FLAGS: usize = 8;
    pub const ENTRY_COUNT: usize = 12;
    pub const KEY_COUNT: usize = 16;
    pub const WORD_COUNT: usize = 20;
    pub const BUCKET_COUNT: usize = 24;
    pub const BUCKETS_OFF: usize = 32;
    pub const KEYS_OFF: usize = 40;
    pub const ENTRIES_OFF: usize = 48;
    pub const WORDS_OFF: usize = 56;
    pub const STR_OFF: usize = 64;
    pub const STR_LEN: usize = 72;
    pub const KEY_ARENA_OFF: usize = 80;
    pub const KEY_ARENA_LEN: usize = 88;
}

#[derive(Clone, Debug)]
pub struct LexStats {
    pub format: u32,
    pub entries: u32,
    pub keys: u32,
    pub words: u32,
    pub file_bytes: usize,
}

// ---------------------------------------------------------------------------
// SHA-256（自实现，无外部依赖；编译器写哈希、verify 与 verify_hashes 复用）
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut buf: Vec<u8> = Vec::with_capacity(data.len() + 72);
    buf.extend_from_slice(data);
    buf.push(0x80);
    while buf.len() % 64 != 56 {
        buf.push(0);
    }
    buf.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in buf.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// 字节读取小工具
// ---------------------------------------------------------------------------

#[inline]
pub(crate) fn rd_u16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(off)?, *b.get(off + 1)?]))
}
#[inline]
pub(crate) fn rd_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(off)?,
        *b.get(off + 1)?,
        *b.get(off + 2)?,
        *b.get(off + 3)?,
    ]))
}
#[inline]
pub(crate) fn rd_i32(b: &[u8], off: usize) -> Option<i32> {
    rd_u32(b, off).map(|v| v as i32)
}
#[inline]
pub(crate) fn rd_u64(b: &[u8], off: usize) -> Option<u64> {
    let mut a = [0u8; 8];
    for (i, slot) in a.iter_mut().enumerate() {
        *slot = *b.get(off + i)?;
    }
    Some(u64::from_le_bytes(a))
}

// ---------------------------------------------------------------------------
// Lex：编译后的词典文件（mmap）
// ---------------------------------------------------------------------------

pub struct Lex {
    map: Mmap,
    format: u32,
    entry_count: u32,
    key_count: u32,
    word_count: u32,
    bucket_count: u32,
    buckets_off: usize,
    keys_off: usize,
    entries_off: usize,
    words_off: usize,
    str_off: usize,
    key_arena_off: usize,
}

/// 一次精确查询的结果（借用自 Lex，零拷贝）。
pub(crate) struct Lookup<'a> {
    lex: &'a Lex,
    off: usize,
    len: u32,
}

impl<'a> Lookup<'a> {
    #[inline]
    pub(crate) fn len(&self) -> u32 {
        self.len
    }
    #[inline]
    pub(crate) fn get(&self, i: u32) -> Option<(u32, i32)> {
        if i >= self.len {
            return None;
        }
        let base = self.off + i as usize * LEX_ENTRY_LEN;
        let word_id = rd_u32(self.lex.bytes(), base)?;
        let score = rd_i32(self.lex.bytes(), base + 4)?;
        Some((word_id, score))
    }
    #[allow(dead_code)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u32, i32)> + '_ {
        (0..self.len).filter_map(move |i| self.get(i))
    }
}

impl Lex {
    fn new(map: Mmap) -> Result<Lex, OpenError> {
        let b = &map[..];
        if b.len() < LEX_HEADER_LEN {
            return Err(OpenError::BadManifest("词典文件过短".into()));
        }
        if &b[0..4] != LEX_MAGIC {
            return Err(OpenError::BadManifest("词典文件 magic 不是 ZLEX".into()));
        }
        let format = rd_u32(b, lex_offsets::VERSION).unwrap_or(0);
        if format != LEX_VERSION {
            return Err(OpenError::UnsupportedFormat {
                found: format,
                supported: LEX_VERSION,
            });
        }
        let entry_count = rd_u32(b, lex_offsets::ENTRY_COUNT).unwrap_or(0);
        let key_count = rd_u32(b, lex_offsets::KEY_COUNT).unwrap_or(0);
        let word_count = rd_u32(b, lex_offsets::WORD_COUNT).unwrap_or(0);
        let bucket_count = rd_u32(b, lex_offsets::BUCKET_COUNT).unwrap_or(0);
        let buckets_off = rd_u64(b, lex_offsets::BUCKETS_OFF).unwrap_or(u64::MAX) as usize;
        let keys_off = rd_u64(b, lex_offsets::KEYS_OFF).unwrap_or(u64::MAX) as usize;
        let entries_off = rd_u64(b, lex_offsets::ENTRIES_OFF).unwrap_or(u64::MAX) as usize;
        let words_off = rd_u64(b, lex_offsets::WORDS_OFF).unwrap_or(u64::MAX) as usize;
        let str_off = rd_u64(b, lex_offsets::STR_OFF).unwrap_or(u64::MAX) as usize;
        let str_len = rd_u64(b, lex_offsets::STR_LEN).unwrap_or(u64::MAX) as usize;
        let key_arena_off = rd_u64(b, lex_offsets::KEY_ARENA_OFF).unwrap_or(u64::MAX) as usize;
        let key_arena_len = rd_u64(b, lex_offsets::KEY_ARENA_LEN).unwrap_or(u64::MAX) as usize;
        if bucket_count == 0 || !bucket_count.is_power_of_two() {
            return Err(OpenError::BadManifest("词典桶数非法".into()));
        }
        let len = b.len();
        let checked = |off: usize, size: usize| -> bool {
            off <= len && size <= len.saturating_sub(off)
        };
        if !checked(buckets_off, bucket_count as usize * 4)
            || !checked(keys_off, key_count as usize * LEX_KEY_REC_LEN)
            || !checked(entries_off, entry_count as usize * LEX_ENTRY_LEN)
            || !checked(words_off, word_count as usize * LEX_WORD_REC_LEN)
            || !checked(str_off, str_len)
            || !checked(key_arena_off, key_arena_len)
        {
            return Err(OpenError::BadManifest("词典段偏移越界".into()));
        }
        Ok(Lex {
            map,
            format,
            entry_count,
            key_count,
            word_count,
            bucket_count,
            buckets_off,
            keys_off,
            entries_off,
            words_off,
            str_off,
            key_arena_off,
        })
    }

    #[inline]
    fn bytes(&self) -> &[u8] {
        &self.map[..]
    }

    pub fn stats(&self) -> LexStats {
        LexStats {
            format: self.format,
            entries: self.entry_count,
            keys: self.key_count,
            words: self.word_count,
            file_bytes: self.map.len(),
        }
    }

    #[inline]
    fn hash_ids(ids: &[u16]) -> u32 {
        // FNV-1a 32，输入为小端 u16 序列。
        let mut h: u32 = 0x811c_9dc5;
        for &id in ids {
            h ^= (id & 0xff) as u32;
            h = h.wrapping_mul(0x0100_0193);
            h ^= (id >> 8) as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
        h
    }

    #[inline]
    fn bucket(&self, idx: usize) -> u32 {
        rd_u32(self.bytes(), self.buckets_off + idx * 4).unwrap_or(0)
    }

    #[inline]
    fn key_eq(&self, key_idx: usize, ids: &[u16]) -> bool {
        let b = self.bytes();
        let rec = self.keys_off + key_idx * LEX_KEY_REC_LEN;
        let Some(koff) = rd_u32(b, rec) else { return false };
        let Some(klen) = rd_u16(b, rec + 4) else { return false };
        if klen as usize != ids.len() {
            return false;
        }
        let base = self.key_arena_off + koff as usize;
        for (i, id) in ids.iter().enumerate() {
            let Some(v) = rd_u16(b, base + i * 2) else {
                return false;
            };
            if v != *id {
                return false;
            }
        }
        true
    }

    /// 精确查询规范音节 id 序列。零分配、零拷贝。
    pub(crate) fn lookup_exact(&self, ids: &[u16]) -> Lookup<'_> {
        if ids.is_empty() || self.key_count == 0 {
            return Lookup {
                lex: self,
                off: self.entries_off,
                len: 0,
            };
        }
        let mask = self.bucket_count as usize - 1;
        let mut slot = (Self::hash_ids(ids) as usize) & mask;
        for _ in 0..self.bucket_count {
            let v = self.bucket(slot);
            if v == 0 {
                break;
            }
            let key_idx = (v - 1) as usize;
            if self.key_eq(key_idx, ids) {
                let rec = self.keys_off + key_idx * LEX_KEY_REC_LEN;
                let eoff = rd_u32(self.bytes(), rec + 6).unwrap_or(0) as usize;
                let elen = rd_u16(self.bytes(), rec + 10).unwrap_or(0) as u32;
                return Lookup {
                    lex: self,
                    off: self.entries_off + eoff * LEX_ENTRY_LEN,
                    len: elen,
                };
            }
            slot = (slot + 1) & mask;
        }
        Lookup {
            lex: self,
            off: self.entries_off,
            len: 0,
        }
    }

    #[inline]
    fn word_rec(&self, word_id: u32) -> Option<(u32, u16, u8)> {
        if word_id >= self.word_count {
            return None;
        }
        let b = self.bytes();
        let rec = self.words_off + word_id as usize * LEX_WORD_REC_LEN;
        let off = rd_u32(b, rec)?;
        let len = rd_u16(b, rec + 4)?;
        let flags = *b.get(rec + 7)?;
        Some((off, len, flags))
    }

    #[inline]
    pub(crate) fn word_text(&self, word_id: u32) -> &str {
        let Some((off, len, _)) = self.word_rec(word_id) else {
            return "";
        };
        let start = self.str_off + off as usize;
        let end = start + len as usize;
        std::str::from_utf8(&self.bytes()[start..end]).unwrap_or("")
    }

    #[inline]
    pub(crate) fn word_is_single(&self, word_id: u32) -> bool {
        self.word_rec(word_id)
            .map(|(_, _, f)| (f & LEX_WORD_SINGLE_FLAG) != 0)
            .unwrap_or(false)
    }

    /// 第 `key_idx` 个键的规范音节 id 序列（简拼候选学习时记规范读音用）。
    pub(crate) fn key_ids(&self, key_idx: usize) -> Option<Vec<u16>> {
        if key_idx >= self.key_count as usize {
            return None;
        }
        let b = self.bytes();
        let rec = self.keys_off + key_idx * LEX_KEY_REC_LEN;
        let koff = rd_u32(b, rec)? as usize;
        let klen = rd_u16(b, rec + 4)? as usize;
        let base = self.key_arena_off.checked_add(koff)?;
        let end = base.checked_add(klen.checked_mul(2)?)?;
        if end > b.len() {
            return None;
        }
        let mut ids = Vec::with_capacity(klen);
        for i in 0..klen {
            ids.push(rd_u16(b, base + i * 2)?);
        }
        Some(ids)
    }
}

// ---------------------------------------------------------------------------
// Manifest
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(crate) struct ManifestSchema {
    pub info: SchemaInfo,
    pub file: String,
    pub hash: [u8; 32],
    pub size: u64,
}

/// manifest 尾部登记的扩展产物（按 tag 区分语义，文件内容由各功能模块解释）。
#[derive(Clone, Debug)]
pub(crate) struct ManifestExt {
    pub tag: u8,
    pub file: String,
    pub hash: [u8; 32],
    pub size: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Manifest {
    pub tool: String,
    pub content_hash: [u8; 32],
    pub schemas: Vec<ManifestSchema>,
    pub exts: Vec<ManifestExt>,
}

pub(crate) fn parse_manifest(b: &[u8]) -> Result<Manifest, OpenError> {
    let err = |s: &str| OpenError::BadManifest(s.to_string());
    if b.len() < 4 + 4 + 2 || &b[0..4] != MANIFEST_MAGIC {
        return Err(err("manifest magic 不正确"));
    }
    let ver = rd_u32(b, 4).ok_or_else(|| err("manifest 截断"))?;
    if ver != MANIFEST_VERSION {
        return Err(OpenError::UnsupportedFormat {
            found: ver,
            supported: MANIFEST_VERSION,
        });
    }
    let mut p = 8usize;
    let tool_len = rd_u16(b, p).ok_or_else(|| err("manifest 截断"))? as usize;
    p += 2;
    let tool = std::str::from_utf8(b.get(p..p + tool_len).ok_or_else(|| err("manifest 截断"))?)
        .map_err(|_| err("tool 非 UTF-8"))?
        .to_string();
    p += tool_len;
    let hash_slice = b.get(p..p + 32).ok_or_else(|| err("manifest 截断"))?;
    let mut content_hash = [0u8; 32];
    content_hash.copy_from_slice(hash_slice);
    p += 32;
    let count = rd_u32(b, p).ok_or_else(|| err("manifest 截断"))?;
    p += 4;
    let read_str = |b: &[u8], p: &mut usize| -> Result<String, OpenError> {
        let n = rd_u16(b, *p).ok_or_else(|| err("manifest 截断"))? as usize;
        *p += 2;
        let s = std::str::from_utf8(b.get(*p..*p + n).ok_or_else(|| err("manifest 截断"))?)
            .map_err(|_| err("manifest 字符串非 UTF-8"))?
            .to_string();
        *p += n;
        Ok(s)
    };
    let mut schemas = Vec::with_capacity(count.min(16) as usize);
    for _ in 0..count {
        let id = read_str(b, &mut p)?;
        let name = read_str(b, &mut p)?;
        let description = read_str(b, &mut p)?;
        let codec = *b.get(p).ok_or_else(|| err("manifest 截断"))?;
        p += 1;
        let file = read_str(b, &mut p)?;
        let hslice = b.get(p..p + 32).ok_or_else(|| err("manifest 截断"))?;
        let mut hash = [0u8; 32];
        hash.copy_from_slice(hslice);
        p += 32;
        let size = rd_u64(b, p).ok_or_else(|| err("manifest 截断"))?;
        p += 8;
        let codec = CodecKind::from_tag(codec).ok_or_else(|| err("未知 codec"))?;
        schemas.push(ManifestSchema {
            info: SchemaInfo {
                id: SchemaId::new(&id),
                name,
                description,
                codec,
            },
            file,
            hash,
            size,
        });
    }
    let ext_count = rd_u32(b, p).ok_or_else(|| err("manifest 截断"))?;
    p += 4;
    let mut exts = Vec::with_capacity(ext_count.min(32) as usize);
    for _ in 0..ext_count {
        let tag = *b.get(p).ok_or_else(|| err("manifest 截断"))?;
        p += 1;
        let file = read_str(b, &mut p)?;
        let hslice = b.get(p..p + 32).ok_or_else(|| err("manifest 截断"))?;
        let mut hash = [0u8; 32];
        hash.copy_from_slice(hslice);
        p += 32;
        let size = rd_u64(b, p).ok_or_else(|| err("manifest 截断"))?;
        p += 8;
        exts.push(ManifestExt {
            tag,
            file,
            hash,
            size,
        });
    }
    if p != b.len() {
        return Err(err("manifest 尾部有多余字节"));
    }
    Ok(Manifest {
        tool,
        content_hash,
        schemas,
        exts,
    })
}

/// 已加载的方案（含 mmap 词典）。
pub struct Schema {
    pub info: SchemaInfo,
    pub(crate) lex: Arc<Lex>,
    #[allow(dead_code)]
    pub(crate) file: String,
    #[allow(dead_code)]
    pub(crate) hash: [u8; 32],
    #[allow(dead_code)]
    pub(crate) size: u64,
}

pub struct SchemaRef<'a> {
    pub(crate) schema: &'a Schema,
}

impl<'a> SchemaRef<'a> {
    pub fn info(&self) -> &SchemaInfo {
        &self.schema.info
    }
    pub fn stats(&self) -> LexStats {
        self.schema.lex.stats()
    }
}

/// manifest 扩展产物 tag（与 `engine-compiler` 写出端一致）。
pub mod ext_tag {
    /// 标点表（`punct.bin`）：full_shape / half_shape 两表。
    pub const PUNCT: u8 = 1;
    /// 符号表与 v 面板（`symbols.bin`）。
    pub const SYMBOLS: u8 = 2;
    /// Emoji 表（`emoji.bin`）。
    pub const EMOJI: u8 = 3;
    /// 英文词典（`english.bin`）。
    pub const ENGLISH: u8 = 4;
    /// 简繁转换表（`traditional.bin`）。
    pub const TRADITIONAL: u8 = 5;
    /// 简拼索引（`abbrev.bin`，全缩写码 → 词典词条）。
    pub const ABBREV: u8 = 6;
}

/// 扩展产物（按 manifest tag 登记的附加数据文件，mmap 只读）。
pub struct ExtFile {
    map: Mmap,
    pub(crate) tag: u8,
    #[allow(dead_code)]
    pub(crate) file: String,
    #[allow(dead_code)]
    pub(crate) hash: [u8; 32],
}

impl ExtFile {
    #[inline]
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.map[..]
    }
}

#[derive(Clone)]
pub struct Workspace {
    inner: Arc<WorkspaceInner>,
}

struct WorkspaceInner {
    schema_infos: Vec<SchemaInfo>,
    schemas: HashMap<String, Arc<Schema>>,
    exts: HashMap<u8, Arc<ExtFile>>,
    data_version: DataVersion,
    /// v 面板符号分类（首次 `symbol_categories()` 时从 `symbols.bin` 懒解析）。
    symbol_cats: OnceLock<Vec<crate::types::SymbolCategory>>,
    /// Emoji 附加表（首次 `emoji_value()` 时从 `emoji.bin` 懒构建；`emoji` 选项关闭时不触发）。
    emoji_map: OnceLock<HashMap<String, String>>,
}

#[allow(unsafe_code)]
fn map_readonly(file: &File) -> std::io::Result<Mmap> {
    // SAFETY: 词典产物以只读方式打开，mmap 生命周期内本进程不会写入或截断该文件；
    // 文件可能被外部替换属于部署层问题，由 Content hash 与只读权限约束。
    unsafe { Mmap::map(file) }
}

impl Workspace {
    pub fn open(data_dir: &Path) -> Result<Workspace, OpenError> {
        Self::open_with(data_dir, WorkspaceOptions::default())
    }

    pub fn open_with(data_dir: &Path, opts: WorkspaceOptions) -> Result<Workspace, OpenError> {
        let manifest_path = data_dir.join(MANIFEST_FILE);
        let raw = match std::fs::read(&manifest_path) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(OpenError::NotFound),
            Err(e) => return Err(OpenError::Io(e.to_string())),
        };
        let manifest = parse_manifest(&raw)?;
        let mut schema_infos = Vec::with_capacity(manifest.schemas.len());
        let mut schemas = HashMap::with_capacity(manifest.schemas.len());
        for ms in &manifest.schemas {
            let path = data_dir.join(&ms.file);
            let file = File::open(&path).map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => OpenError::BadManifest(format!("缺少词典文件 {}", ms.file)),
                _ => OpenError::Io(e.to_string()),
            })?;
            let meta = file.metadata().map_err(|e| OpenError::Io(e.to_string()))?;
            if meta.len() != ms.size {
                return Err(OpenError::BadManifest(format!(
                    "词典文件 {} 大小不匹配（期望 {}，实际 {}）",
                    ms.file,
                    ms.size,
                    meta.len()
                )));
            }
            let map = map_readonly(&file).map_err(|e| OpenError::Io(e.to_string()))?;
            if opts.verify_hashes {
                let h = sha256(&map[..]);
                if h != ms.hash {
                    return Err(OpenError::HashMismatch {
                        file: ms.file.clone(),
                    });
                }
            }
            let lex = Lex::new(map)?;
            schema_infos.push(ms.info.clone());
            schemas.insert(
                ms.info.id.as_str().to_string(),
                Arc::new(Schema {
                    info: ms.info.clone(),
                    lex: Arc::new(lex),
                    file: ms.file.clone(),
                    hash: ms.hash,
                    size: ms.size,
                }),
            );
        }
        let mut exts: HashMap<u8, Arc<ExtFile>> = HashMap::with_capacity(manifest.exts.len());
        for me in &manifest.exts {
            if exts.contains_key(&me.tag) {
                return Err(OpenError::BadManifest(format!("扩展产物 tag {} 重复", me.tag)));
            }
            let path = data_dir.join(&me.file);
            let file = File::open(&path).map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => {
                    OpenError::BadManifest(format!("缺少扩展产物 {}", me.file))
                }
                _ => OpenError::Io(e.to_string()),
            })?;
            let meta = file.metadata().map_err(|e| OpenError::Io(e.to_string()))?;
            if meta.len() != me.size {
                return Err(OpenError::BadManifest(format!(
                    "扩展产物 {} 大小不匹配（期望 {}，实际 {}）",
                    me.file,
                    me.size,
                    meta.len()
                )));
            }
            let map = map_readonly(&file).map_err(|e| OpenError::Io(e.to_string()))?;
            if opts.verify_hashes {
                let h = sha256(&map[..]);
                if h != me.hash {
                    return Err(OpenError::HashMismatch {
                        file: me.file.clone(),
                    });
                }
            }
            exts.insert(
                me.tag,
                Arc::new(ExtFile {
                    map,
                    tag: me.tag,
                    file: me.file.clone(),
                    hash: me.hash,
                }),
            );
        }
        Ok(Workspace {
            inner: Arc::new(WorkspaceInner {
                schema_infos,
                schemas,
                exts,
                data_version: DataVersion {
                    format: MANIFEST_VERSION,
                    hash: manifest.content_hash,
                    tool: manifest.tool,
                },
                symbol_cats: OnceLock::new(),
                emoji_map: OnceLock::new(),
            }),
        })
    }

    pub fn schemas(&self) -> &[SchemaInfo] {
        &self.inner.schema_infos
    }

    pub fn schema(&self, id: &SchemaId) -> Result<SchemaRef<'_>, SchemaError> {
        let schema = self.schema_internal(id.as_str())?;
        Ok(SchemaRef { schema })
    }

    fn schema_internal(&self, id: &str) -> Result<&Schema, SchemaError> {
        match self.inner.schemas.get(id) {
            Some(s) => Ok(s.as_ref()),
            None => Err(SchemaError::UnknownSchema(SchemaId::new(id))),
        }
    }

    pub(crate) fn schema_arc(&self, id: &str) -> Result<Arc<Schema>, SchemaError> {
        self.inner
            .schemas
            .get(id)
            .cloned()
            .ok_or_else(|| SchemaError::UnknownSchema(SchemaId::new(id)))
    }

    pub fn data_version(&self) -> &DataVersion {
        &self.inner.data_version
    }

    /// 取登记过的扩展产物字节（未登记该 tag 返回 None）。
    pub(crate) fn ext_bytes(&self, tag: u8) -> Option<&[u8]> {
        self.inner.exts.get(&tag).map(|e| e.bytes())
    }

    /// 已登记的扩展产物 tag 列表（升序；供工具展示与测试断言）。
    pub fn ext_tags(&self) -> Vec<u8> {
        let mut tags: Vec<u8> = self.inner.exts.values().map(|e| e.tag).collect();
        tags.sort_unstable();
        tags
    }

    /// 符号表扩展字节（`symbols.bin`，tag=2；未产出时为 None）。
    pub(crate) fn symbols_data(&self) -> Option<&[u8]> {
        self.ext_bytes(ext_tag::SYMBOLS)
    }

    /// Emoji 附加表扩展字节（`emoji.bin`，tag=3；未产出时为 None）。
    pub(crate) fn emoji_data(&self) -> Option<&[u8]> {
        self.ext_bytes(ext_tag::EMOJI)
    }

    /// 英文词表与中英混输表扩展字节（`english.bin`，tag=4；未产出时为 None）。
    /// 查询端（`crate::english`）直接在字节上二分，无需解析缓存。
    pub(crate) fn english_data(&self) -> Option<&[u8]> {
        self.ext_bytes(ext_tag::ENGLISH)
    }

    /// 简繁转换表扩展字节（`traditional.bin`，tag=5；未产出时为 None）。
    /// 查询端（`crate::traditional`）直接在字节上二分与分桶查找，无需解析缓存。
    pub(crate) fn traditional_data(&self) -> Option<&[u8]> {
        self.ext_bytes(ext_tag::TRADITIONAL)
    }

    /// 简拼索引扩展字节（`abbrev.bin`，tag=6；未产出时为 None）。
    /// 查询端（`crate::abbrev`）直接在字节上二分，无需解析缓存。
    pub(crate) fn abbrev_data(&self) -> Option<&[u8]> {
        self.ext_bytes(ext_tag::ABBREV)
    }

    /// v 面板符号分类（api-v0 §7）：首次调用时解析 `symbols.bin` 并缓存。
    /// 数据目录未登记 `symbols.bin` 时返回空切片。
    pub fn symbol_categories(&self) -> &[crate::types::SymbolCategory] {
        self.inner.symbol_cats.get_or_init(|| match self.symbols_data() {
            Some(data) => crate::symbols::parse_categories(data).unwrap_or_default(),
            None => Vec::new(),
        })
    }

    /// Emoji 附加变换：词在 `emoji.bin` 中有映射则返回「词 + 空格 + emoji」文本。
    /// 仅在 `SessionOptions.emoji` 打开时才会被流水线调用（关闭时不构建索引）。
    pub(crate) fn emoji_value(&self, key: &str) -> Option<&str> {
        let map = self.inner.emoji_map.get_or_init(|| match self.emoji_data() {
            Some(data) => crate::symbols::parse_emoji_map(data).unwrap_or_default(),
            None => HashMap::new(),
        });
        map.get(key).map(|s| s.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_vectors() {
        let h = sha256(b"abc");
        let hex: String = h.iter().map(|b| format!("{:02x}", b)).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let h2 = sha256(b"");
        let hex2: String = h2.iter().map(|b| format!("{:02x}", b)).collect();
        assert_eq!(
            hex2,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
