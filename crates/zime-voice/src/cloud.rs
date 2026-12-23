//! 云端自备语音接口（第 4 步）：不内置任何云端 Key、默认关闭；
//! - `AsrBackend`：云端/本地可插拔的转写后端抽象；
//! - `OpenAiCompat`：OpenAI 兼容的 `/audio/transcriptions` 适配器（multipart 上传 16k 单声道 WAV）；
//! - 密钥保护：`dpapi_protect / dpapi_unprotect`（Windows DPAPI，当前用户作用域）；
//! - HTTP：WinHTTP（系统自带，不引入新依赖；本机地址绕过代理，其余走系统自动代理）。

use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetCredentials, WinHttpSetOption, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
    WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_AUTH_SCHEME_BASIC, WINHTTP_AUTH_TARGET_SERVER,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
};

/// 语音识别后端抽象（本地精修引擎与云端适配器都实现它）。
pub trait AsrBackend {
    fn name(&self) -> &'static str;
    fn transcribe(&self, samples: &[f32]) -> Result<String, String>;
}

/// 云端配置槽位（`[voice]` 段；provider 默认 none）。
#[derive(Clone, Debug, Default)]
pub struct CloudConfig {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub timeout_ms: u32,
}

impl CloudConfig {
    pub fn new(provider: &str, base_url: &str, model: &str, api_key: &str) -> Self {
        CloudConfig {
            provider: provider.to_string(),
            base_url: base_url.to_string(),
            model: model.to_string(),
            api_key: api_key.to_string(),
            timeout_ms: 30_000,
        }
    }

    pub fn enabled(&self) -> bool {
        self.provider.eq_ignore_ascii_case("openai")
    }

    /// 检查必填项；返回可读错误（不暴露 Key）。
    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled() {
            return Err("provider 未启用（当前为 none）".into());
        }
        if self.base_url.trim().is_empty() {
            return Err("未填写接口地址 base_url".into());
        }
        if !(self.base_url.starts_with("http://") || self.base_url.starts_with("https://")) {
            return Err("接口地址需以 http:// 或 https:// 开头".into());
        }
        if self.model.trim().is_empty() {
            return Err("未填写模型名 model".into());
        }
        if self.api_key.trim().is_empty() {
            return Err("未填写 API Key".into());
        }
        Ok(())
    }
}

/// 浮点采样（16k 单声道）→ 16 位 PCM WAV（44 字节头）。
pub fn wav_16k_pcm16(samples: &[f32]) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // 单声道
    out.extend_from_slice(&16000u32.to_le_bytes());
    out.extend_from_slice(&(16000u32 * 2).to_le_bytes()); // 字节率
    out.extend_from_slice(&2u16.to_le_bytes()); // 块对齐
    out.extend_from_slice(&16u16.to_le_bytes()); // 位深
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

// ---------- DPAPI ----------

/// 用 DPAPI（当前用户）加密 UTF-8 文本，返回密文字节。
pub fn dpapi_protect(plain: &str) -> Result<Vec<u8>, String> {
    let data = plain.as_bytes();
    let in_blob = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI 加密失败: {}", e))?;
    }
    if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        return Err("DPAPI 加密返回空".into());
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec() };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
    }
    Ok(bytes)
}

/// 用 DPAPI（当前用户）解密密文，返回 UTF-8 文本。
pub fn dpapi_unprotect(blob: &[u8]) -> Result<String, String> {
    if blob.is_empty() {
        return Err("密文为空".into());
    }
    let in_blob = CRYPT_INTEGER_BLOB { cbData: blob.len() as u32, pbData: blob.as_ptr() as *mut u8 };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI 解密失败: {}", e))?;
    }
    if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        return Err("DPAPI 解密返回空".into());
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec() };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
    }
    String::from_utf8(bytes).map_err(|_| "DPAPI 解密结果不是 UTF-8".into())
}

pub fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

pub fn from_hex(s: &str) -> Option<Vec<u8>> {
    let t = s.trim();
    if t.len() % 2 != 0 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = Vec::with_capacity(t.len() / 2);
    for i in (0..t.len()).step_by(2) {
        out.push(u8::from_str_radix(&t[i..i + 2], 16).ok()?);
    }
    Some(out)
}

// ---------- URL 与 JSON ----------

/// 拆 URL → (https?, host, port, path+query)。
pub fn parse_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let t = url.trim();
    let (secure, rest) = if let Some(r) = t.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = t.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("接口地址需以 http:// 或 https:// 开头".into());
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if hostport.is_empty() {
        return Err("接口地址缺少主机名".into());
    }
    let (host, port) = if hostport.starts_with('[') {
        // IPv6 字面量 [::1]:8080
        let end = hostport.find(']').ok_or("接口地址 IPv6 括号不匹配")?;
        let h = &hostport[..=end];
        let p = match hostport[end + 1..].strip_prefix(':') {
            Some(ps) => ps.parse::<u16>().map_err(|_| "接口地址端口非法")?,
            None => if secure { 443 } else { 80 },
        };
        (h.to_string(), p)
    } else {
        match hostport.rsplit_once(':') {
            Some((h, ps)) => {
                let p = ps.parse::<u16>().map_err(|_| "接口地址端口非法")?;
                (h.to_string(), p)
            }
            None => (hostport.to_string(), if secure { 443 } else { 80 }),
        }
    };
    if host.is_empty() {
        return Err("接口地址缺少主机名".into());
    }
    let path = if path.is_empty() { "/".to_string() } else { path.to_string() };
    Ok((secure, host, port, path))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 从 OpenAI 兼容响应体里取出 `"text"` 字符串字段（支持常见转义与 \uXXXX）。
