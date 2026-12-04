//! wieen — the Rust host of the Wieen injector.
//!
//! Talks to the C agent over its UNIX socket.  It compiles the snippet on this
//! side (the client ships only the Luau VM), sends the chunk as a frame and
//! serves everything the running chunk asks for through `\x00<name>:` markers:
//! HTTP, files of the workspace, clipboard, assets, keyboard and mouse.
//!
//! The prelude and the BOOTSTRAP come straight from the original client, byte
//! for byte, so a script sees exactly the same environment as before.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use wieen_compiler::{compile_client, compile_via_tool, CompileOptions};
use wieen_proto::marker::HostRequest;
use wieen_proto::{frame, FrameDecoder};

const BOOTSTRAP: &str = include_str!("../assets/boot.luau");
const FILES_PRELUDE_BODY: &str = include_str!("../assets/files_prelude_body.luau");

const APP_ID: &str = "org.vinegarhq.Sober";
const FETCH_LIMIT: usize = 8 * 1024 * 1024;
const SNAPSHOT_FILE_LIMIT: usize = 2 * 1024 * 1024;
const SNAPSHOT_TOTAL_LIMIT: usize = 8 * 1024 * 1024;

// ----------------------------------------------------------------- paths

fn data_dir() -> PathBuf {
    PathBuf::from(env::var("HOME").unwrap_or_else(|_| ".".into()))
        .join(".var")
        .join("app")
        .join(APP_ID)
        .join("data")
}

fn wieen_dir() -> PathBuf {
    let d = data_dir().join("wieen");
    fs::create_dir_all(&d).ok();
    d
}

fn socket_path() -> PathBuf {
    if let Ok(p) = env::var("WIEEN_SOCKET") {
        PathBuf::from(p)
    } else {
        wieen_dir().join("wieen.sock")
    }
}

fn content_dir() -> PathBuf {
    data_dir().join("sober").join("assets").join("content")
}

fn workspace() -> PathBuf {
    let root = wieen_dir().join("workspace");
    fs::create_dir_all(&root).ok();
    root
}

fn workspace_path(raw: &str) -> Result<PathBuf, String> {
    let root = workspace();
    let cleaned = raw.replace('\\', "/");
    let cleaned = cleaned.trim_start_matches('/');
    if cleaned.is_empty() {
        return Ok(root);
    }
    if cleaned.split('/').any(|s| s == "..") {
        return Err("the path leaves the workspace".into());
    }
    Ok(root.join(cleaned))
}

// ---------------------------------------------------------- lua literals

fn lua_literal(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 2 + 2);
    out.push('"');
    for &b in data {
        match b {
            0x22 => out.push_str("\\\""),
            0x5C => out.push_str("\\\\"),
            0x0A => out.push_str("\\n"),
            32..=126 => out.push(b as char),
            _ => out.push_str(&format!("\\{:03}", b)),
        }
    }
    out.push('"');
    out
}

