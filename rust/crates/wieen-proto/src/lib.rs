//! Wire protocol of Wieen (host <-> agent).
//!
//! Everything here is a faithful ports of the C++/Python side so the Rust
//! host can talk to the *existing* `wieen_agent.so` without touching the
//! agent.  Three layers, bottom to top:
//!
//! 1. [`container`] — the version-1 container the client's loader wants for
//!    any blob of `0x118` bytes or more (below that it takes plain bytecode).
//! 2. [`frame`] — the UNIX-socket framing: `LE u32 length` + payload, in both
//!    directions (see `_run` / `_recv_exact` in `src/cli/wieen.py`).
//! 3. [`marker`] — the host-request markers a running chunk sends through
//!    `coroutine.yield`, and the host replies with (`\1h:`, `\x00http:`, ...).

pub mod container;
pub mod frame;
pub mod marker;

pub use container::{with_container, CONTAINER_THRESHOLD, PART_CAP};
pub use frame::{frame, FrameDecoder};
