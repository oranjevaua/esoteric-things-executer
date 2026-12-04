//! Wieen host CLI on Rust — end-to-end PoC.
//!
//! Proves the whole host-side path in Rust against the *existing* agent:
//! compile -> frame -> send over the UNIX socket -> read the final frame ->
//! print.  For a pure snippet (no `game:HttpGet` / host calls) the agent
//! answers with one unmarked frame that is the result string, so no BOOTSTRAP
//! and no marker loop is needed here.  Those come in the full CLI.

use std::env;
use std::io::{Read, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use wieen_compiler::{compile_auto, CompileOptions};
use wieen_proto::marker::HostRequest;
use wieen_proto::{frame, FrameDecoder};

#[repr(C)]
struct Timeval {
    tv_sec: i64,
    tv_usec: i64,
}

extern "C" {
    fn setsockopt(
        fd: i32,
        level: i32,
        optname: i32,
        optval: *const core::ffi::c_void,
        optlen: u32,
    ) -> i32;
}

const SOL_SOCKET: i32 = 1;
const SO_RCVTIMEO: i32 = 20;
const SO_SNDTIMEO: i32 = 21;

/// Bound send/recv waits so the host fails fast instead of blocking forever
/// when the socket file lingers but the agent is dead (lost VM).
fn set_timeouts(stream: &UnixStream, secs: i64) {
    let tv = Timeval {
        tv_sec: secs,
        tv_usec: 0,
    };
    let fd = stream.as_raw_fd();
    let len = core::mem::size_of::<Timeval>() as u32;
    unsafe {
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv as *const _ as *const _, len);
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv as *const _ as *const _, len);
    }
}

fn default_sock() -> PathBuf {
    let home = env::var("HOME").unwrap_or_else(|_| "/home/hypruser".into());
    PathBuf::from(home)
        .join(".var/app/org.vinegarhq.Sober/data/wieen/wieen.sock")
}

fn main() {
    // usage: wieen [source]   (default snippet is the classic smoke test)
    let source = env::args().nth(1).unwrap_or_else(|| "return 6*7".to_string());
    let sock_path = env::args()
        .nth(2)
        .map(PathBuf::from)
        .unwrap_or_else(default_sock);

    let code = match compile_auto(&source, "", &CompileOptions::default()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("wieen: compile failed: {e}");
            std::process::exit(1);
        }
    };

    let mut stream = match UnixStream::connect(&sock_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("wieen: no agent at {}: {e}", sock_path.display());
            std::process::exit(1);
        }
    };

    set_timeouts(&stream, 10);

    if let Err(e) = stream.write_all(&frame(&code)) {
        eprintln!("wieen: send failed: {e}");
        std::process::exit(1);
    }

    let mut dec = FrameDecoder::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                eprintln!("wieen: agent not answering (timeout)");
                std::process::exit(3);
            }
            Err(e) => {
                eprintln!("wieen: read failed: {e}");
                std::process::exit(1);
            }
        };
        dec.push(&buf[..n]);
        while let Some(payload) = dec.next_frame() {
            match HostRequest::classify(&payload) {
                // a host call we did not implement in this PoC
                Some((req, _rest)) => {
                    eprintln!("wieen: unexpected host request {req:?} (PoC handles pure snippets only)");
                    std::process::exit(2);
                }
                // the final result of the exec
                None => {
                    println!("{}", String::from_utf8_lossy(&payload));
                    return;
                }
            }
        }
    }
    eprintln!("wieen: agent closed the connection");
    std::process::exit(1);
}
