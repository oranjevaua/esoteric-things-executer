# Upstream attribution

This repository is a fork/continuation of **Wieen**, a Luau injector for
Sober (the Roblox runtime for Linux):

- Upstream: https://github.com/mansar1337/Wieen
- Base commit: `5f3374f88b3ebf315dfb23cf20543f791ae33078` (2026-12-02)
- Upstream ships no `LICENSE` file; all original C/Python/C++ sources remain
  the property of their authors and are kept here for continued development.
  If you are the upstream author and want this taken down or licensed
  differently, open an issue.

## What this fork adds

- Host-side executor API expanded in `src/cli/wieen.py` (compat tables
  `syn`/`fluxus`/`krnl`/`http`, clipboard via `wl-copy`/`xclip`, safer file
  sandbox, key-name input, guard against a bricked pending-write queue).
- `docs/rust-port.md` — plan for porting the **host** (CLI + compiler + GUI)
  to Rust while keeping the C agent.
- `rust/` — the Rust port workspace:
  - `crates/wieen-proto` — v1 container, socket frames, host-request markers
    (10 unit tests, byte-verified against the C++ compiler).
  - `crates/wieen-compiler-ffi` — Rust FFI over `luau_compile` via a thin C++
    shim (3 cross-check tests, byte-for-byte equal to `build/wieen-compile`).
