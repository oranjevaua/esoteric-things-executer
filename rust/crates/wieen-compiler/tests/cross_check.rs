//! Byte-for-byte cross-check of the Rust host pipeline against the C++
//! tool for the default (wrap + translate + container) path.
//!
//! C++ side: `build/wieen-compile - --files <empty>` compiles
//! `g_file_prelude("")+wrap(source)` the same way `compile_client("",opts)`
//! does.  If the outputs are identical, `translate_opcodes` + `with_container`
//! + the wrap are all correct.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use wieen_compiler::{compile_client, CompileOptions};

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

fn cpp_compile(source: &str) -> Vec<u8> {
    let empty = repo_root().join("rust").join("target").join("empty-files.luau");
    std::fs::create_dir_all(empty.parent().unwrap()).ok();
    std::fs::write(&empty, b"").unwrap();

    let compiler = repo_root().join("build").join("wieen-compile");
    let mut child = Command::new(&compiler)
        .args(["-", "--files"])
        .arg(&empty)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wieen-compile");
    {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(source.as_bytes()).unwrap();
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
    let rust = compile_client(source, "", &CompileOptions::default()).expect("rust compile");
    let cpp = cpp_compile(source);
    assert_eq!(
        rust, cpp,
        "mismatch for source of {} bytes (rust {} vs cpp {} bytes)",
        source.len(),
        rust.len(),
        cpp.len()
    );
    println!("match: {} src -> {} bytes", source.len(), rust.len());
}

#[test]
fn simple_matches_cpp() {
    compare("return 6*7");
}

#[test]
fn statements_match_cpp() {
    compare("local a = 1 local b = 2 print(a + b) return a * b");
}

#[test]
fn container_path_matches_cpp() {
    // bytecode well over 0x118 -> exercises the v1 container
    let s = format!("local s={:?} return #s", "a".repeat(5000));
    compare(&s);
}

#[test]
fn complex_matches_cpp() {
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

#[test]
fn loadstring_mode_matches_cpp() {
    let opts = CompileOptions { loadstring: true, ..Default::default() };
    let source = "return 1 + 2";
    let rust = compile_client(source, "", &opts).expect("rust compile");

    // C++ equivalent: --loadstring with an empty --files
    let empty = repo_root().join("rust").join("target").join("empty-files.luau");
    std::fs::create_dir_all(empty.parent().unwrap()).ok();
    std::fs::write(&empty, b"").unwrap();
    let compiler = repo_root().join("build").join("wieen-compile");
    let mut child = Command::new(&compiler)
        .args(["-", "--loadstring", "--files"])
        .arg(&empty)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wieen-compile");
    {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(source.as_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "cpp: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(rust, out.stdout, "loadstring path mismatch");
    println!("loadstring match: {} bytes", rust.len());
}