pub fn parse_openai_text(body: &str) -> Result<String, String> {
    let key = "\"text\"";
    let pos = body.find(key).ok_or_else(|| format!("响应里没有 text 字段: {}", clip(body)))?;
    let mut it = body[pos + key.len()..].trim_start().chars().peekable();
    if it.next() != Some(':') {
        return Err("响应格式不是合法 JSON（text 后缺少冒号）".into());
    }
    let mut it = it.skip_while(|c| c.is_whitespace());
    if it.next() != Some('"') {
        return Err("响应 text 字段不是字符串".into());
    }
    let mut out = String::new();
    while let Some(c) = it.next() {
        match c {
            '"' => return Ok(out),
            '\\' => match it.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('b') => out.push('\u{8}'),
                Some('f') => out.push('\u{c}'),
                Some('u') => {
                    let hex: String = it.by_ref().take(4).collect();
                    let cp = u32::from_str_radix(&hex, 16).map_err(|_| "响应含非法 \\u 转义")?;
                    // 代理对（高位 D800-DBFF 后跟 \uDC00-DFFF）
                    if (0xD800..0xDC00).contains(&cp) {
                        let save: String = it.clone().take(6).collect();
                        if let Some(rest) = save.strip_prefix("\\u") {
                            if let Ok(lo) = u32::from_str_radix(rest, 16) {
                                if (0xDC00..0xE000).contains(&lo) {
                                    for _ in 0..6 {
                                        it.next();
                                    }
                                    let c = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                    if let Some(ch) = char::from_u32(c) {
                                        out.push(ch);
                                    }
                                    continue;
                                }
                            }
                        }
                        out.push('\u{FFFD}');
                    } else {
                        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                    }
                }
                Some(other) => out.push(other),
                None => break,
            },
            c => out.push(c),
        }
    }
    Err("响应 text 字符串未闭合".into())
}

fn clip(s: &str) -> String {
    let one: String = s.chars().take(160).collect();
    one.replace(['\r', '\n'], " ")
}

// ---------- WinHTTP ----------

/// POST 一段内存数据，返回 (HTTP 状态码, 响应体文本)。`headers` 每一项含 `\r\n`。
pub fn http_post(
    url: &str,
    headers: &str,
    body: &[u8],
    timeout_ms: u32,
) -> Result<(u32, String), String> {
    let (secure, host, port, path) = parse_url(url)?;
    let local = host == "localhost" || host == "127.0.0.1" || host == "[::1]";
    let agent = wide(&format!("Zime/{}", env!("CARGO_PKG_VERSION")));
    let hostw = wide(&host);
    let pathw = wide(&path);
    let hdrw: Vec<u16> = headers.encode_utf16().collect();
    let verb = wide("POST");
    unsafe {
        let access =
            if local { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY };
        let session = WinHttpOpen(PCWSTR(agent.as_ptr()), access, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err("WinHttpOpen 失败".into());
        }
        let t = timeout_ms.min(i32::MAX as u32) as i32;
        let _ = WinHttpSetTimeouts(session, t, t, t, t);
        let connect = WinHttpConnect(session, PCWSTR(hostw.as_ptr()), port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return Err(format!("无法连接 {}", host));
        }
        let flags =
            if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let req = WinHttpOpenRequest(
            connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(pathw.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        let close_all = |req: *mut core::ffi::c_void| {
            if !req.is_null() {
                let _ = WinHttpCloseHandle(req);
            }
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
        };
        if req.is_null() {
            close_all(req);
            return Err("WinHttpOpenRequest 失败".into());
        }
        let r = (|| -> Result<(u32, String), String> {
            WinHttpSendRequest(
                req,
                Some(&hdrw),
                Some(body.as_ptr() as *const core::ffi::c_void),
                body.len() as u32,
                body.len() as u32,
                0,
            )
            .map_err(|e| format!("发送请求失败: {}", e))?;
            WinHttpReceiveResponse(req, std::ptr::null_mut())
                .map_err(|e| format!("等待响应失败: {}", e))?;
            let mut status: u32 = 0;
            let mut len: u32 = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut core::ffi::c_void),
                &mut len,
                std::ptr::null_mut(),
            );
            let mut buf = Vec::new();
            let mut chunk = [0u8; 16 * 1024];
            loop {
                let mut n: u32 = 0;
                match WinHttpReadData(
                    req,
                    chunk.as_mut_ptr() as *mut core::ffi::c_void,
                    chunk.len() as u32,
                    &mut n,
                ) {
                    Ok(()) if n == 0 => break,
                    Ok(()) => buf.extend_from_slice(&chunk[..n as usize]),
                    Err(e) => {
                        if buf.is_empty() {
                            return Err(format!("读取响应失败: {}", e));
                        }
                        break;
                    }
                }
            }
            Ok((status, String::from_utf8_lossy(&buf).to_string()))
        })();
        close_all(req);
        r
    }
}

/// 从 URL 中拆出 Basic 认证信息（`https://user:pass@host/…`）：返回（去掉 userinfo 的 URL, 可选账号密码）。
/// 账号密码可做 %XX 编码（如邮箱里的 `@` 写成 `%40`）。
pub fn split_userinfo(url: &str) -> (String, Option<(String, String)>) {
    let t = url.trim();
    let (scheme, rest) = if let Some(r) = t.strip_prefix("https://") {
        ("https://", r)
    } else if let Some(r) = t.strip_prefix("http://") {
        ("http://", r)
    } else {
        return (t.to_string(), None);
    };
    let end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..end];
    let at = match authority.rfind('@') {
        Some(i) => i,
        None => return (t.to_string(), None),
    };
    let info = &authority[..at];
    let host = &authority[at + 1..];
    let (u, p) = info.split_once(':').unwrap_or((info, ""));
    (
        format!("{}{}{}", scheme, host, &rest[end..]),
        Some((pct_decode(u), pct_decode(p))),
    )
}