fn lua_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 32 || (c as u32) == 127 => {
                out.push_str(&format!("\\{:03}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn is_text(data: &[u8]) -> bool {
    !data.contains(&0) && std::str::from_utf8(data).is_ok()
}

fn lua_text_chunk(data: &[u8]) -> String {
    let mut level = 0;
    while {
        let mut pat = vec![b']'];
        pat.extend(std::iter::repeat(b'=').take(level));
        pat.push(b']');
        data.windows(pat.len()).any(|w| w == pat.as_slice())
    } {
        level += 1;
    }
    let eq = "=".repeat(level);
    format!(
        "return [{0}[\n{1}]{0}]",
        eq,
        String::from_utf8_lossy(data)
    )
}

fn lua_bytes_chunk(data: &[u8]) -> String {
    format!("return {}", lua_literal(data))
}

enum Value {
    Nil,
    Bool(bool),
    Str(String),
    List(Vec<String>),
}

fn lua_value(v: Value) -> String {
    match v {
        Value::Nil => "nil".into(),
        Value::Bool(true) => "true".into(),
        Value::Bool(false) => "false".into(),
        Value::Str(s) => lua_quote(&s),
        Value::List(items) => {
            let inner: Vec<String> = items.iter().map(|s| lua_quote(s)).collect();
            format!("{{{}}}", inner.join(","))
        }
    }
}

// -------------------------------------------------------------- snapshot

fn snapshot() -> (PathBuf, Vec<(String, Vec<u8>)>, BTreeSet<String>) {
    let root = workspace();
    let mut files = Vec::new();
    let mut dirs = BTreeSet::new();
    let mut total = 0usize;

    fn walk(
        base: &Path,
        root: &Path,
        files: &mut Vec<(String, Vec<u8>)>,
        dirs: &mut BTreeSet<String>,
        total: &mut usize,
    ) {
        let rel_base = base
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if !rel_base.is_empty() {
            dirs.insert(rel_base.clone());
        }
        let rd = match fs::read_dir(base) {
            Ok(rd) => rd,
            Err(_) => return,
        };
        let mut names: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        names.sort();
        for path in names {
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(&path, root, files, dirs, total);
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let size = meta.len() as usize;
            if size > SNAPSHOT_FILE_LIMIT || *total + size > SNAPSHOT_TOTAL_LIMIT {
                continue;
            }
            let data = match fs::read(&path) {
                Ok(d) => d,
                Err(_) => continue,
            };
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let rel = if rel_base.is_empty() {
                name
            } else {
                format!("{}/{}", rel_base, name)
            };
            *total += data.len();
            files.push((rel, data));
        }
    }

    walk(&root, &root, &mut files, &mut dirs, &mut total);
    (root, files, dirs)
}

fn files_table_lua() -> String {
    let (_, files, _) = snapshot();
    let inner: Vec<String> = files
        .iter()
        .map(|(rel, data)| {
            format!(
                "[{}]={}",
                lua_literal(rel.as_bytes()),
                lua_literal(data)
            )
        })
        .collect();
    format!("{{{}}}", inner.join(","))
}

fn files_prelude() -> String {
    let (root, files, dirs) = snapshot();
    let root_lit = lua_literal(format!("{}/", root.display()).as_bytes());
    let files_lit: Vec<String> = files
        .iter()
        .map(|(rel, data)| format!("[{}]={}", lua_literal(rel.as_bytes()), lua_literal(data)))
        .collect();
    let dirs_lit: Vec<String> = dirs
        .iter()
        .map(|d| format!("[{}]=true", lua_literal(d.as_bytes())))
        .collect();

    let files = files_lit.join(",");
    let dirs = dirs_lit.join(",");
    let t = FILES_PRELUDE_BODY;
    let mut out = String::with_capacity(t.len());
    let mut idx = 0;
    while idx < t.len() {
        let rest = &t[idx..];
        if let Some(r) = rest.strip_prefix("%ROOT%") {
            out.push_str(&root_lit);
            idx = t.len() - r.len();
            continue;
        }
        if let Some(r) = rest.strip_prefix("%FILES%") {
            out.push_str(&files);
            idx = t.len() - r.len();
            continue;
        }
        if let Some(r) = rest.strip_prefix("%DIRS%") {
            out.push_str(&dirs);
            idx = t.len() - r.len();
            continue;
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        idx += ch.len_utf8();
    }
    out
}

// ---------------------------------------------------------- prelude cache

/// A cheap signature of the workspace, from metadata only (no file reads):
/// the paths, sizes and modification times of every regular file.
fn workspace_sig() -> u64 {
    fn walk(base: &Path, root: &Path, parts: &mut Vec<String>) {
        let rel_base = base
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let rd = match fs::read_dir(base) {
            Ok(r) => r,
            Err(_) => return,
        };
        let mut names: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        names.sort();
        for path in names {
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(&path, root, parts);
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let rel = if rel_base.is_empty() {
                name
            } else {
                format!("{}/{}", rel_base, name)
            };
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            parts.push(format!("{}\t{}\t{}", rel, meta.len(), mtime));
        }
    }
    let root = workspace();
    let mut parts = Vec::new();
    walk(&root, &root, &mut parts);
    parts.sort();
    fnv1a(parts.join("\n").as_bytes())
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn prelude_cache_path() -> PathBuf {
    wieen_dir().join("prelude_cache.luau")
}

/// The file-functions prelude, cached on disk and rebuilt only when the
/// workspace signature changes. The cache stores the signature as its first
/// line, so a stale cache is detected without rebuilding the Lua literals.
/// The returned text is byte-identical to `files_prelude()`.
fn files_prelude_cached() -> String {
    let sig = workspace_sig();
    let path = prelude_cache_path();
    if let Ok(text) = fs::read_to_string(&path) {
        if let Some((head, body)) = text.split_once('\n') {
            if head == format!("{:#018x}", sig) {
                return body.to_string();
            }
        }
    }
    let body = files_prelude();
    let _ = fs::write(&path, format!("{:#018x}\n{}", sig, body));
    body
}

// ------------------------------------------------------------- file ops

fn file_op(op: &str, raw_path: &str, data: &[u8]) -> Result<Value, String> {
    let path = workspace_path(raw_path)?;
    match op {
        "write" => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).ok();
            }
            fs::write(&path, data).map_err(|e| e.to_string())?;
            Ok(Value::Nil)
        }
        "append" => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).ok();
            }
            let mut f = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| e.to_string())?;
            f.write_all(data).map_err(|e| e.to_string())?;
            Ok(Value::Nil)
        }
        "read" => {
            if !path.is_file() {
                return Err(format!("no such file: {raw_path}"));
            }
            let data = fs::read(&path).map_err(|e| e.to_string())?;
            Ok(Value::Str(String::from_utf8_lossy(&data).to_string()))
        }
        "isfile" => Ok(Value::Bool(path.is_file())),
        "isfolder" => Ok(Value::Bool(path.is_dir())),
        "makefolder" => {
            fs::create_dir_all(&path).map_err(|e| e.to_string())?;
            Ok(Value::Nil)
        }
        "delfile" => {
            let _ = fs::remove_file(&path);
            Ok(Value::Nil)
        }
        "delfolder" => {
            let _ = fs::remove_dir_all(&path);
            Ok(Value::Nil)
        }
        "listfiles" => {
            if !path.is_dir() {
                return Ok(Value::List(Vec::new()));
            }
            let mut items: Vec<String> = fs::read_dir(&path)
                .map_err(|e| e.to_string())?
                .filter_map(|e| e.ok())
                .map(|e| e.path().to_string_lossy().to_string())
                .collect();
            items.sort();
            Ok(Value::List(items))
        }
        other => Err(format!("unknown file operation: {other}")),
    }
}

