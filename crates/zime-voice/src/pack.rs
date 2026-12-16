//! 离线语音包管理（第 4 步）：模型目录约定、manifest 解析、sha256 校验、zip 导入。
//!
//! 模型根目录：`%LOCALAPPDATA%\Zime\voice\models\`（`ZIME_VOICE_MODELS_DIR` 可覆盖）。
//! 每个包一个子目录 `<id>/`，内含 `manifest.txt` 与模型文件。manifest 为无依赖的纯文本：
//!
//! ```text
//! id=streaming-zipformer-zh-int8-2025-06-30
//! kind=streaming            # streaming（草稿）| refine（松手精修）
//! name=均衡档流式模型
//! version=2025-06-30
//! license=Apache-2.0
//! file=encoder.int8.onnx<TAB>size<TAB>sha256
//! ```
//!
//! 导入 zip：调用系统自带 `tar.exe`（Win11 bsdtar 支持 zip）解到临时目录 → 校验 manifest 与
//! 每个文件的 sha256 → 原子换位到 `models\<id>`。没有 manifest 的旧目录视为 legacy 模型原样列出。

use std::io::Read;
use std::path::{Path, PathBuf};

// ---------- 纯 Rust SHA-256（FIPS 180-4） ----------

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Sha256 {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        self.h[0] = self.h[0].wrapping_add(a);
        self.h[1] = self.h[1].wrapping_add(b);
        self.h[2] = self.h[2].wrapping_add(c);
        self.h[3] = self.h[3].wrapping_add(d);
        self.h[4] = self.h[4].wrapping_add(e);
        self.h[5] = self.h[5].wrapping_add(f);
        self.h[6] = self.h[6].wrapping_add(g);
        self.h[7] = self.h[7].wrapping_add(h);
    }

    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.total.wrapping_mul(8);
        self.update(&[0x80]);
        if self.buf_len > 56 {
            let pad = [0u8; 64];
            self.update(&pad[..64 - self.buf_len]);
        }
        let pad = [0u8; 64];
        self.update(&pad[..56 - self.buf_len]);
        self.update(&bits.to_be_bytes());
        let mut out = [0u8; 32];
        for (i, v) in self.h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
        }
        out
    }

    pub fn finish_hex(self) -> String {
        let d = self.finish();
        let mut s = String::with_capacity(64);
        for b in d {
            s.push_str(&format!("{:02x}", b));
        }
        s
    }
}

/// 计算文件 SHA-256（流式读，不整文件入内存）。
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("打开 {} 失败: {}", path.display(), e))?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("读 {} 失败: {}", path.display(), e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finish_hex())
}

pub fn sha256_bytes(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finish_hex()
}

// ---------- manifest 与模型目录 ----------

#[derive(Clone, Debug)]
pub struct ManifestFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug)]
pub struct Manifest {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub version: String,
    pub license: String,
    pub files: Vec<ManifestFile>,
    /// 相对模型目录的 manifest 位置（用于子目录布局的包）
    pub subdir: String,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !id.starts_with('.')
}

/// 解析 manifest.txt 文本。
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let mut m = Manifest {
        id: String::new(),
        kind: String::new(),
        name: String::new(),
        version: String::new(),
        license: String::new(),
        files: Vec::new(),
        subdir: String::new(),
    };
    for (ln, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("file=") {
            let parts: Vec<&str> = rest.split('\t').collect();
            if parts.len() != 3 {
                return Err(format!("manifest 第 {} 行 file= 需要 3 列（路径/大小/sha256）", ln + 1));
            }
            let size = parts[1]
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("manifest 第 {} 行大小非法: {}", ln + 1, parts[1]))?;
            m.files.push(ManifestFile {
                path: parts[0].trim().replace('\\', "/"),
                size,
                sha256: parts[2].trim().to_ascii_lowercase(),
            });
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "id" => m.id = v.to_string(),
            "kind" => m.kind = v.to_string(),
            "name" => m.name = v.to_string(),
            "version" => m.version = v.to_string(),
            "license" => m.license = v.to_string(),
            _ => {}
        }
    }
    if !valid_id(&m.id) {
        return Err(format!("manifest 缺少合法 id（得到 {:?}）", m.id));
    }
    if m.kind != "streaming" && m.kind != "refine" {
        return Err(format!("manifest kind 必须是 streaming 或 refine（得到 {:?}）", m.kind));
    }
    if m.files.is_empty() {
        return Err("manifest 没有列出任何 file=".into());
    }
    Ok(m)
}

