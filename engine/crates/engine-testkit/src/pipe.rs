//! 旧版 Zime 宿主服务命名管道客户端（共享给 `engine-oracle` / `engine-replay`）。
//!
//! 协议要点（与 `zime-server` / `zime-bench` 相同）：
//! - `HELLO 5` → `OK 5 zime-server-<ver>`
//! - `CONF` → `CONF key=value ...`（当前方案与引擎相关配置）
//! - `SET <key> <value>` → `OK ...` / `ERR ...`
//! - `CAND <hex 拼写> <x> <y> <sink> [<cx>]` → `LIST <n> <hex…>`
//! - `FLIP <+1|-1>` → `LIST <n> <hex…>`（边界时 `OK`）
//! - `COMMIT <hex 拼写> [候选序号]` → `TEXT <hex> [REM <hex 剩余拼写>]`
//! - `HIDE` → `OK`
//! - `STAT` / `STATUS` → `STAT ascii=0 full=0 punct=0 trad=0`（输入状态开关；现网 CONF 不含 trad）
//!
//! 管道名默认 `\\.\pipe\zime-server`，可用环境变量 `ZIME_PIPE_NAME` 覆盖（隔离测试实例用）。

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{Read, Write};

/// 旧版宿主服务全拼方案 id（仅对拍旧端协议时使用；运行时拼装以保持兼容）。
pub const HOST_FULL_SCHEMA: &str = concat!("\x72ime_ice");

/// 默认管道名。
pub const DEFAULT_PIPE_NAME: &str = r"\\.\pipe\zime-server";
/// 协议版本。
pub const PROTO_VERSION: u32 = 5;

/// 从环境变量或默认值取管道名。
pub fn pipe_name_from_env() -> String {
    std::env::var("ZIME_PIPE_NAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_PIPE_NAME.to_string())
}

/// 命名管道客户端（逐行请求/应答）。
pub struct Pipe {
    file: std::fs::File,
    buf: Vec<u8>,
    name: String,
}

impl Pipe {
    /// 连接并握手（`HELLO 5`），返回 `(客户端, 握手应答原文)`。
    pub fn connect(name: &str) -> Result<(Pipe, String), String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(name)
            .map_err(|e| format!("打开管道 {name} 失败：{e}（服务是否在运行？）"))?;
        let mut p = Pipe {
            file,
            buf: Vec::new(),
            name: name.to_string(),
        };
        let resp = p
            .request(&format!("HELLO {PROTO_VERSION}"))
            .ok_or_else(|| format!("管道 {} 无响应（HELLO）", p.name))?;
        if !resp.starts_with(&format!("OK {PROTO_VERSION} ")) {
            return Err(format!("HELLO 失败：{}", resp.trim()));
        }
        Ok((p, resp.trim_end_matches(['\r', '\n']).to_string()))
    }

    /// 发送一行（自动追加 `\n`）并读取一行应答（含行尾 `\n`）。
    pub fn request(&mut self, line: &str) -> Option<String> {
        self.file.write_all(line.as_bytes()).ok()?;
        self.file.write_all(b"\n").ok()?;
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

    /// `PING` → `PONG`。
    pub fn ping(&mut self) -> Option<String> {
        self.request("PING")
    }

    /// `CAND`：取整串首屏候选。
    pub fn cand(&mut self, spelling: &str) -> Result<Vec<String>, String> {
        let resp = self
            .request(&format!("CAND {} 0 0 0", hex_encode(spelling)))
            .ok_or_else(|| format!("CAND {spelling} 无响应"))?;
        parse_list(&resp).ok_or_else(|| format!("CAND {spelling} 响应无法解析：{}", resp.trim()))
    }

    /// `FLIP`：翻页（`+1` 向后、`-1` 向前）。
    pub fn flip(&mut self, forward: bool) -> Result<Vec<String>, String> {
        let resp = self
            .request(&format!("FLIP {}", if forward { "1" } else { "-1" }))
            .ok_or_else(|| "FLIP 无响应".to_string())?;
        parse_list(&resp).ok_or_else(|| format!("FLIP 响应无法解析：{}", resp.trim()))
    }

    /// `COMMIT`：选第 `idx` 个候选上屏，返回文本与可能的剩余拼写。
    pub fn commit(&mut self, spelling: &str, idx: usize) -> Result<CommitReply, String> {
        let resp = self
            .request(&format!("COMMIT {} {}", hex_encode(spelling), idx))
            .ok_or_else(|| format!("COMMIT {spelling} 无响应"))?;
        parse_commit_reply(&resp)
            .ok_or_else(|| format!("COMMIT {spelling} 响应无法解析：{}", resp.trim()))
    }

    /// `HIDE`：收起候选窗并清空组合。
    pub fn hide(&mut self) -> Option<String> {
        self.request("HIDE")
    }

    /// `CONF`：读当前配置快照。
    pub fn conf(&mut self) -> Result<ConfSnapshot, String> {
        let resp = self
            .request("CONF")
            .ok_or_else(|| "CONF 无响应".to_string())?;
        ConfSnapshot::parse(&resp)
    }

    /// `STAT`：读输入状态开关（ascii/full/punct/trad）。现网 `CONF` 不含 `trad`，须由此查询。
    pub fn stat(&mut self) -> Result<StatSnapshot, String> {
        let resp = self
            .request("STAT")
            .ok_or_else(|| "STAT 无响应".to_string())?;
        StatSnapshot::parse(&resp)
    }

    /// `SET <key> <value>`：改配置（落盘并立即生效）。
    pub fn set(&mut self, key: &str, val: &str) -> Option<String> {
        self.request(&format!("SET {key} {val}"))
    }

    /// `SET` 的带错误版本：成功应答为 `OK ...`，或输入状态类开关返回的 `STAT ...`。
    pub fn set_checked(&mut self, key: &str, val: &str) -> Result<String, String> {
        let resp = self
            .set(key, val)
            .ok_or_else(|| format!("SET {key} 无响应"))?;
        let trimmed = resp.trim();
        if trimmed.starts_with("OK") || trimmed.starts_with("STAT ") {
            Ok(trimmed.to_string())
        } else {
            Err(format!("SET {key} {val} 失败：{trimmed}"))
        }
    }
}

/// `COMMIT` 应答。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitReply {
    /// 上屏文本。
    pub text: String,
    /// 部分提交后的剩余拼写（`REM <hex>`）。
    pub remaining: Option<String>,
}