fn flush_op(payload: &[u8]) {
    let mut index = 0usize;
    let read_number = |payload: &[u8], index: &mut usize| -> Result<usize, String> {
        let start = *index;
        while *index < payload.len() && payload[*index].is_ascii_digit() {
            *index += 1;
        }
        if start == *index || *index >= payload.len() || payload[*index] != 0x1f {
            return Err("the flush payload is broken".into());
        }
        let value: usize = std::str::from_utf8(&payload[start..*index])
            .map_err(|_| "the flush payload is broken".to_string())?
            .parse()
            .map_err(|_| "the flush payload is broken".to_string())?;
        *index += 1;
        Ok(value)
    };

    while index < payload.len() {
        let kind = payload[index];
        index += 1;
        if index >= payload.len() || payload[index] != 0x1f {
            return;
        }
        index += 1;
        let name_len = match read_number(payload, &mut index) {
            Ok(n) => n,
            Err(_) => return,
        };
        let name_end = match index.checked_add(name_len) {
            Some(e) if e <= payload.len() => e,
            _ => return,
        };
        let name = String::from_utf8_lossy(&payload[index..name_end]).to_string();
        index = name_end;
        let data_len = match read_number(payload, &mut index) {
            Ok(n) => n,
            Err(_) => return,
        };
        let data_end = match index.checked_add(data_len) {
            Some(e) if e <= payload.len() => e,
            _ => return,
        };
        let data = payload[index..data_end].to_vec();
        index = data_end;
        let res = match kind {
            b'w' => workspace_path(&name)
                .and_then(|p| {
                    if let Some(parent) = p.parent() {
                        fs::create_dir_all(parent).ok();
                    }
                    fs::write(&p, &data).map_err(|e| e.to_string())
                }),
            b'd' => file_op("delfile", &name, b"").map(|_| ()),
            b'm' => file_op("makefolder", &name, b"").map(|_| ()),
            b'r' => file_op("delfolder", &name, b"").map(|_| ()),
            _ => Err(format!("unknown flush entry: {}", kind as char)),
        };
        if let Err(e) = res {
            eprintln!("wieen: skipped a pending write {:?}: {e}", name);
        }
    }
}

