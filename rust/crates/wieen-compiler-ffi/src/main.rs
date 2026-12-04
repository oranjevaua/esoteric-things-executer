//! End-to-end PoC for the Rust host: compile Luau, wrap it into the v1
//! container, and report what came out.

use wieen_compiler_ffi::{abi_marker, compile_raw};
use wieen_proto::with_container;

fn main() {
    let marker = abi_marker();
    println!("shim abi marker = {marker:#x} (expect 0x5759454e)");

    for src in [
        "return 6*7",
        "local t={} for i=1,10 do t[i]=i*i end return #t",
    ] {
        match compile_raw(src) {
            Ok(bc) => {
                let wrapped = with_container(&bc);
                println!(
                    "compiled {src:?} -> {} bytes bytecode, {} bytes container, version {:#04x}",
                    bc.len(),
                    wrapped.len(),
                    bc[0]
                );
            }
            Err(e) => println!("FAILED {src:?}: {e}"),
        }
    }

    match compile_raw("return 6*7") {
        Ok(bc) if bc[0] == 0x0e => println!("OK: version 0x0e (LBC 14), {} bytes", bc.len()),
        Ok(bc) => println!("MISMATCH: version {:#x}", bc[0]),
        Err(e) => println!("ERROR: {e}"),
    }
}
