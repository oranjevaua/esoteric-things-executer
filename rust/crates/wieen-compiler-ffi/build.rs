use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Build the C++ shim and link it plus Luau's static archives into the
/// Rust binary.  No external crates: everything is done with g++/ar so
/// the PoC builds offline.
fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    // repo layout: rust/crates/wieen-compiler-ffi -> repo root is ../../..
    let repo = manifest
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("cannot locate the repository root")
        .to_path_buf();

    let luau = repo.join("work").join("luau-src");
    let luau_build = luau.join("build-rel");
    let luau_inc_compiler = luau.join("Compiler").join("include");
    let luau_inc_common = luau.join("Common").join("include");
    let luau_inc_ast = luau.join("Ast").join("include");

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let shim_src = manifest.join("shim").join("wieen_shim.cpp");
    let shim_obj = out_dir.join("wieen_shim.o");
    let shim_lib = out_dir.join("libwieen_shim.a");

    // 1. compile the shim to an object file
    let status = Command::new("g++")
        .arg("-O2")
        .arg("-std=c++17")
        .arg("-c")
        .arg(&shim_src)
        .arg("-o")
        .arg(&shim_obj)
        .arg(format!("-I{}", luau_inc_compiler.display()))
        .arg(format!("-I{}", luau_inc_common.display()))
        .arg(format!("-I{}", luau_inc_ast.display()))
        .status()
        .expect("failed to run g++ for the shim");
    assert!(status.success(), "g++ failed to build the shim");

    // 2. archive it
    let status = Command::new("ar")
        .arg("rcs")
        .arg(&shim_lib)
        .arg(&shim_obj)
        .status()
        .expect("failed to run ar");
    assert!(status.success(), "ar failed to archive the shim");

    // 3. tell cargo where to find everything
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=wieen_shim");

    println!("cargo:rustc-link-search=native={}", luau_build.display());
    for lib in ["Luau.Compiler", "Luau.Ast", "Luau.Bytecode", "Luau.Common"] {
        println!("cargo:rustc-link-lib=static={lib}");
    }
    // the Luau archives are C++: pull in the C++ runtime
    println!("cargo:rustc-link-lib=dylib=stdc++");
    println!("cargo:rustc-link-lib=dylib=m");
    println!("cargo:rustc-link-lib=dylib=pthread");

    println!("cargo:rerun-if-changed={}", shim_src.display());
    println!("cargo:rerun-if-changed={}", luau_build.display());
}