// ------------------------------------------------------------ networking

fn curl() -> &'static str {
    "curl"
}

fn fetch_link(url: &str) -> Result<Vec<u8>, String> {
    let out = Command::new(curl())
        .args(["-sS", "-L", "--max-time", "20", "-A", "wieen"])
        .arg("--max-filesize")
        .arg(FETCH_LIMIT.to_string())
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "fetch failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    if out.stdout.len() > FETCH_LIMIT {
        return Err(format!("the link is bigger than {FETCH_LIMIT} bytes"));
    }
    if out.stdout.iter().all(|b| b.is_ascii_whitespace()) {
        return Err("the link is empty".into());
    }
    Ok(out.stdout)
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn http_request(options: &str) -> String {
    // options is a Python-style dict repr forwarded by a script; we parse the
    // minimal shape the client sends: a JSON object.
    let parsed = parse_request_options(options);
    let url = parsed.0;
    let method = if parsed.1.is_empty() { "GET".into() } else { parsed.1.to_uppercase() };
    let headers = parsed.2;
    let body = parsed.3;

    if url.is_empty() {
        return error_json("the Url is empty");
    }

    let mut hdr_file = std::env::temp_dir();
    hdr_file.push(format!("wieen-hdr-{}", std::process::id()));
    let mut body_file = std::env::temp_dir();
    body_file.push(format!("wieen-body-{}", std::process::id()));
    let body_in = if body.is_empty() {
        None
    } else {
        let mut f = std::env::temp_dir();
        f.push(format!("wieen-bin-{}", std::process::id()));
        let _ = fs::write(&f, &body);
        Some(f)
    };

    let mut cmd = Command::new(curl());
    cmd.args(["-sS", "--max-time", "20", "-X", method.as_str()]);
    for (k, v) in &headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    if method != "GET" && method != "HEAD" {
        if let Some(bi) = &body_in {
            cmd.arg("--data-binary").arg(format!("@{}", bi.display()));
        }
    }
    cmd.arg("-D").arg(&hdr_file);
    cmd.arg("-o").arg(&body_file);
    cmd.arg("-w").arg("%{http_code}");
    cmd.arg(&url);
    cmd.stdin(Stdio::null());

    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => return error_json(&e.to_string()),
    };
    let code_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let code: i64 = code_str.parse().unwrap_or(0);

    if let Some(b) = &body_in {
        let _ = fs::remove_file(b);
    }
    let body_bytes = fs::read(&body_file).unwrap_or_default();
    let hdr_text = fs::read_to_string(&hdr_file).unwrap_or_default();
    let _ = fs::remove_file(&hdr_file);
    let _ = fs::remove_file(&body_file);

    if !out.status.success() && code == 0 {
        return error_json(String::from_utf8_lossy(&out.stderr).trim());
    }

    let (status_msg, hdrs) = parse_headers(&hdr_text);
    let mut headers_json = String::from("{");
    let mut first = true;
    for (k, v) in &hdrs {
        if !first {
            headers_json.push(',');
        }
        first = false;
        headers_json.push_str(&format!("\"{}\":\"{}\"", json_escape(k), json_escape(v)));
    }
    headers_json.push('}');

    let success = code < 400 && code > 0;
    format!(
        "{{\"Success\":{},\"StatusCode\":{},\"StatusMessage\":\"{}\",\"Headers\":{},\"Body\":\"{}\"}}",
        if success { "true" } else { "false" },
        code,
        json_escape(&status_msg),
        headers_json,
        json_escape(&String::from_utf8_lossy(&body_bytes))
    )
}

fn error_json(msg: &str) -> String {
    format!(
        "{{\"Success\":false,\"StatusCode\":0,\"StatusMessage\":\"{}\",\"Headers\":{{}},\"Body\":\"\"}}",
        json_escape(msg)
    )
}

