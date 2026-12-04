// Wieen Rust-port PoC: a thin C ABI shim over the Luau C++ compiler.
//
// The C++ tool links Luau's static archives directly and calls the
// C-ABI `luau_compile` (declared in luacode.h).  Rust cannot link a
// mangled C++ symbol cleanly, so this shim exports a plain `extern "C"`
// entry point that Rust can bind to.  The same build (work/luau-src) is
// reused; nothing about the bytecode changes.
#include "luacode.h"

#include <cstddef>
#include <cstdlib>

extern "C" {

// Compile `src[0..len)` to Luau bytecode (the client's own format).
// On success returns 0 and stores a malloc'd buffer in *out / *outsize;
// the caller frees it with `wieen_free`.  On failure returns -1.
//
// NOTE: Luau's `luau_compile` returns the ERROR TEXT as the buffer when
// the source has a syntax error (this is the same quirk the C++ tool
// observes).  The caller detects it by checking the first byte, exactly
// like `translate_opcodes` does.
int wieen_luau_compile(const char* src, size_t len, char** out, size_t* outsize)
{
    if (!out || !outsize)
        return -1;

    size_t size = 0;
    char* bytecode = luau_compile(src, len, nullptr, &size);
    if (!bytecode)
    {
        *out = nullptr;
        *outsize = 0;
        return -1;
    }

    *out = bytecode;
    *outsize = size;
    return 0;
}

void wieen_free(void* p)
{
    free(p);
}

// A tiny self-report so Rust can confirm the expected Luau ABI at runtime.
int wieen_abi_marker(void)
{
    return 0x5759454e;  // "WYEN"
}

}  // extern "C"