fn pct_decode(s: &str) -> String {
    fn hex(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 下载源小流量测速结果。
#[derive(Clone, Debug)]
pub struct ProbeResult {
    pub used_proxy: bool,
    pub bytes: u64,
    pub ms: u128,
    pub first_byte_ms: u128,
    /// 平均吞吐（字节/秒，按从发起请求到读完的时间计，含建连与首字节等待）
    pub bps: u64,
}

/// 对一个下载地址做小流量测速：最多读 `max_bytes` 字节或持续 `budget_ms` 后提前关闭连接。
/// 直连优先（NO_PROXY）；直连失败或没读到数据时再用系统自动代理试一次。
/// 成功条件：HTTP 200/206 且读到过字节；`bps` 用于在多个下载源里挑最快的。
pub fn http_probe(url: &str, max_bytes: u64, budget_ms: u32) -> Result<ProbeResult, String> {
    let (clean_url, _creds) = split_userinfo(url);
    let (secure, host, port, path) = parse_url(&clean_url)?;
    let direct = probe_via(&host, port, &path, secure, max_bytes, budget_ms, false);
    match &direct {
        Ok(r) if r.bytes > 0 => return Ok(r.clone()),
        _ => {}
    }
    let proxied = probe_via(&host, port, &path, secure, max_bytes, budget_ms, true);
    match proxied {
        Ok(r) if r.bytes > 0 => Ok(r),
        Ok(_) => Err("连接成功但没有读到数据".into()),
        Err(pe) => match direct {
            Ok(r) => Ok(r),
            Err(de) => Err(format!("直连失败：{}；系统代理失败：{}", de, pe)),
        },
    }
}

/// 单次测速请求：直连或系统自动代理。
fn probe_via(
    host: &str,
    port: u16,
    path: &str,
    secure: bool,
    max_bytes: u64,
    budget_ms: u32,
    use_proxy: bool,
) -> Result<ProbeResult, String> {
    let agent = wide(&format!("Zime/{}", env!("CARGO_PKG_VERSION")));
    let hostw = wide(host);
    let pathw = wide(path);
    let verb = wide("GET");
    unsafe {
        let access = if use_proxy {
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
        } else {
            WINHTTP_ACCESS_TYPE_NO_PROXY
        };
        let session = WinHttpOpen(PCWSTR(agent.as_ptr()), access, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err("WinHttpOpen 失败".into());
        }
        let budget = budget_ms.max(500).min(15_000) as i32;
        let _ = WinHttpSetTimeouts(session, 2500, 2500, budget, budget);
        let connect = WinHttpConnect(session, PCWSTR(hostw.as_ptr()), port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return Err(format!("无法连接 {}", host));
        }
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let req = WinHttpOpenRequest(
            connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(pathw.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        let close_all = || {
            if !req.is_null() {
                let _ = WinHttpCloseHandle(req);
            }
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
        };
        if req.is_null() {
            close_all();
            return Err("WinHttpOpenRequest 失败".into());
        }
        let r = (|| -> Result<ProbeResult, String> {
            let pol: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
            let _ = WinHttpSetOption(
                Some(req as *const core::ffi::c_void),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(std::slice::from_raw_parts(&pol as *const u32 as *const u8, 4)),
            );
            // 只要前一小段：支持 Range 的源只发这些小包；不支持 Range 的源返回 200，
            // 读够 max_bytes 后我们主动关连接（不会再下整个文件）。
            let hdr = wide(&format!("Range: bytes=0-{}\r\n", max_bytes.max(1) - 1));
            let _ = WinHttpAddRequestHeaders(
                req as *mut core::ffi::c_void,
                &hdr[..hdr.len() - 1],
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
            let t0 = std::time::Instant::now();
            WinHttpSendRequest(req, None, None, 0, 0, 0).map_err(|e| format!("发送请求失败: {}", e))?;
            WinHttpReceiveResponse(req, std::ptr::null_mut())
                .map_err(|e| format!("等待响应失败: {}", e))?;
            let mut status: u32 = 0;
            let mut len = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut core::ffi::c_void),
                &mut len,
                std::ptr::null_mut(),
            );
            if status != 200 && status != 206 {
                return Err(format!("服务器返回 HTTP {}", status));
            }
            let mut chunk = [0u8; 32 * 1024];
            let mut bytes: u64 = 0;
            let mut first_ms: Option<u128> = None;
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(budget as u64);
            loop {
                if bytes >= max_bytes || std::time::Instant::now() >= deadline {
                    break;
                }
                let mut n: u32 = 0;
                match WinHttpReadData(
                    req,
                    chunk.as_mut_ptr() as *mut core::ffi::c_void,
                    chunk.len() as u32,
                    &mut n,
                ) {
                    Ok(()) if n == 0 => break,
                    Ok(()) => {
                        if first_ms.is_none() {
                            first_ms = Some(t0.elapsed().as_millis());
                        }
                        bytes += n as u64;
                    }
                    Err(e) => {
                        if bytes == 0 {
                            return Err(format!("读取响应失败: {}", e));
                        }
                        break;
                    }
                }
            }
            let ms = t0.elapsed().as_millis().max(1);
            if bytes == 0 {
                return Err("没有读到数据".into());
            }
            Ok(ProbeResult {
                used_proxy: use_proxy,
                bytes,
                ms,
                first_byte_ms: first_ms.unwrap_or(ms),
                bps: (bytes * 1000 / ms as u64).max(1),
            })
        })();
        close_all();
        r
    }
}

/// GET 下载到本地文件（流式写盘，自动跟随重定向）；返回落盘字节数。
/// `progress(已落盘字节, 总字节)`：总字节为 0 表示服务端未给 Content-Length。
/// 先直连（不走系统代理，速度最快、自建源不被拖慢）；直连失败（连接被阻断等）再改用系统
/// 自动代理重试——GitHub Releases 等境外源在必须走代理的网络里由此回退。
/// 连接中途断开（代理/CDN 常见）时按已落盘字节发 `Range` 续传，直连/代理阶段各自多次重试，
/// 连续两次没有新增字节才放弃；服务端返回 200（不支持 Range）则自动从头覆盖重下。
/// URL 可带 `user:pass@` 走 HTTP Basic 认证（如自建 WebDAV 直链）。
pub fn http_get_to_file(
    url: &str,
    dst: &std::path::Path,
    progress: &dyn Fn(u64, u64),
) -> Result<u64, String> {
    let (clean_url, creds) = split_userinfo(url);
    let (secure, host, port, path) = parse_url(&clean_url)?;
    // 阶段 1：直连（NO_PROXY），断流有进展时续传，最多 3 次
    let mut direct_err = String::from("直连失败");
    for _ in 0..3 {
        let have = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
        match http_get_via(
            &host, port, &path, secure, &creds, dst, have, progress, false, 8000, 60000, None,
        ) {
            Ok((got, true)) => return Ok(got),
            Ok((got, false)) => {
                direct_err = format!("连接提前结束（已下载 {} 字节）", got);
                if got <= have {
                    break;
                }
            }
            Err(e) => {
                // 直连已收到明确的非 200 响应（如 404）：换代理也一样，直接报错
                if e.starts_with("服务器返回 HTTP ") {
                    return Err(e);
                }
                direct_err = e;
                let now = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
                if now <= have {
                    break;
                }
            }
        }
    }
    // 阶段 2：系统自动代理（AUTOMATIC_PROXY），从已落盘字节续传，最多 6 次
    let mut last_err = direct_err.clone();
    let mut stall = 0u32;
    for _ in 0..6 {
        let have = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
        match http_get_via(
            &host, port, &path, secure, &creds, dst, have, progress, true, 20000, 60000, None,
        ) {
            Ok((got, true)) => return Ok(got),
            Ok((got, false)) => {
                last_err = format!("直连失败：{}；系统代理连接提前结束（已下载 {} 字节）", direct_err, got);
                if got > have {
                    stall = 0;
                } else {
                    stall += 1;
                }
            }
            Err(e) if e.starts_with("服务器返回 HTTP 416") => {
                // 续传偏移不被接受：丢弃残片从头再试
                let _ = std::fs::remove_file(dst);
                last_err = format!("直连失败：{}；系统代理续传被拒（HTTP 416）", direct_err);
                stall += 1;
            }
            Err(e) if e.starts_with("服务器返回 HTTP ") => {
                return Err(format!("直连失败：{}；系统代理失败：{}", direct_err, e));
            }
            Err(e) => {
                last_err = format!("直连失败：{}；系统代理失败：{}", direct_err, e);
                let now = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
                if now > have {
                    stall = 0;
                } else {
                    stall += 1;
                }
            }
        }
        if stall >= 2 {
            break;
        }
    }
    Err(last_err)
}

/// 带时限的整文件下载（多源语音包下载用）：单次无数据阻塞（`recv_ms`）与全程总时限（`budget_ms`）
/// 都有上限，绝不会无限挂起。先直连一次；直连失败/断流则走系统代理（有字节进账可续传，最多 2 轮）。
/// 没有新字节立刻返回 Err，让调用方换下一个源。成功返回落盘总字节。
pub fn http_get_to_file_bounded(
    url: &str,
    dst: &std::path::Path,
    progress: &dyn Fn(u64, u64),
    recv_ms: i32,
    budget_ms: u64,
) -> Result<u64, String> {
    let (clean_url, creds) = split_userinfo(url);
    let (secure, host, port, path) = parse_url(&clean_url)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(budget_ms);
    let mut last_err = String::from("连接失败");
    let mut direct_done = false;
    let mut proxy_tries = 0u32;
    loop {
        if std::time::Instant::now() >= deadline {
            return Err(format!("{}（超过 {} 秒上限）", last_err, budget_ms / 1000));
        }
        let have = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
        let use_proxy = direct_done;
        if use_proxy {
            if proxy_tries >= 2 {
                return Err(last_err);
            }
            proxy_tries += 1;
        } else {
            direct_done = true;
        }
        let connect_ms = if use_proxy { 15000 } else { 8000 };
        match http_get_via(
            &host,
            port,
            &path,
            secure,
            &creds,
            dst,
            have,
            progress,
            use_proxy,
            connect_ms,
            recv_ms,
            Some(deadline),
        ) {
            Ok((got, true)) => return Ok(got),
            Ok((got, false)) => {
                last_err = format!("连接提前结束（已下载 {} 字节）", got);
                if got <= have {
                    return Err(last_err);
                }
            }
            Err(e) => {
                // 明确的非 200/206 响应（404/403 等）：换代理也一样，直接报错换源
                if e.starts_with("服务器返回 HTTP ") {
                    return Err(e);
                }
                last_err = e;
                if use_proxy {
                    let now_got = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
                    if now_got <= have {
                        return Err(last_err);
                    }
                }
            }
        }
    }
}

/// 发一次 GET 请求把响应写到 `dst`（`offset > 0` 时带 `Range: bytes=<offset>-` 续传）。
/// 返回 `(落盘后文件总字节, 是否已读满 Content-Length)`；服务端非 200/206 报 `服务器返回 HTTP <code>`。
/// `recv_ms` 是单次读取无数据的阻塞上限；`deadline` 非空时超时立即中止（可续传）。
#[allow(clippy::too_many_arguments)]
fn http_get_via(
    host: &str,
    port: u16,
    path: &str,
    secure: bool,
    creds: &Option<(String, String)>,
    dst: &std::path::Path,
    offset: u64,
    progress: &dyn Fn(u64, u64),
    use_proxy: bool,
    connect_ms: i32,
    recv_ms: i32,
    deadline: Option<std::time::Instant>,
) -> Result<(u64, bool), String> {
    use std::io::Write;
    let agent = wide(&format!("Zime/{}", env!("CARGO_PKG_VERSION")));
    let hostw = wide(host);
    let pathw = wide(path);
    let verb = wide("GET");
    unsafe {
        // 直连优先（NO_PROXY）；直连失败时由调用方以系统自动代理（AUTOMATIC_PROXY）重试。
        let access = if use_proxy {
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
        } else {
            WINHTTP_ACCESS_TYPE_NO_PROXY
        };
        let session = WinHttpOpen(PCWSTR(agent.as_ptr()), access, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err("WinHttpOpen 失败".into());
        }
        let _ = WinHttpSetTimeouts(session, connect_ms, 30000, 30000, recv_ms);
        let connect = WinHttpConnect(session, PCWSTR(hostw.as_ptr()), port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return Err(format!("无法连接 {}", host));
        }
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let req = WinHttpOpenRequest(
            connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(pathw.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        let close_all = || {
            if !req.is_null() {
                let _ = WinHttpCloseHandle(req);
            }
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
        };
        if req.is_null() {
            close_all();
            return Err("WinHttpOpenRequest 失败".into());
        }
        // 续传：文件已有部分内容时带 Range，从断点继续（WinHTTP 跟随重定向时会保留该请求头）
        if offset > 0 {
            let hdr = wide(&format!("Range: bytes={}-\r\n", offset));
            let _ = WinHttpAddRequestHeaders(
                req as *mut core::ffi::c_void,
                &hdr[..hdr.len() - 1],
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
        }
        // URL 里带 user:pass@ 时走 Basic 认证（自建 WebDAV 等）
        if let Some((u, p)) = creds {
            let uw = wide(u);
            let pw = wide(p);
            if let Err(e) = WinHttpSetCredentials(
                req,
                WINHTTP_AUTH_TARGET_SERVER,
                WINHTTP_AUTH_SCHEME_BASIC.0,
                PCWSTR(uw.as_ptr()),
                PCWSTR(pw.as_ptr()),
                std::ptr::null_mut(),
            ) {
                close_all();
                return Err(format!("设置下载认证失败: {}", e));
            }
        }
        let r = (|| -> Result<(u64, bool), String> {
            // 跟随 301/302/303/307/308 重定向
            let pol: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
            let _ = WinHttpSetOption(
                Some(req as *const core::ffi::c_void),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(std::slice::from_raw_parts(&pol as *const u32 as *const u8, 4)),
            );
            WinHttpSendRequest(req, None, None, 0, 0, 0)
                .map_err(|e| format!("发送请求失败: {}", e))?;
            WinHttpReceiveResponse(req, std::ptr::null_mut())
                .map_err(|e| format!("等待响应失败: {}", e))?;
            let mut status: u32 = 0;
            let mut len = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut core::ffi::c_void),
                &mut len,
                std::ptr::null_mut(),
            );
            // 206 = 服务端接受 Range 续传（追加写）；200 = 未接受 Range 或全新下载（从头覆盖写）
            let append = match (status, offset) {
                (206, off) if off > 0 => true,
                (200, _) => false,
                _ => return Err(format!("服务器返回 HTTP {}", status)),
            };
            let start = if append { offset } else { 0u64 };
            let mut clen: u32 = 0;
            let mut len = std::mem::size_of::<u32>() as u32;
            let has_len = WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut clen as *mut u32 as *mut core::ffi::c_void),
                &mut len,
                std::ptr::null_mut(),
            )
            .is_ok();
            // 落盘后的期望总字节（服务端没给 Content-Length 时为 0，表示长度未知）
            let expected: u64 = if has_len { start + clen as u64 } else { 0 };
            let mut opts = std::fs::OpenOptions::new();
            opts.create(true).write(true);
            if append {
                opts.append(true);
            } else {
                opts.truncate(true);
            }
            let mut f = opts
                .open(dst)
                .map_err(|e| format!("创建文件失败: {}", e))?;
            let mut received: u64 = 0;
            let mut chunk = [0u8; 64 * 1024];
            loop {
                if let Some(dl) = deadline {
                    if std::time::Instant::now() >= dl {
                        let _ = f.flush();
                        return Err(format!(
                            "下载超时（已落盘 {} 字节，可续传）",
                            start + received
                        ));
                    }
                }
                let mut n: u32 = 0;
                match WinHttpReadData(
                    req,
                    chunk.as_mut_ptr() as *mut core::ffi::c_void,
                    chunk.len() as u32,
                    &mut n,
                ) {
                    Ok(()) if n == 0 => break,
                    Ok(()) => {
                        f.write_all(&chunk[..n as usize])
                            .map_err(|e| format!("写文件失败: {}", e))?;
                        received += n as u64;
                        progress(start + received, expected);
                    }
                    Err(e) => {
                        let _ = f.flush();
                        return Err(format!(
                            "读取响应失败: {}（已落盘 {} 字节，可续传）",
                            e,
                            start + received
                        ));
                    }
                }
            }
            f.flush().map_err(|e| format!("写文件失败: {}", e))?;
            let got = start + received;
            // 有 Content-Length 时必须读满；否则（chunked/未知长度）以连接正常结束为准
            let complete = expected == 0 || got == expected;
            Ok((got, complete))
        })();
        close_all();
        r
    }
}

/// 从一组候选地址并发拉取一个小文本（如 1KB 的更新清单）：谁先返回**通过 `accept` 校验**的内容
/// 就用谁，其余源不再等待。每个源独立线程，先直连（NO_PROXY）、失败或拿不到正常响应再用系统
/// 自动代理（AUTOMATIC_PROXY）试一次；每次尝试的解析/连接/发送/接收超时都是 `try_ms`，
/// 主线程最多等 `total_ms`。返回（采用的内容，在 `urls` 中的下标）。
/// 全部失败或超时返回汇总错误（每个源给一句简短原因）。
pub fn http_get_text_first<F>(
    urls: &[String],
    max_bytes: usize,
    accept: F,
    try_ms: i32,
    total_ms: u64,
) -> Result<(String, usize), String>
where
    F: Fn(&str) -> Result<(), String> + Send + Sync + 'static,
{
    use std::sync::mpsc;
    use std::sync::Arc;
    if urls.is_empty() {
        return Err("没有可用的候选地址".into());
    }
    let accept = Arc::new(accept);
    let (tx, rx) = mpsc::channel::<(usize, Result<String, String>)>();
    for (i, u) in urls.iter().enumerate() {
        let u = u.clone();
        let tx = tx.clone();
        let accept = accept.clone();
        std::thread::spawn(move || {
            let r = http_get_small(&u, max_bytes, try_ms)
                .and_then(|text| match accept(&text) {
                    Ok(()) => Ok(text),
                    Err(e) => Err(e),
                });
            let _ = tx.send((i, r));
        });
    }
    drop(tx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(total_ms.max(200));
    let mut errs: Vec<Option<String>> = vec![None; urls.len()];
    let mut done = 0usize;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining) {
            Ok((i, Ok(text))) => return Ok((text, i)),
            Ok((i, Err(e))) => {
                done += 1;
                errs[i] = Some(e);
                if done >= urls.len() {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let mut parts: Vec<String> = Vec::new();
    for (i, e) in errs.iter().enumerate() {
        match e {
            Some(e) => parts.push(format!("源{}：{}", i, e)),
            None => parts.push(format!("源{}：超时", i)),
        }
    }
    let shown = 4.min(parts.len());
    let mut msg = parts[..shown].join("；");
    if parts.len() > shown {
        msg.push_str(&format!(" 等 {} 个源", parts.len()));
    }
    Err(format!("所有候选源均未取到有效内容（{}）", msg))
}

/// 抓取小文本到内存：先直连（NO_PROXY），失败或拿不到正常响应（非 200/206）时再用系统自动代理
/// （AUTOMATIC_PROXY）试一次。响应超过 `max_bytes` 或超时即报错。
fn http_get_small(url: &str, max_bytes: usize, try_ms: i32) -> Result<String, String> {
    let (clean_url, creds) = split_userinfo(url);
    let (secure, host, port, path) = parse_url(&clean_url)?;
    let direct = http_get_small_via(&host, port, &path, secure, &creds, max_bytes, try_ms, false);
    if let Ok(t) = direct {
        return Ok(t);
    }
    match http_get_small_via(&host, port, &path, secure, &creds, max_bytes, try_ms, true) {
        Ok(t) => Ok(t),
        Err(pe) => Err(format!(
            "直连失败：{}；系统代理失败：{}",
            direct.err().unwrap_or_default(),
            pe
        )),
    }
}

/// 单次小文本 GET（直连或系统自动代理），返回响应体文本；只接受 HTTP 200/206。
fn http_get_small_via(
    host: &str,
    port: u16,
    path: &str,
    secure: bool,
    creds: &Option<(String, String)>,
    max_bytes: usize,
    try_ms: i32,
    use_proxy: bool,
) -> Result<String, String> {
    let agent = wide(&format!("Zime/{}", env!("CARGO_PKG_VERSION")));
    let hostw = wide(host);
    let pathw = wide(path);
    let verb = wide("GET");
    unsafe {
        let access = if use_proxy {
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
        } else {
            WINHTTP_ACCESS_TYPE_NO_PROXY
        };
        let session = WinHttpOpen(PCWSTR(agent.as_ptr()), access, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err("WinHttpOpen 失败".into());
        }
        let t = try_ms.max(500).min(15_000);
        let _ = WinHttpSetTimeouts(session, t, t, t, t);
        let connect = WinHttpConnect(session, PCWSTR(hostw.as_ptr()), port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return Err(format!("无法连接 {}", host));
        }
        let flags = if secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let req = WinHttpOpenRequest(
            connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(pathw.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        let close_all = || {
            if !req.is_null() {
                let _ = WinHttpCloseHandle(req);
            }
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
        };
        if req.is_null() {
            close_all();
            return Err("WinHttpOpenRequest 失败".into());
        }
        if let Some((u, p)) = creds {
            let uw = wide(u);
            let pw = wide(p);
            if let Err(e) = WinHttpSetCredentials(
                req,
                WINHTTP_AUTH_TARGET_SERVER,
                WINHTTP_AUTH_SCHEME_BASIC.0,
                PCWSTR(uw.as_ptr()),
                PCWSTR(pw.as_ptr()),
                std::ptr::null_mut(),
            ) {
                close_all();
                return Err(format!("设置下载认证失败: {}", e));
            }
        }
        let r = (|| -> Result<String, String> {
            let pol: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
            let _ = WinHttpSetOption(
                Some(req as *const core::ffi::c_void),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(std::slice::from_raw_parts(&pol as *const u32 as *const u8, 4)),
            );
            WinHttpSendRequest(req, None, None, 0, 0, 0)
                .map_err(|e| format!("发送请求失败: {}", e))?;
            WinHttpReceiveResponse(req, std::ptr::null_mut())
                .map_err(|e| format!("等待响应失败: {}", e))?;
            let mut status: u32 = 0;
            let mut len = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut core::ffi::c_void),
                &mut len,
                std::ptr::null_mut(),
            );
            if status != 200 && status != 206 {
                return Err(format!("服务器返回 HTTP {}", status));
            }
            let mut out: Vec<u8> = Vec::new();
            let mut chunk = [0u8; 16 * 1024];
            loop {
                let mut n: u32 = 0;
                match WinHttpReadData(
                    req,
                    chunk.as_mut_ptr() as *mut core::ffi::c_void,
                    chunk.len() as u32,
                    &mut n,
                ) {
                    Ok(()) if n == 0 => break,
                    Ok(()) => {
                        if out.len() + n as usize > max_bytes {
                            return Err(format!("响应超过 {} 字节上限", max_bytes));
                        }
                        out.extend_from_slice(&chunk[..n as usize]);
                    }
                    Err(e) => return Err(format!("读取响应失败: {}", e)),
                }
            }
            String::from_utf8(out).map_err(|_| "响应不是 UTF-8 文本".to_string())
        })();
        close_all();
        r
    }
}

// ---------- OpenAI 兼容适配器 ----------

pub struct OpenAiCompat {
    cfg: CloudConfig,
    endpoint: String,
}

impl OpenAiCompat {
    pub fn new(cfg: &CloudConfig) -> Result<Self, String> {
        cfg.validate()?;
        let base = cfg.base_url.trim().trim_end_matches('/');
        let endpoint = if base.ends_with("/audio/transcriptions") {
            base.to_string()
        } else {
            format!("{}/audio/transcriptions", base)
        };
        Ok(OpenAiCompat { cfg: cfg.clone(), endpoint })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    fn build_multipart(&self, wav: &[u8]) -> (String, Vec<u8>) {
        let boundary = format!("----ZimeVoice{}", std::process::id());
        let mut b = Vec::with_capacity(wav.len() + 1024);
        b.extend_from_slice(
            format!(
                "--{b}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{}\r\n",
                self.cfg.model.trim(),
                b = boundary
            )
            .as_bytes(),
        );
        b.extend_from_slice(
            format!(
                "--{b}\r\nContent-Disposition: form-data; name=\"response_format\"\r\n\r\njson\r\n",
                b = boundary
            )
            .as_bytes(),
        );
        b.extend_from_slice(
            format!(
                "--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n",
                b = boundary
            )
            .as_bytes(),
        );
        b.extend_from_slice(wav);
        b.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());
        (format!("multipart/form-data; boundary={}", boundary), b)
    }
}

impl AsrBackend for OpenAiCompat {
    fn name(&self) -> &'static str {
        "openai"
    }

    fn transcribe(&self, samples: &[f32]) -> Result<String, String> {
        if samples.is_empty() {
            return Ok(String::new());
        }
        let wav = wav_16k_pcm16(samples);
        let (ctype, body) = self.build_multipart(&wav);
        let headers = format!(
            "Content-Type: {}\r\nAuthorization: Bearer {}\r\nAccept: application/json\r\n",
            ctype,
            self.cfg.api_key.trim()
        );
        let timeout = if self.cfg.timeout_ms == 0 { 30_000 } else { self.cfg.timeout_ms };
        let (status, resp) = http_post(&self.endpoint, &headers, &body, timeout)?;
        if !(200..300).contains(&status) {
            return Err(format!("云端返回 HTTP {}: {}", status, clip(&resp)));
        }
        let text = parse_openai_text(&resp)?;
        Ok(text.trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_parse_cases() {
        assert_eq!(
            parse_url("https://api.example.com/v1").unwrap(),
            (true, "api.example.com".into(), 443, "/v1".into())
        );
        assert_eq!(
            parse_url("http://127.0.0.1:8080").unwrap(),
            (false, "127.0.0.1".into(), 8080, "/".into())
        );
        assert_eq!(
            parse_url("http://localhost:9/v1/audio/transcriptions?x=1").unwrap(),
            (false, "localhost".into(), 9, "/v1/audio/transcriptions?x=1".into())
        );
        assert!(parse_url("ftp://x").is_err());
        assert!(parse_url("http://:80").is_err());
    }

    #[test]
    fn userinfo_split_cases() {
        // 普通 URL：无凭据
        let (u, c) = split_userinfo("https://cloud.example.com/dav/a.zip");
        assert_eq!(u, "https://cloud.example.com/dav/a.zip");
        assert!(c.is_none());
        // 带账号密码（邮箱 %40 解码）
        let (u, c) = split_userinfo("https://a%40b.com:p%3Ass@cloud.example.com:8443/dav/x.zip?q=1");
        assert_eq!(u, "https://cloud.example.com:8443/dav/x.zip?q=1");
        assert_eq!(c, Some(("a@b.com".into(), "p:ss".into())));
        // 只有账号
        let (_, c) = split_userinfo("http://user@host/x");
        assert_eq!(c, Some(("user".into(), String::new())));
        // @ 在路径里不算凭据
        let (u, c) = split_userinfo("https://host/a@b");
        assert_eq!(u, "https://host/a@b");
        assert!(c.is_none());
    }

    #[test]
    fn json_text_field() {
        assert_eq!(parse_openai_text(r#"{"text":"你好，世界"}"#).unwrap(), "你好，世界");
        assert_eq!(
            parse_openai_text(r#"{"text": "a\"b\\c\nd"}"#).unwrap(),
            "a\"b\\c\nd"
        );
        assert_eq!(parse_openai_text(r#"{"text":"\u4f60\u597d"}"#).unwrap(), "你好");
        assert_eq!(parse_openai_text(r#"{"text":"\ud83d\ude00"}"#).unwrap(), "😀");
        assert!(parse_openai_text(r#"{"error":"x"}"#).is_err());
    }

    #[test]
    fn wav_header_ok() {
        let w = wav_16k_pcm16(&[0.0, 0.5, -0.5]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
        assert_eq!(w.len(), 50);
    }

    #[test]
    fn dpapi_roundtrip() {
        let blob = dpapi_protect("sk-test-1234").unwrap();
        assert!(!blob.is_empty());
        assert_ne!(&blob[..], b"sk-test-1234");
        assert_eq!(dpapi_unprotect(&blob).unwrap(), "sk-test-1234");
        assert!(dpapi_unprotect(&[1, 2, 3, 4]).is_err());
    }

    #[test]
    fn cloud_config_validate() {
        let mut c = CloudConfig::default();
        assert!(c.validate().is_err());
        c = CloudConfig::new("openai", "https://api.example.com/v1", "whisper-1", "sk-x");
        assert!(c.validate().is_ok());
        assert_eq!(
            OpenAiCompat::new(&c).unwrap().endpoint(),
            "https://api.example.com/v1/audio/transcriptions"
        );
        c.base_url = "https://api.example.com/v1/audio/transcriptions".into();
        assert_eq!(
            OpenAiCompat::new(&c).unwrap().endpoint(),
            "https://api.example.com/v1/audio/transcriptions"
        );
    }

    /// 本地 HTTP 服务模拟「首次响应带 Content-Length 但只发一半就断开」，
    /// 验证 http_get_to_file 会按已落盘字节发 Range 续传、拼回完整文件。
    #[test]
    fn http_get_to_file_resumes_with_range_after_truncated_body() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let total = 200_000usize;
        let cut = 80_000usize;
        let body: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let reqs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let reqs2 = reqs.clone();
        let body2 = body.clone();
        std::thread::spawn(move || {
            for _ in 0..8 {
                let Ok((mut s, _)) = listener.accept() else { break };
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let mut buf = Vec::new();
                let mut tmp = [0u8; 512];
                loop {
                    match s.read(&mut tmp) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&tmp[..n]);
                            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req = String::from_utf8_lossy(&buf).to_string();
                let start = req.lines().find_map(|l| {
                    let l = l.trim();
                    if l.to_ascii_lowercase().starts_with("range:") {
                        l.split("bytes=")
                            .nth(1)
                            .and_then(|r| r.split('-').next())
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    } else {
                        None
                    }
                });
                reqs2.lock().unwrap().push(req);
                if let Some(st) = start.filter(|st| *st > 0 && *st < body2.len()) {
                    let rem = &body2[st..];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                        rem.len(),
                        st,
                        body2.len() - 1,
                        body2.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    let _ = s.write_all(rem);
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body2.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    // 有 Content-Length 但只发一部分就关闭连接（模拟代理/CDN 断流）
                    let _ = s.write_all(&body2[..cut.min(body2.len())]);
                }
                let _ = s.flush();
            }
        });

        let dir = std::env::temp_dir().join(format!("zime_cloud_resume_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let dst = dir.join("resume.bin");
        let _ = std::fs::remove_file(&dst);
        let url = format!("http://127.0.0.1:{}/pkg.bin", port);
        let got = http_get_to_file(&url, &dst, &|_g, _t| {}).unwrap();
        assert_eq!(got as usize, total);
        let data = std::fs::read(&dst).unwrap();
        assert_eq!(data.len(), total);
        assert!(data == body, "续传后文件内容应与原文件一致");
        let all = reqs.lock().unwrap();
        assert!(all.len() >= 2, "应至少请求两次（首次断流 + 续传），实际 {}", all.len());
        assert!(
            all.iter().any(|r| r.to_ascii_lowercase().contains(&format!("range: bytes={}-", cut))),
            "续传请求应带 Range: bytes={}-，实际请求：{:?}",
            cut,
            &*all
        );
        let _ = std::fs::remove_file(&dst);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 本地 HTTP 服务发 200 + 部分字节后一直不关连接（模拟下载中途卡死/停滞到 0 字节每秒）：
    /// http_get_to_file_bounded 必须在接收超时内报错返回并自动换源，绝不能无限挂住。
    #[test]
    fn http_get_to_file_bounded_stalls_then_errs() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for _ in 0..12 {
                let Ok((mut s, _)) = listener.accept() else { break };
                // 每个连接单独处理：否则首个卡住的连接会挡住后续连接
                std::thread::spawn(move || {
                    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    let mut buf = [0u8; 1024];
                    let _ = s.read(&mut buf);
                    let hdr =
                        "HTTP/1.1 200 OK\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\n";
                    let _ = s.write_all(hdr.as_bytes());
                    let _ = s.write_all(&vec![7u8; 8192]);
                    let _ = s.flush();
                    // 故意不关连接、不再发数据：模拟源头卡死
                    std::thread::sleep(std::time::Duration::from_secs(6));
                });
            }
        });
        let dir = std::env::temp_dir().join(format!("zime_cloud_bounded_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let dst = dir.join("stall.bin");
        let _ = std::fs::remove_file(&dst);
        let url = format!("http://127.0.0.1:{}/stall.bin", port);
        let t0 = std::time::Instant::now();
        let r = http_get_to_file_bounded(&url, &dst, &|_g, _t| {}, 1500, 6000);
        let el = t0.elapsed();
        assert!(r.is_err(), "停滞的下载应报错返回，实际 {:?}", r);
        // 注：WinHTTP 接收超时的实际触发点可能晚于设定值（本机实测约 8s 内返回），
        // 关键是它一定会报错返回而不是无限挂住，调用方随后自动换下一个源。
        assert!(
            el.as_secs_f64() < 10.0,
            "停滞检测应在数秒内返回，实际耗时 {:.2}s，err={:?}",
            el.as_secs_f64(),
            r
        );
        let _ = std::fs::remove_file(&dst);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 检查更新等多源竞速：空候选列表直接报错；所有源都失败时错误信息按源逐条汇总，
    /// 不能只报「全部失败」而吞掉每个源的原因。
    #[test]
    fn http_get_text_first_reports_each_failed_source() {
        let r = http_get_text_first(&[], 1024, |_t: &str| -> Result<(), String> { Ok(()) }, 500, 1000);
        assert!(r.is_err(), "没有任何候选源时必须报错");

        let urls = vec![
            "http://127.0.0.1:1/manifest.txt".to_string(),
            "not-a-url".to_string(),
        ];
        let e = http_get_text_first(&urls, 1024, |_t: &str| -> Result<(), String> { Ok(()) }, 500, 3000)
            .expect_err("所有源都不可达时必须报错");
        assert!(e.contains("源0"), "错误信息应包含源0：{}", e);
        assert!(e.contains("源1"), "错误信息应包含源1：{}", e);
    }

    /// 多源竞速：先返回但内容不合法的源被 accept 拒绝后，必须继续等到合法源并返回其下标。
    #[test]
    fn http_get_text_first_skips_rejected_source_and_picks_valid() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let serve = |body: &'static str| -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for _ in 0..8 {
                    let Ok((mut s, _)) = listener.accept() else { break };
                    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    let mut buf = [0u8; 1024];
                    let _ = s.read(&mut buf);
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    let _ = s.write_all(body.as_bytes());
                    let _ = s.flush();
                }
            });
            format!("http://127.0.0.1:{}/manifest.txt", port)
        };
        let bad = serve("not-a-manifest");
        let good = serve("version=9.9.9\nfile=a.exe\nsha256=abc\nsize=1\n");
        let urls = vec![bad, good];
        let (text, idx) = http_get_text_first(
            &urls,
            4096,
            |t: &str| -> Result<(), String> {
                if t.starts_with("version=") {
                    Ok(())
                } else {
                    Err("不是合法清单".into())
                }
            },
            2000,
            6000,
        )
        .expect("坏源被拒后应取到合法源");
        assert_eq!(idx, 1, "应返回合法源的下标");
        assert!(text.starts_with("version=9.9.9"));
    }
}