fn parse_headers(text: &str) -> (String, Vec<(String, String)>) {
    // take the last header block (after the last empty line)
    let mut blocks: Vec<&str> = text.split("\r\n\r\n").collect();
    if blocks.is_empty() {
        blocks = text.split("\n\n").collect();
    }
    let last = blocks.last().copied().unwrap_or("");
    let mut status = String::new();
    let mut headers = Vec::new();
    for line in last.lines() {
        if status.is_empty() && line.starts_with("HTTP/") {
            let mut it = line.splitn(3, ' ');
            it.next();
            it.next();
            status = it.next().unwrap_or("").trim().to_string();
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    (status, headers)
}

/// Parse the request options a script sends.  The client forwards a small
/// JSON object; we read `Url`, `Method`, `Headers`, `Body` out of it without
/// pulling in a JSON crate.
fn parse_request_options(text: &str) -> (String, String, Vec<(String, String)>, Vec<u8>) {
    let mut url = String::new();
    let mut method = String::new();
    let mut headers = Vec::new();
    let mut body = String::new();

    let get = |key: &str| -> Option<String> {
        let pat = format!("\"{}\"", key);
        let idx = text.find(&pat)?;
        let after = &text[idx + pat.len()..];
        let colon = after.find(':')?;
        let rest = after[colon + 1..].trim_start();
        if rest.starts_with('"') {
            let mut out = String::new();
            let mut chars = rest[1..].chars();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => {
                        if let Some(n) = chars.next() {
                            match n {
                                'n' => out.push('\n'),
                                't' => out.push('\t'),
                                'r' => out.push('\r'),
                                other => out.push(other),
                            }
                        }
                    }
                    c => out.push(c),
                }
            }
            Some(out)
        } else {
            None
        }
    };

    if let Some(v) = get("Url") {
        url = v;
    }
    if let Some(v) = get("Method") {
        method = v;
    }
    if let Some(v) = get("Body") {
        body = v;
    }
    // headers: collect the Headers object between { ... }
    if let Some(hidx) = text.find("\"Headers\"") {
        if let Some(open) = text[hidx..].find('{') {
            let base = hidx + open + 1;
            if let Some(close) = text[base..].find('}') {
                let inner = &text[base..base + close];
                for pair in inner.split(',') {
                    if let Some((k, v)) = pair.split_once(':') {
                        let k = k.trim().trim_matches('"').trim();
                        let v = v.trim().trim_matches('"').trim();
                        if !k.is_empty() {
                            headers.push((k.to_string(), v.to_string()));
                        }
                    }
                }
            }
        }
    }

    (url, method, headers, body.into_bytes())
}

// --------------------------------------------------------------- assets

fn make_asset(name: &str, data: &[u8]) -> Result<String, String> {
    let clean = name.replace('\\', "/");
    let clean = clean.trim_start_matches('/');
    if clean.is_empty() || clean.split('/').any(|s| s == "..") {
        return Err(format!("bad asset name: {name}"));
    }
    let path = content_dir().join("wieen").join(clean);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&path, data).map_err(|e| e.to_string())?;
    Ok(format!("rbxasset://wieen/{clean}"))
}

// ---------------------------------------------------------------- input

fn vk_to_keycode(vk: u16) -> Option<u16> {
    let table: &[(u16, u16)] = &[
        (0x08, 14), (0x09, 15), (0x0D, 28), (0x10, 42), (0x11, 29), (0x12, 56),
        (0x13, 58), (0x14, 58), (0x1B, 1), (0x20, 57), (0x21, 104), (0x22, 109),
        (0x23, 107), (0x24, 102), (0x25, 105), (0x26, 103), (0x27, 106),
        (0x28, 108), (0x2D, 110), (0x2E, 111), (0x5B, 125), (0x5C, 126),
        (0x5D, 127), (0x90, 69), (0x91, 70), (0xA0, 42), (0xA1, 54), (0xA2, 29),
        (0xA3, 97), (0xA4, 56), (0xA5, 100), (0xBA, 39), (0xBB, 13), (0xBC, 51),
        (0xBD, 12), (0xBE, 52), (0xBF, 53), (0xC0, 41), (0xDB, 26), (0xDC, 43),
        (0xDD, 27), (0xDE, 40), (0x4D, 50), (0x4E, 49), (0x4F, 24), (0x50, 25),
        (0x51, 16), (0x52, 19), (0x53, 31), (0x54, 20), (0x55, 22), (0x56, 47),
        (0x57, 17), (0x58, 45), (0x59, 21), (0x5A, 44),
    ];
    if let Some(&(_, code)) = table.iter().find(|(k, _)| *k == vk) {
        return Some(code);
    }
    if (0x30..=0x39).contains(&vk) {
        return Some(2 + (vk - 0x30));
    }
    if (0x41..=0x5A).contains(&vk) {
        // A..L follow the original 30+i rule; M..Z use the shifted table, so
        // the behaviour matches the client's VK_TO_KEYCODE byte for byte
        let idx = (vk - 0x41) as usize;
        let codes = [
            30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, // A..L = 30+i
            50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44, // M..Z
        ];
        return Some(codes[idx]);
    }
    if (0x70..=0x7B).contains(&vk) {
        let f = [
            59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88,
        ];
        return Some(f[(vk - 0x70) as usize]);
    }
    None
}