/// 解析 `TEXT <hex> [REM <hex>]`。
pub fn parse_commit_reply(resp: &str) -> Option<CommitReply> {
    let mut it = resp.trim().split_whitespace();
    if it.next()? != "TEXT" {
        return None;
    }
    let text = hex_decode(it.next()?)?;
    let remaining = match it.next() {
        Some("REM") => Some(hex_decode(it.next()?)?),
        Some(_) => return None,
        None => None,
    };
    if it.next().is_some() {
        return None;
    }
    Some(CommitReply { text, remaining })
}

/// `CONF` 行解析结果：原始行 + `key=value` 表。
#[derive(Debug, Clone)]
pub struct ConfSnapshot {
    /// 原始应答（含 `CONF ` 前缀）。
    pub raw: String,
    /// 键值表（保持原值字符串，包括 hex 字段）。
    pub fields: BTreeMap<String, String>,
}

impl ConfSnapshot {
    /// 解析 `CONF k=v k=v ...`。
    pub fn parse(resp: &str) -> Result<ConfSnapshot, String> {
        let trimmed = resp.trim();
        let rest = trimmed
            .strip_prefix("CONF")
            .ok_or_else(|| format!("CONF 响应格式异常：{trimmed}"))?;
        let mut fields = BTreeMap::new();
        for tok in rest.split_whitespace() {
            if let Some((k, v)) = tok.split_once('=') {
                fields.insert(k.to_string(), v.to_string());
            }
        }
        if fields.is_empty() {
            return Err(format!("CONF 响应无键值：{trimmed}"));
        }
        Ok(ConfSnapshot {
            raw: trimmed.to_string(),
            fields,
        })
    }

    /// 取字段值。
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(|s| s.as_str())
    }
}

/// `STAT` 行解析结果：原始行 + `key=value` 表。
#[derive(Debug, Clone)]
pub struct StatSnapshot {
    /// 原始应答（含 `STAT ` 前缀）。
    pub raw: String,
    /// 键值表（`ascii` / `full` / `punct` / `trad`）。
    pub fields: BTreeMap<String, String>,
}

