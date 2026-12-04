//! PoC: compile Luau source to bytecode from Rust.
//!
//! This is the de-risking step for the Rust port: it proves the host-side
//! compiler can be driven from Rust through a C-ABI shim over the very same
//! `work/luau-src` static archives the C++ tool uses, with no change to the
//! produced bytecode.  `tests/cross_check.rs` compares the output to
//! `build/wieen-compile --raw --upstream` byte-for-byte.

use std::ffi::CString;
use std::os::raw::{c_char, c_int};
use std::slice;

extern "C" {
    fn wieen_luau_compile(
        src: *const c_char,
        len: usize,
        out: *mut *mut c_char,
        outsize: *mut usize,
    ) -> c_int;
    fn wieen_free(p: *mut c_char);
    fn wieen_abi_marker() -> c_int;
}

/// Confirm the shim is linked and speaks the expected ABI ("WYEN").
pub fn abi_marker() -> i32 {
    unsafe { wieen_abi_marker() }
}

/// Compile a Luau source string to the client's bytecode format.
///
/// Mirrors the C++ `compile()` minus the opcode translation (documented port
/// phase).  Returns the raw blob; a syntax error surfaces as the Luau error
/// text, which we detect by the first byte, exactly like `translate_opcodes`.
pub fn compile_raw(source: &str) -> Result<Vec<u8>, String> {
    let c = CString::new(source).map_err(|e| e.to_string())?;
    let mut out: *mut c_char = std::ptr::null_mut();
    let mut outsize: usize = 0;
    let rc = unsafe { wieen_luau_compile(c.as_ptr(), source.len(), &mut out, &mut outsize) };
    if rc != 0 || out.is_null() {
        let msg = if !out.is_null() && outsize > 0 {
            let text = unsafe { slice::from_raw_parts(out as *const u8, outsize) };
            let s = String::from_utf8_lossy(text).trim().to_string();
            unsafe { wieen_free(out) };
            if s.is_empty() {
                "luau_compile failed".to_string()
            } else {
                s
            }
        } else {
            "luau_compile returned null".to_string()
        };
        return Err(msg);
    }
    let bytes = unsafe { slice::from_raw_parts(out as *const u8, outsize) }.to_vec();
    unsafe { wieen_free(out) };

    // Luau returns the error text (ASCII) on a syntax error; valid bytecode
    // starts with the LBC version byte (>= 12) and a type version.
    if bytes.len() < 2 || bytes[0] < 12 {
        let text = String::from_utf8_lossy(&bytes).to_string();
        return Err(format!("luau syntax error: {text}"));
    }
    Ok(bytes)
}
