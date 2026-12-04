//! Rust port of the Wieen **host-side** compiler pipeline.
//!
//! Faithful port of `compile_source` / `translate_opcodes` / `frame_parts` /
//! `frame_loadstring` from `tools/wieen_compile.cpp`.  The opcode tables are
//! generated from `tools/opcode_map.h` in `build.rs` (one source of truth).
//!
//! Pipeline (same as C++):
//! ```text
//! text   = prelude + wrap(source)
//! bytes  = luau_compile(text)              // via wieen-compiler-ffi
//! bytes  = translate_opcodes(bytes)        // upstream -> client numbering
//! out    = with_container(bytes)           // v1 container if >= 0x118
//! ```
//!
//! Deliberately NOT ported here yet (phase 2b, they need the Luau AST which
//! only the C++ side can walk): `rewrite_httpget`, `stop_returns`,
//! `split_script`.  Everything below the 12 MiB part cap and without
//! `game:HttpGet` is byte-for-byte identical to the C++ tool.

use wieen_compiler_ffi::compile_raw;
use wieen_proto::with_container;

include!(concat!(env!("OUT_DIR"), "/opcode_tables.rs"));

const K_LOADSTRING_PRELUDE: &str = "local loadstring = function(src)\n\
if not coroutine.isyieldable() then __wieen_ny = true; error(\"wieen-needs-yield\") end\n\
return coroutine.yield(src)\n\
end\n";

#[allow(dead_code)]
const K_LOADSTRING_DISPATCHER: &str = "local p = {...}\n\
return function(...)\n \
__wieen_stop = nil\n \
local r = {}\n \
for i = 1, #p do\n  \
r = {p[i](...)}\n  \
if __wieen_stop then break end\n \
end\n \
return table.unpack(r)\n\
end\n";

/// Options mirroring the C++ command-line flags.
#[derive(Debug, Clone, Copy, Default)]
pub struct CompileOptions {
    /// `--raw`: do not wrap into the `__wieen` function.
    pub raw: bool,
    /// `--loadstring`: the source is a function of its own.
    pub loadstring: bool,
    /// `--upstream`: skip the opcode translation (debug / cross-check).
    pub keep_upstream: bool,
}

/// Wrap `source` the way the C++ `main()` does, then prepend the prelude.
fn wrap_source(source: &str, opts: &CompileOptions) -> String {
    if opts.raw {
        source.to_string()
    } else if opts.loadstring {
        let mut s = String::with_capacity(K_LOADSTRING_PRELUDE.len() + source.len());
        s.push_str(K_LOADSTRING_PRELUDE);
        s.push_str(source);
        s
    } else {
        let mut s = String::with_capacity(source.len() + 160);
        s.push_str("local __wieen = function()\n");
        s.push_str(source);
        s.push_str("\nend\n");
        s.push_str("__wieen_ny = nil\n");
        s.push_str("local __wieen_r = tostring((__wieen()))\n");
        s.push_str("if __wieen_ny then return \"\u{1}n\" .. __wieen_r end\n");
        s.push_str("return __wieen_r\n");
        s
    }
}

/// Compile a Luau snippet all the way to the client-ready blob.
pub fn compile_client(source: &str, prelude: &str, opts: &CompileOptions) -> Result<Vec<u8>, String> {
    let wrapped = wrap_source(source, opts);
    let text = format!("{prelude}{wrapped}");

    // NOTE: rewrite_httpget (phase 2b) would prepend K_HTTP_PRELUDE here when
    // the text contains "HttpGet".  Omitted for now; byte-identical otherwise.
    let mut bytes = compile_raw(&text)?;
    if !opts.keep_upstream {
        translate_opcodes(&mut bytes)?;
    }
    Ok(with_container(&bytes))
}

/// A cursor over the bytecode blob (port of `struct Blob`).
struct Blob<'a> {
    data: &'a mut [u8],
    off: usize,
}