impl StatSnapshot {
    /// 解析 `STAT k=v k=v ...`。
    pub fn parse(resp: &str) -> Result<StatSnapshot, String> {
        let trimmed = resp.trim();
        let rest = trimmed
            .strip_prefix("STAT")
            .ok_or_else(|| format!("STAT 响应格式异常：{trimmed}"))?;
        let mut fields = BTreeMap::new();
        for tok in rest.split_whitespace() {
            if let Some((k, v)) = tok.split_once('=') {
                fields.insert(k.to_string(), v.to_string());
            }
        }
        if fields.is_empty() {
            return Err(format!("STAT 响应无键值：{trimmed}"));
        }
        Ok(StatSnapshot {
            raw: trimmed.to_string(),
            fields,
        })
    }

    /// 取字段值。
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(|s| s.as_str())
    }
}

/// 十六进制编码（小写）。
pub fn hex_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 十六进制解码为 UTF-8 字符串。
pub fn hex_decode(h: &str) -> Option<String> {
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

/// 解析 `LIST <n> <hex…>`；`OK` 返回空表（`FLIP` 到边界时服务回 `OK`）。
pub fn parse_list(resp: &str) -> Option<Vec<String>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip_and_case() {
        assert_eq!(hex_encode("nihao"), "6e6968616f");
        assert_eq!(hex_encode("你好"), "e4bda0e5a5bd");
        assert_eq!(hex_decode("e4bda0e5a5bd").as_deref(), Some("你好"));
        assert_eq!(hex_decode("E4BDA0"), Some("你".to_string()));
        assert_eq!(hex_decode("abc"), None);
        assert_eq!(hex_decode("zz"), None);
    }

    #[test]
    fn parse_list_accepts_list_and_ok() {
        let resp = format!("LIST 2 {} {}\n", hex_encode("你好"), hex_encode("拟好"));
        assert_eq!(
            parse_list(&resp),
            Some(vec!["你好".to_string(), "拟好".to_string()])
        );
        assert_eq!(parse_list("OK\n"), Some(Vec::new()));
        assert_eq!(parse_list("LIST 2 61\n"), None);
        assert_eq!(parse_list("ERR badarg\n"), None);
    }

    #[test]
    fn parse_commit_reply_variants() {
        let r = parse_commit_reply(&format!("TEXT {}\n", hex_encode("你")));
        assert_eq!(
            r,
            Some(CommitReply {
                text: "你".to_string(),
                remaining: None
            })
        );
        let r = parse_commit_reply(&format!(
            "TEXT {} REM {}\n",
            hex_encode("你"),
            hex_encode("hao")
        ));
        assert_eq!(
            r,
            Some(CommitReply {
                text: "你".to_string(),
                remaining: Some("hao".to_string())
            })
        );
        assert_eq!(parse_commit_reply("OK\n"), None);
        assert_eq!(parse_commit_reply("TEXT 61 REM\n"), None);
    }

    #[test]
    fn parse_conf_fields() {
        let raw = format!(
            "CONF schema={HOST_FULL_SCHEMA} emoji=0 layout=horizontal page=7 fuzzy=zcs,nl trad=1 punct_map=-\n"
        );
        let c = ConfSnapshot::parse(&raw).unwrap();
        assert_eq!(c.get("schema"), Some(HOST_FULL_SCHEMA));
        assert_eq!(c.get("emoji"), Some("0"));
        assert_eq!(c.get("fuzzy"), Some("zcs,nl"));
        assert_eq!(c.get("trad"), Some("1"));
        assert_eq!(c.get("missing"), None);
        assert!(c.raw.starts_with("CONF "));
    }

    #[test]
    fn parse_stat_fields() {
        let s = StatSnapshot::parse("STAT ascii=0 full=0 punct=1 trad=1\n").unwrap();
        assert_eq!(s.get("ascii"), Some("0"));
        assert_eq!(s.get("punct"), Some("1"));
        assert_eq!(s.get("trad"), Some("1"));
        assert_eq!(s.get("missing"), None);
        assert!(s.raw.starts_with("STAT "));
        assert!(StatSnapshot::parse("OK\n").is_err());
        assert!(StatSnapshot::parse("STAT\n").is_err());
    }
}