fn press_key(down: bool, vk: u16) -> Result<(), String> {
    let code = vk_to_keycode(vk).ok_or_else(|| format!("no key code for {vk}"))?;
    let arg = format!("{}:{}", code, if down { 1 } else { 0 });
    let st = Command::new("ydotool")
        .args(["key", &arg])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("ydotool key failed".into());
    }
    Ok(())
}

fn move_mouse(kind: &str, x: i64, y: i64) -> Result<(), String> {
    let mut cmd = Command::new("ydotool");
    cmd.arg("mousemove");
    let xs = x.to_string();
    let ys = y.to_string();
    match kind {
        "abs" => {
            cmd.args(["--absolute", "--xpos", xs.as_str(), "--ypos", ys.as_str()]);
        }
        "rel" => {
            cmd.args(["--xpos", xs.as_str(), "--ypos", ys.as_str()]);
        }
        "wheel" => {
            cmd.args(["--wheel", "--xpos", xs.as_str(), "--ypos", ys.as_str()]);
        }
        other => return Err(format!("bad move: {other}")),
    }
    let st = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("ydotool mousemove failed".into());
    }
    Ok(())
}

fn press_button(button: &str, down: bool) -> Result<(), String> {
    let index = match button {
        "1" => 0x00u8,
        "2" => 0x01,
        "3" => 0x02,
        _ => return Err(format!("bad button: {button}")),
    };
    let code = index | if down { 0x40 } else { 0x80 };
    let st = Command::new("ydotool")
        .args(["click", &format!("0x{:02x}", code)])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("ydotool click failed".into());
    }
    Ok(())
}

fn set_clipboard(text: &str) -> Result<bool, String> {
    let data = text.as_bytes();
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    for (tool, args) in candidates {
        let mut cmd = Command::new(tool);
        cmd.args(*args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => continue,
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(data);
        }
        match child.wait() {
            Ok(st) if st.success() => return Ok(true),
            _ => continue,
        }
    }
    Err("wieen: no clipboard tool (wl-copy/xclip/xsel) available".into())
}

// -------------------------------------------------------------- compile

fn compile(source: &str, prelude: &str, opts: &CompileOptions) -> Result<Vec<u8>, String> {
    let _ = fs::create_dir_all("/tmp/opencode");

    // Phase B: the native path is the default.  Only the paths that need the
    // Luau AST (rewrite_httpget / stop_returns / split_script) go through the
    // C++ tool; everything else compiles in-process, with no process spawn.
    let needs_ast = opts.keep_upstream
        || source.contains("HttpGet")
        || source.contains("HttpPost")
        || source.len() > 8 * 1024 * 1024;

    if needs_ast {
        compile_via_tool(source, prelude, opts)
    } else {
        compile_client(source, prelude, opts)
    }
}

fn ls_opts() -> CompileOptions {
    CompileOptions { raw: false, loadstring: true, keep_upstream: false }
}

fn plain_opts() -> CompileOptions {
    CompileOptions { raw: false, loadstring: false, keep_upstream: false }
}

// ----------------------------------------------------------------- socket

#[repr(C)]
struct Timeval {
    tv_sec: i64,
    tv_usec: i64,
}

