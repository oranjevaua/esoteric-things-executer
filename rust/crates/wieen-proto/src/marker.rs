//! Host-request markers.
//!
//! A chunk running in the client has no I/O of its own.  When it needs the
//! host it `coroutine.yield`s an internal `\1X:` marker; the agent rewrites
//! that into a `\x00<name>:` request and sends it over the socket.  The host
//! answers with a chunk (or a `\x00compiled:` frame).
//!
//! These strings must match `src/agent/wieen_agent.c` and `src/cli/wieen.py`
//! byte-for-byte — otherwise the agent will not understand the Rust host.

/// One-byte internal marker (chunk -> agent), before the agent rewrites it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YieldMarker {
    /// `game:HttpGet(url)`
    HttpGet,
    /// flush of the workspace files
    Flush,
    /// `request` / `syn.request`
    Request,
    /// `getcustomasset`
    Asset,
    /// compile this source, return the bytecode
    Compile,
    /// `coroutine.isyieldable()`-related need-yield signal
    NeedsYield,
    /// `setclipboard`
    Clipboard,
    /// keyboard / mouse input
    Input,
}

impl YieldMarker {
    /// The `\1X:` prefix the chunk yields.
    pub fn prefix(self) -> &'static [u8] {
        match self {
            YieldMarker::HttpGet => b"\x01h:",
            YieldMarker::Flush => b"\x01f:",
            YieldMarker::Request => b"\x01r:",
            YieldMarker::Asset => b"\x01a:",
            YieldMarker::Compile => b"\x01c:",
            YieldMarker::NeedsYield => b"\x01n",
            YieldMarker::Clipboard => b"\x01k:",
            YieldMarker::Input => b"\x01m:",
        }
    }
}

/// Host-request marker the agent sends (chunk -> host), `\x00<name>:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostRequest {
    Http,
    File,
    Request,
    Clipboard,
    Asset,
    Key,
    Mouse,
    Fetch,
    Compile,
}

macro_rules! markers {
    ($($variant:ident => $bytes:expr),* $(,)?) => {
        impl HostRequest {
            /// The raw `\x00<name>:` prefix.
            pub fn prefix(self) -> &'static [u8] {
                match self {
                    $(HostRequest::$variant => $bytes),*
                }
            }

            /// Classify a received payload by its marker prefix.
            pub fn classify(data: &[u8]) -> Option<(HostRequest, &[u8])> {
                $(
                    if let Some(rest) = data.strip_prefix($bytes) {
                        return Some((HostRequest::$variant, rest));
                    }
                )*
                None
            }

            /// Match a marker name as used in the source (`"file:"`).
            pub fn from_name(name: &str) -> Option<HostRequest> {
                $(if name == std::str::from_utf8(&$bytes[1..]).ok()? {
                    return Some(HostRequest::$variant);
                })*
                None
            }
        }
    };
}

markers! {
    Http      => b"\x00http:",
    File      => b"\x00file:",
    Request   => b"\x00request:",
    Clipboard => b"\x00clipboard:",
    Asset     => b"\x00asset:",
    Key       => b"\x00key:",
    Mouse     => b"\x00mouse:",
    Fetch     => b"\x00fetch:",
    Compile   => b"\x00compile:",
}

/// The reply the host sends after compiling a `\x00compile:` / `\x00fetch:`.
pub const COMPILED: &[u8] = b"\x00compiled:";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_each() {
        for (raw, want) in [
            (&b"\x00http:https://a"[..], HostRequest::Http),
            (b"\x00file:read>p", HostRequest::File),
            (b"\x00request:POST>x", HostRequest::Request),
            (b"\x00clipboard:hi", HostRequest::Clipboard),
            (b"\x00asset:p", HostRequest::Asset),
            (b"\x00key:a>d", HostRequest::Key),
            (b"\x00mouse:1", HostRequest::Mouse),
            (b"\x00fetch:https://x", HostRequest::Fetch),
            (b"\x00compile:return 1", HostRequest::Compile),
        ] {
            let (got, rest) = HostRequest::classify(raw).unwrap();
            assert_eq!(got, want);
            assert_eq!(rest, &raw[want.prefix().len()..]);
        }
        assert!(HostRequest::classify(b"plain").is_none());
    }

    #[test]
    fn from_name_matches_c_source() {
        // these are the literal strings the C agent sends
        assert_eq!(HostRequest::from_name("http:"), Some(HostRequest::Http));
        assert_eq!(HostRequest::from_name("compile:"), Some(HostRequest::Compile));
        assert_eq!(HostRequest::from_name("nope"), None);
    }

    #[test]
    fn yield_prefixes() {
        assert_eq!(YieldMarker::HttpGet.prefix(), b"\x01h:");
        assert_eq!(YieldMarker::Flush.prefix(), b"\x01f:");
        assert_eq!(YieldMarker::Input.prefix(), b"\x01m:");
    }
}