impl<'a> Blob<'a> {
    fn new(data: &'a mut [u8]) -> Self {
        Self { data, off: 0 }
    }
    fn eof(&self, n: usize) -> bool {
        self.off.checked_add(n).map_or(true, |e| e > self.data.len())
    }
    fn u8(&mut self) -> Result<u8, String> {
        if self.eof(1) {
            return Err("truncated bytecode".into());
        }
        let v = self.data[self.off];
        self.off += 1;
        Ok(v)
    }
    fn u32(&mut self) -> Result<u32, String> {
        if self.eof(4) {
            return Err("truncated instructions".into());
        }
        let v = u32::from_le_bytes(self.data[self.off..self.off + 4].try_into().unwrap());
        self.off += 4;
        Ok(v)
    }
    fn varint(&mut self) -> Result<u32, String> {
        let mut result: u32 = 0;
        let mut shift = 0;
        for _ in 0..5 {
            if self.eof(1) {
                return Err("truncated bytecode".into());
            }
            let byte = self.data[self.off];
            self.off += 1;
            result |= ((byte & 0x7f) as u32) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                return Ok(result);
            }
        }
        Err("truncated bytecode".into())
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        if self.eof(n) {
            return Err("truncated".into());
        }
        self.off += n;
        Ok(())
    }
    fn put32(&mut self, at: usize, v: u32) {
        self.data[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// Rewrite every instruction opcode into the client's wire numbering.
pub fn translate_opcodes(bytes: &mut Vec<u8>) -> Result<(), String> {
    let size = bytes.len();
    let mut blob = Blob::new(bytes.as_mut_slice());

    let version = blob.u8()?;
    if version < 12 {
        return Err("bytecode version too old to be translated".into());
    }
    let typesversion = blob.u8()?;

    // the string table
    let string_count = blob.varint()?;
    for _ in 0..string_count {
        let length = blob.varint()? as usize;
        blob.skip(length).map_err(|_| "truncated string table".to_string())?;
    }

    // the userdata type table, only in the newer type versions
    if typesversion == 3 {
        let mut index = blob.u8()?;
        while index != 0 {
            let _id = blob.varint()?;
            index = blob.u8()?;
        }
    }

    // the functions
    let proto_count = blob.varint()?;
    for _ in 0..proto_count {
        let proto_size = blob.varint()? as usize;
        let proto_start = blob.off;

        // maxstacksize, numparams, nups, is_vararg, flags
        blob.skip(5).map_err(|_| "truncated function".to_string())?;
        let typesize = blob.varint()? as usize;
        blob.skip(typesize).map_err(|_| "truncated function".to_string())?;
        let sizecode = blob.varint()?;

        let mut j: u32 = 0;
        while j < sizecode {
            let word_off = blob.off;
            let word = blob.u32()?;
            let op = (word & 0xff) as usize;
            if op >= OPCODE_COUNT {
                return Err("unknown opcode in the bytecode".into());
            }
            let translated = (word & !0xffu32) | WIRE_OPCODE[op] as u32;
            blob.put32(word_off, translated);

            let words = OP_WORDS[op] as u32;
            if words == 2 {
                blob.skip(4).map_err(|_| "truncated instructions".to_string())?;
            }
            j += words;
        }

        blob.off = proto_start + proto_size;
        if blob.off > size {
            return Err("function size out of range".into());
        }
    }

    // the main function
    let _mainid = blob.varint()?;
    if blob.off != size {
        return Err("unexpected data at the end of the bytecode".into());
    }
    Ok(())
}

/// Frame a set of parts: `WIEENMUL` + u32 count + (u32 len + bytes){...}.
pub fn frame_parts(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"WIEENMUL");
    out.extend_from_slice(&(parts.len() as u32).to_le_bytes());
    for part in parts {
        out.extend_from_slice(&(part.len() as u32).to_le_bytes());
        out.extend_from_slice(part);
    }
    out
}

/// Frame a loadstring dispatcher + parts:
/// `WIEENLSP` + u32 dlen + dispatcher + u32 count + (u32 len + bytes){...}.
pub fn frame_loadstring(dispatcher: &[u8], parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"WIEENLSP");
    out.extend_from_slice(&(dispatcher.len() as u32).to_le_bytes());
    out.extend_from_slice(dispatcher);
    out.extend_from_slice(&(parts.len() as u32).to_le_bytes());
    for part in parts {
        out.extend_from_slice(&(part.len() as u32).to_le_bytes());
        out.extend_from_slice(part);
    }
    out
}

/// Absolute path to the proven C++ compiler tool (`build/wieen-compile`).
pub fn tool_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..") // crates/.. -> rust
        .join("..") // rust/.. -> repo root
        .join("build")
        .join("wieen-compile")
}

/// Full compile via the C++ tool: the ONLY path that also runs
/// `rewrite_httpget` / `stop_returns` / `split_script` (they need the Luau AST
/// that only the C++ side can walk).  The `prelude` is written to a temp file
/// and passed as `--files`; the source is fed on stdin — exactly what
/// `src/cli/wieen.py::compile` does, so the output is identical.
pub fn compile_via_tool(
    source: &str,
    prelude: &str,
    opts: &CompileOptions,
) -> Result<Vec<u8>, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let tool = tool_path();
    if !tool.exists() {
        return Err(format!("compiler not built: {} (run: make compile)", tool.display()));
    }

    let mut pre = std::env::temp_dir();
    pre.push(format!("wieen-prelude-{}.luau", std::process::id()));
    std::fs::write(&pre, prelude.as_bytes())
        .map_err(|e| format!("cannot write the prelude: {e}"))?;

    let mut cmd = Command::new(&tool);
    cmd.arg("-");
    if opts.loadstring {
        cmd.arg("--loadstring");
    }
    if opts.raw {
        cmd.arg("--raw");
    }
    if opts.keep_upstream {
        cmd.arg("--upstream");
    }
    cmd.arg("--files").arg(&pre);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("cannot run the compiler: {e}"))?;
    // Feed stdin from a separate thread. Writing the whole source before
    // draining stdout deadlocks on large inputs: the child fills the 64 KiB
    // stdout pipe (compiled bytecode) and blocks while we are still blocked
    // writing stdin. The thread lets wait_with_output() drain both pipes.
    let mut stdin = child.stdin.take().unwrap();
    let src = source.to_owned();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(src.as_bytes());
    });
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = writer.join();
    let _ = std::fs::remove_file(&pre);

    if !out.status.success() || out.stdout.is_empty() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(out.stdout)
}

/// Pick the best backend: the native Rust pipeline for small pure snippets
/// (byte-for-byte proven) and the C++ tool for anything needing the AST
/// rewrite (HttpGet/HttpPost), explicit upstream mode, or a source big enough
/// that `split_script` may kick in.
pub fn compile_auto(source: &str, prelude: &str, opts: &CompileOptions) -> Result<Vec<u8>, String> {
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