extern "C" {
    fn setsockopt(
        fd: i32,
        level: i32,
        optname: i32,
        optval: *const core::ffi::c_void,
        optlen: u32,
    ) -> i32;
}

const SOL_SOCKET: i32 = 1;
const SO_RCVTIMEO: i32 = 20;
const SO_SNDTIMEO: i32 = 21;

fn set_timeouts(stream: &UnixStream, recv: i64, send: i64) {
    let rv = Timeval { tv_sec: recv, tv_usec: 0 };
    let sv = Timeval { tv_sec: send, tv_usec: 0 };
    let fd = stream.as_raw_fd();
    let len = core::mem::size_of::<Timeval>() as u32;
    unsafe {
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &rv as *const _ as *const _, len);
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &sv as *const _ as *const _, len);
    }
}

fn send_frame(stream: &mut UnixStream, payload: &[u8]) -> std::io::Result<()> {
    let framed = frame(payload);
    stream.write_all(&framed)?;
    stream.flush()
}

fn run(payload: &[u8]) -> Result<String, String> {
    let path = socket_path();
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("no agent at {}: {e}", path.display()))?;
    // Receive timeout must tolerate long-running scripts: a synchronous
    // inject can take far more than a few seconds before the agent replies.
    // Override with WIEEN_RECV_TIMEOUT (seconds). Send stays short.
    let recv_secs = std::env::var("WIEEN_RECV_TIMEOUT")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|s| *s > 0)
        .unwrap_or(120);
    set_timeouts(&stream, recv_secs, 10);
    send_frame(&mut stream, payload).map_err(|e| format!("write failed: {e}"))?;

    let mut decoder = FrameDecoder::new();
    let mut buf = [0u8; 65536];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return Err("agent closed the connection".into()),
            Ok(n) => decoder.push(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Err(format!(
                    "wieen: agent not answering within {recv_secs}s (set WIEEN_RECV_TIMEOUT)"
                ))
            }
            Err(e) => return Err(format!("read failed: {e}")),
        }
        while let Some(answer) = decoder.next_frame() {
            match HostRequest::classify(&answer) {
                None => return Ok(String::from_utf8_lossy(&answer).to_string()),
                Some((req, rest)) => {
                    let reply = handle(req, rest)?;
                    send_frame(&mut stream, &reply).map_err(|e| format!("write failed: {e}"))?;
                }
            }
        }
    }
}

fn handle(req: HostRequest, rest: &[u8]) -> Result<Vec<u8>, String> {
    let compiled = match req {
        HostRequest::Http => {
            let url = String::from_utf8_lossy(rest).to_string();
            let data = fetch_link(&url)?;
            let src = if is_text(&data) {
                lua_text_chunk(&data)
            } else {
                lua_bytes_chunk(&data)
            };
            compile(&src, &files_prelude(), &ls_opts())?
        }
        HostRequest::Fetch => {
            let url = String::from_utf8_lossy(rest).to_string();
            let data = fetch_link(&url)?;
            let text = String::from_utf8_lossy(&data).to_string();
            compile(&text, &files_prelude(), &ls_opts())?
        }
        HostRequest::File => {
            let payload = rest;
            let mut parts = payload.splitn(3, |&b| b == 0x1f);
            let op = String::from_utf8_lossy(parts.next().unwrap_or_default()).to_string();
            let raw_path = String::from_utf8_lossy(parts.next().unwrap_or_default()).to_string();
            let body = parts.next().unwrap_or_default();
            if op == "flush" {
                flush_op(body);
                let src = format!(
                    "_G.__wieen_fs.files = {}\nreturn true",
                    files_table_lua()
                );
                compile(&src, "", &ls_opts())?
            } else {
                let value = file_op(&op, &raw_path, body)?;
                let src = format!("return {}", lua_value(value));
                compile(&src, &files_prelude(), &ls_opts())?
            }
        }
        HostRequest::Request => {
            let options = String::from_utf8_lossy(rest).to_string();
            let answer = http_request(&options);
            let src = format!("return {}", lua_quote(&answer));
            compile(&src, &files_prelude(), &ls_opts())?
        }
        HostRequest::Clipboard => {
            let text = String::from_utf8_lossy(rest).to_string();
            let ok = set_clipboard(&text)?;
            compile(&format!("return {}", lua_value(Value::Bool(ok))), "", &ls_opts())?
        }
        HostRequest::Asset => {
            let mut parts = rest.splitn(2, |&b| b == 0x1f);
            let name = String::from_utf8_lossy(parts.next().unwrap_or_default()).to_string();
            let blob = parts.next().unwrap_or_default();
            let path = make_asset(&name, blob)?;
            compile(&format!("return {}", lua_value(Value::Str(path))), "", &ls_opts())?
        }
        HostRequest::Key => {
            let text = String::from_utf8_lossy(rest).to_string();
            let mut it = text.splitn(2, |c| c == '\u{1f}');
            let down = it.next().unwrap_or("0") == "1";
            let vk: u16 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            press_key(down, vk)?;
            compile("return true", "", &ls_opts())?
        }
        HostRequest::Mouse => {
            let text = String::from_utf8_lossy(rest).to_string();
            let f: Vec<&str> = text.split('\u{1f}').collect();
            if f.len() >= 3 && matches!(f[0], "abs" | "rel" | "wheel") {
                let x: i64 = f[1].trim().parse().unwrap_or(0);
                let y: i64 = f[2].trim().parse().unwrap_or(0);
                move_mouse(f[0], x, y)?;
            } else if f.len() >= 2 {
                press_button(f[0], f[1] == "1")?;
            }
            compile("return true", "", &ls_opts())?
        }
        HostRequest::Compile => {
            let text = String::from_utf8_lossy(rest).to_string();
            compile(&text, &files_prelude(), &ls_opts())?
        }
    };
    let mut out = Vec::with_capacity(COMPILED.len() + compiled.len());
    out.extend_from_slice(COMPILED);
    out.extend_from_slice(&compiled);
    Ok(out)
}

