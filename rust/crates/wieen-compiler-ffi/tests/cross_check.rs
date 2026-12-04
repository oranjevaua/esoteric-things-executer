//! Cross-check the Rust compile pipeline against the original C++ tool.
//!
//! `build/wieen-compile - --raw --upstream` produces exactly
//! `with_container(luau_compile(source))` (raw mode skips the wrapper, upstream
//! skips opcode translation).  So if the Rust PoC matches it byte-for-byte for
//! both a small and a large (container-path) source, the host-side compiler is
//! proven portable.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use wieen_compiler_ffi::compile_raw;
use wieen_proto::with_container;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn cpp_raw(source: &str) -> Vec<u8> {
    // an empty --files clears g_file_prelude, so the C++ tool compiles exactly
    // `source` (no default kFilePrelude) and we can compare against compile_raw.
    let empty = repo_root().join("rust").join("target").join("empty-files.luau");
    std::fs::create_dir_all(empty.parent().unwrap()).ok();
    std::fs::write(&empty, b"").unwrap();

    let compiler = repo_root().join("build").join("wieen-compile");
    let mut child = Command::new(&compiler)
        .args(["-", "--raw", "--upstream", "--files"])
        .arg(&empty)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wieen-compile");
    {
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(source.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().expect("wait wieen-compile");
    assert!(
        out.status.success(),
        "wieen-compile failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn compare(source: &str) {
    let rust = with_container(&compile_raw(source).expect("rust compile"));
    let cpp = cpp_raw(source);
    assert_eq!(
        rust, cpp,
        "byte-for-byte mismatch for source of {} bytes (rust {} vs cpp {} bytes)",
        source.len(),
        rust.len(),
        cpp.len()
    );
    println!("match: {} src bytes -> {} container bytes", source.len(), rust.len());
}

#[test]
fn small_source_matches_cpp() {
    compare("return 6*7");
}

#[test]
fn large_source_hits_container_path_and_matches_cpp() {
    // a valid source whose bytecode exceeds the 0x118 container threshold
    let s = format!("local s={:?} return #s", "a".repeat(5000));
    compare(&s);
}

#[test]
fn complex_source_matches_cpp() {
    let s = r#"
        local acc = 0
        for i = 1, 100 do
            if i % 3 == 0 then acc = acc + i end
        end
        local t = {}
        for k, v in pairs({a=1, b=2, c=3}) do t[#t+1] = k .. v end
        return acc, table.concat(t, ",")
    "#;
    compare(s);
}