/// 模型根目录：`%LOCALAPPDATA%\Zime\voice\models`。
pub fn models_root() -> PathBuf {
    if let Ok(d) = std::env::var("ZIME_VOICE_MODELS_DIR") {
        return PathBuf::from(d);
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Zime")
        .join("voice")
        .join("models")
}

/// 目录体积（递归，字节）。
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                total += dir_size(&p);
            } else if let Ok(md) = e.metadata() {
                total += md.len();
            }
        }
    }
    total
}

#[derive(Clone, Debug)]
pub struct InstalledModel {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub version: String,
    pub license: String,
    pub dir: PathBuf,
    pub bytes: u64,
    pub has_manifest: bool,
    /// 缺文件 / 大小不符的文件相对路径（空 = 完整）
    pub problems: Vec<String>,
}

impl InstalledModel {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// 检查已安装模型：完整性（manifest 列出的文件存在、大小一致、无 manifest 时按目录名猜 kind）。
pub fn inspect_model(dir: &Path) -> InstalledModel {
    let id = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let bytes = dir_size(dir);
    match std::fs::read_to_string(dir.join("manifest.txt")) {
        Ok(text) => match parse_manifest(&text) {
            Ok(m) => {
                let mut problems = Vec::new();
                for f in &m.files {
                    let p = dir.join(f.path.replace('/', "\\"));
                    match std::fs::metadata(&p) {
                        Ok(md) if md.len() == f.size => {}
                        Ok(md) => problems.push(format!("{} 大小不符（{} ≠ {}）", f.path, md.len(), f.size)),
                        Err(_) => problems.push(format!("缺少 {}", f.path)),
                    }
                }
                InstalledModel {
                    id: m.id,
                    kind: m.kind,
                    name: if m.name.is_empty() { id.clone() } else { m.name },
                    version: m.version,
                    license: m.license,
                    dir: dir.to_path_buf(),
                    bytes,
                    has_manifest: true,
                    problems,
                }
            }
            Err(e) => InstalledModel {
                id: id.clone(),
                kind: "unknown".into(),
                name: id,
                version: String::new(),
                license: String::new(),
                dir: dir.to_path_buf(),
                bytes,
                has_manifest: true,
                problems: vec![format!("manifest 非法: {}", e)],
            },
        },
        Err(_) => {
            // legacy：没有 manifest 的模型目录，按是否含 model*.onnx 区分精修/流式
            let has_offline = std::fs::read_dir(dir)
                .map(|rd| {
                    rd.flatten().any(|e| {
                        let n = e.file_name().to_string_lossy().to_string();
                        n.starts_with("model") && n.ends_with(".onnx")
                    })
                })
                .unwrap_or(false);
            let kind = if has_offline { "refine" } else { "streaming" };
            let mut problems = Vec::new();
            if !dir.join("tokens.txt").is_file() {
                problems.push("缺少 tokens.txt".into());
            }
            InstalledModel {
                id: id.clone(),
                kind: kind.into(),
                name: id,
                version: String::new(),
                license: String::new(),
                dir: dir.to_path_buf(),
                bytes,
                has_manifest: false,
                problems,
            }
        }
    }
}

/// 列出模型根目录下的全部子目录（跳过 `.import-*` 临时目录）。
pub fn list_models() -> Vec<InstalledModel> {
    let root = models_root();
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&root) {
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            out.push(inspect_model(&p));
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// 把 zip 里的第一个 `manifest.txt` 找出来并返回 (所在目录, manifest 内容)。
fn read_manifest_from_zip(zip: &Path) -> Result<(String, String), String> {
    // 用 tar.exe -tf 列出条目，找 manifest.txt 或 <sub>/manifest.txt
    let out = std::process::Command::new("tar.exe")
        .arg("-tf")
        .arg(zip)
        .output()
        .map_err(|e| format!("调用 tar.exe 失败: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "读取 zip 列表失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let list = String::from_utf8_lossy(&out.stdout);
    let mut found: Option<String> = None;
    for line in list.lines() {
        let l = line.trim().replace('\\', "/");
        if l == "manifest.txt" || l.ends_with("/manifest.txt") {
            // 只接受根或一级子目录
            if l.matches('/').count() <= 1 {
                found = Some(l);
                break;
            }
        }
    }
    let entry = found.ok_or("压缩包里找不到 manifest.txt（不是 Zime 语音包）")?;
    let out = std::process::Command::new("tar.exe")
        .arg("-xOf")
        .arg(zip)
        .arg(&entry)
        .output()
        .map_err(|e| format!("调用 tar.exe 失败: {}", e))?;
    if !out.status.success() {
        return Err("从压缩包读取 manifest.txt 失败".into());
    }
    let subdir = match entry.rfind('/') {
        Some(i) => entry[..i].to_string(),
        None => String::new(),
    };
    Ok((subdir, String::from_utf8_lossy(&out.stdout).to_string()))
}

fn rm_dir_all(p: &Path) {
    let _ = std::fs::remove_dir_all(p);
}

/// 导入一个 Zime 语音包 zip：校验 manifest 与全部文件 sha256，安装到 `models\<id>`。
/// 返回安装后的 `InstalledModel`（校验通过才会落位；失败时原已装版本保持不变）。
pub fn import_pack(zip: &Path) -> Result<InstalledModel, String> {
    if !zip.is_file() {
        return Err(format!("找不到语音包 {}", zip.display()));
    }
    let (subdir, text) = read_manifest_from_zip(zip)?;
    let m = parse_manifest(&text)?;
    if m.files.iter().any(|f| {
        f.path.contains("..") || f.path.starts_with('/') || f.path.contains(':')
    }) {
        return Err("manifest 含非法文件路径（不允许绝对路径或 ..）".into());
    }
    let root = models_root();
    std::fs::create_dir_all(&root).map_err(|e| format!("创建模型目录失败: {}", e))?;
    let tmp = root.join(format!(".import-{}", std::process::id()));
    rm_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败: {}", e))?;
    let st = std::process::Command::new("tar.exe")
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(&tmp)
        .status()
        .map_err(|e| format!("解开语音包失败: {}", e))?;
    if !st.success() {
        rm_dir_all(&tmp);
        return Err("解压语音包失败（tar.exe 非零退出）".into());
    }
    let src = if subdir.is_empty() { tmp.clone() } else { tmp.join(&subdir) };
    // 逐文件核对大小与 sha256
    for f in &m.files {
        let p = src.join(f.path.replace('/', "\\"));
        let md = std::fs::metadata(&p).map_err(|_| {
            rm_dir_all(&tmp);
            format!("语音包缺少文件 {}", f.path)
        })?;
        if md.len() != f.size {
            rm_dir_all(&tmp);
            return Err(format!("文件 {} 大小不符（包内 {}，manifest {}）", f.path, md.len(), f.size));
        }
        let h = sha256_file(&p).map_err(|e| {
            rm_dir_all(&tmp);
            e
        })?;
        if h != f.sha256 {
            rm_dir_all(&tmp);
            return Err(format!("文件 {} SHA-256 校验失败", f.path));
        }
    }
    let dst = root.join(&m.id);
    let backup = root.join(format!(".old-{}-{}", std::process::id(), m.id));
    rm_dir_all(&backup);
    let had_old = dst.exists();
    if had_old {
        std::fs::rename(&dst, &backup).map_err(|e| {
            rm_dir_all(&tmp);
            format!("备份旧模型失败: {}", e)
        })?;
    }
    if let Err(e) = std::fs::rename(&src, &dst) {
        if had_old {
            let _ = std::fs::rename(&backup, &dst);
        }
        rm_dir_all(&tmp);
        return Err(format!("安装模型失败: {}", e));
    }
    rm_dir_all(&tmp);
    rm_dir_all(&backup);
    Ok(inspect_model(&dst))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let long = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_bytes(&long),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn manifest_parse_and_reject() {
        let ok = "id=streaming-x\nkind=streaming\nname=流式\nversion=v1\nlicense=Apache-2.0\nfile=tokens.txt\t12\tabc\nfile=model.onnx\t34\tdef\n";
        let m = parse_manifest(ok).unwrap();
        assert_eq!(m.id, "streaming-x");
        assert_eq!(m.kind, "streaming");
        assert_eq!(m.files.len(), 2);
        assert_eq!(m.files[1].path, "model.onnx");
        assert!(parse_manifest("id=../x\nkind=streaming\nfile=a\t1\tb\n").is_err());
        assert!(parse_manifest("id=x\nkind=other\nfile=a\t1\tb\n").is_err());
        assert!(parse_manifest("id=x\nkind=refine\n").is_err());
    }
}
