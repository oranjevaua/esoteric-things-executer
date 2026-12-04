//! UNIX-socket framing: `LE u32 length` + payload, in both directions.
//!
//! Port of `_run` / `_recv_exact` in `src/cli/wieen.py`: the host writes a
//! frame, the agent answers with a frame.  A decoder is kept separate so the
//! read loop can feed partial `recv` results and get whole frames back.

/// Byte length of the little-endian length prefix.
pub const PREFIX: usize = 4;

/// Encode one frame: `LE u32(len) || payload`.
pub fn frame(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(PREFIX + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// Incremental frame decoder fed with raw `recv` chunks.
#[derive(Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append raw bytes read from the socket.
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// Pop the next complete frame, if one is fully buffered.
    pub fn next_frame(&mut self) -> Option<Vec<u8>> {
        if self.buf.len() < PREFIX {
            return None;
        }
        let len = u32::from_le_bytes(self.buf[..PREFIX].try_into().unwrap()) as usize;
        if self.buf.len() < PREFIX + len {
            return None;
        }
        let payload = self.buf[PREFIX..PREFIX + len].to_vec();
        self.buf.drain(..PREFIX + len);
        Some(payload)
    }

    /// Bytes buffered but not yet forming a complete frame.
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_single() {
        let f = frame(b"return 6*7");
        let mut d = FrameDecoder::new();
        d.push(&f);
        assert_eq!(d.next_frame().unwrap(), b"return 6*7");
        assert!(d.next_frame().is_none());
    }

    #[test]
    fn split_across_reads() {
        let f = frame(b"hello world");
        let mut d = FrameDecoder::new();
        // feed one byte at a time, the frame surfaces only at the end
        for (i, b) in f.iter().enumerate() {
            d.push(&[*b]);
            let got = d.next_frame();
            if i + 1 < f.len() {
                assert!(got.is_none(), "frame surfaced too early at {i}");
            } else {
                assert_eq!(got.unwrap(), b"hello world");
            }
        }
    }

    #[test]
    fn two_frames_in_one_read() {
        let mut blob = frame(b"aaa");
        blob.extend_from_slice(&frame(b"bbbb"));
        let mut d = FrameDecoder::new();
        d.push(&blob);
        assert_eq!(d.next_frame().unwrap(), b"aaa");
        assert_eq!(d.next_frame().unwrap(), b"bbbb");
        assert!(d.next_frame().is_none());
    }

    #[test]
    fn empty_payload() {
        let mut d = FrameDecoder::new();
        d.push(&frame(b""));
        assert_eq!(d.next_frame().unwrap(), b"");
    }
}