const COMPILED: &[u8] = wieen_proto::marker::COMPILED;

// ------------------------------------------------------------------ exec

/// Whether a script can queue workspace writes (so it needs an immediate
/// flush). A script that cannot write — the common case — skips the second
/// run and its writes, if any were queued by a dynamic name, are flushed by
/// the prelude of the next exec instead. This picks the token from the
/// script's own text, not from the prelude (the prelude always names them).
fn may_write(source: &str) -> bool {
    const TOKENS: &[&str] = &[
        "writefile", "appendfile", "makefolder", "delfile", "delfolder",
        "waxwrite", "waxappend", "waxmakefolder", "waxdelfile", "waxdelfolder",
        "__wieen_fs", "__fs.writes",
    ];
    TOKENS.iter().any(|t| source.contains(t))
}

fn exec(source: &str) -> Result<String, String> {
    let full = format!("{}{}", BOOTSTRAP, source);
    let code = compile(&full, &files_prelude_cached(), &plain_opts())?;
    let result = run(&code)?;
    // Only a script that can write needs the extra run that flushes now; a
    // read-only script pays no second resume tick. A dynamic write is not
    // lost: the prelude of the next exec flushes whatever is still queued.
    if may_write(source) {
        let _ = run(&compile("return 1", &files_prelude_cached(), &plain_opts()).unwrap_or_default());
    }
    Ok(result)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: wieen <source> [sock_path]");
        eprintln!("       wieen run <file> [sock_path]");
        std::process::exit(2);
    }
    // `run <file>` reads the source from a file (a test script, a place
    // script), everything else is a snippet given on the command line.
    let (source, sock) = if args[1] == "run" {
        let file = match args.get(2) {
            Some(f) => f,
            None => {
                eprintln!("wieen: run needs a file");
                std::process::exit(2);
            }
        };
        let text = match std::fs::read(file) {
            Ok(b) => String::from_utf8_lossy(&b).to_string(),
            Err(e) => {
                eprintln!("wieen: cannot read {file}: {e}");
                std::process::exit(1);
            }
        };
        (text, args.get(3).cloned())
    } else {
        (args[1].clone(), args.get(2).cloned())
    };
    // optional socket override
    if let Some(sock) = sock {
        env::set_var("WIEEN_SOCKET", sock);
    }
    match exec(&source) {
        Ok(result) => println!("{result}"),
        Err(e) => {
            eprintln!("wieen: {e}");
            std::process::exit(1);
        }
    }
}
