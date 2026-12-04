use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Parse `tools/opcode_map.h` so the Rust translator shares ONE source of
/// truth with the C++ tool: the two tables are generated straight from the
/// header, never re-typed by hand.  If the client updates and `make symbols`
/// regenerates the header, the Rust crate picks the new numbers up on rebuild.
fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo = manifest
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("locate the repo root")
        .to_path_buf();
    let header = repo.join("tools").join("opcode_map.h");
    let text = fs::read_to_string(&header).expect("read opcode_map.h");

    let count = parse_count(&text);
    let wire = parse_table(&text, "kWireOpcode", count);
    let words = parse_table(&text, "kOpWords", count);

    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("opcode_tables.rs");
    let mut src = String::new();
    src.push_str(&format!("pub const OPCODE_COUNT: usize = {count};\n"));
    src.push_str(&format!("pub const WIRE_OPCODE: [u8; {count}] = ["));
    for v in &wire {
        src.push_str(&format!("{v},"));
    }
    src.push_str("];\n");
    src.push_str(&format!("pub const OP_WORDS: [u8; {count}] = ["));
    for v in &words {
        src.push_str(&format!("{v},"));
    }
    src.push_str("];\n");
    fs::write(&out, src).expect("write opcode_tables.rs");

    println!("cargo:rerun-if-changed={}", header.display());
}

fn parse_count(text: &str) -> usize {
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("#define WIEEN_OPCODE_COUNT ") {
            return rest.trim().parse().expect("opcode count");
        }
    }
    panic!("WIEEN_OPCODE_COUNT not found");
}

/// Extract the first integer on each line between `<name>[...] = {` and `};`.
fn parse_table(text: &str, name: &str, count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(count);
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim();
        if !inside {
            if t.contains(name) && t.contains('{') {
                inside = true;
            }
            continue;
        }
        if t.starts_with("};") {
            break;
        }
        // "  227, /* LOP_BREAK */" -> "227"
        let num = t.split(',').next().unwrap().trim();
        if num.is_empty() {
            continue;
        }
        out.push(num.parse::<u8>().expect("table value fits in u8"));
    }
    assert_eq!(out.len(), count, "{name} has {} entries, expected {count}", out.len());
    out
}
