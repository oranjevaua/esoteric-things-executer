//! The version-1 container of the client's loader.
//!
//! The client takes plain bytecode only below `0x118` bytes; at or above
//! that it reads the blob as a container with a `0x18`-byte footer.  This is
//! a byte-for-byte port of `with_container()` in `tools/wieen_compile.cpp`.
//!
//! ```text
//! pad[0x00..0x03] ^ pad[0x08..0x0b]      == 0x946ac432
//! u16(footer[0x00])                      == 0xc432
//! footer[0x02], footer[0x03]             == 0x6a, 0x01
//! footer[0x10..0x13]                     == 0x016ac432 ^ 0x74171870
//! ```

/// Payload threshold below which the client takes plain bytecode.
pub const CONTAINER_THRESHOLD: usize = 0x118;

/// A sane cap so one chunk does not grow without bound (matches the C++ tool).
pub const PART_CAP: usize = 12 * 1024 * 1024;

const MARK: u32 = 0x946a_c432;
const SEED: u32 = 0x7417_1870;
const FOOTER_LEN: usize = 0x18;
const PAD_LEN: usize = 0x10;

fn put_u32(buf: &mut [u8], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Wrap `bytes` into the version-1 container when it is large enough.
///
/// A payload below [`CONTAINER_THRESHOLD`] is returned unchanged — that is
/// what the client's loader expects for small chunks.
pub fn with_container(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() < CONTAINER_THRESHOLD {
        return bytes.to_vec();
    }

    let mut out = Vec::with_capacity(bytes.len() + PAD_LEN + FOOTER_LEN);
    out.extend_from_slice(bytes);
    out.extend_from_slice(&[0u8; PAD_LEN]);

    // the pair at the end of the padding carries the mark
    let at = out.len() - 8;
    put_u32(&mut out, at, MARK);

    let mut footer = [0u8; FOOTER_LEN];
    footer[0] = 0x32;
    footer[1] = 0xc4;
    footer[2] = 0x6a;
    footer[3] = 0x01;
    put_u32(&mut footer, 0x10, 0x016a_c432u32 ^ SEED);

    out.extend_from_slice(&footer);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_payload_is_unchanged() {
        let payload = vec![0x0eu8, 0x03, 0x19, 0x09];
        assert_eq!(with_container(&payload), payload);
    }

    #[test]
    fn threshold_is_inclusive() {
        // one byte below the threshold stays plain
        let small = vec![0u8; CONTAINER_THRESHOLD - 1];
        assert_eq!(with_container(&small).len(), small.len());
        // exactly at the threshold is wrapped
        let big = vec![0u8; CONTAINER_THRESHOLD];
        assert_eq!(with_container(&big).len(), big.len() + PAD_LEN + FOOTER_LEN);
    }

    #[test]
    fn long_payload_layout_matches_spec() {
        let payload: Vec<u8> = (0..CONTAINER_THRESHOLD as u32).map(|i| i as u8).collect();
        let out = with_container(&payload);
        let l = payload.len();

        assert_eq!(out.len(), l + PAD_LEN + FOOTER_LEN);
        // payload unchanged
        assert_eq!(&out[..l], &payload[..]);

        // pad[8..12] == MARK, pad[0..4] == 0  (0 ^ MARK == MARK)
        assert_eq!(u32::from_le_bytes(out[l + 8..l + 12].try_into().unwrap()), MARK);
        assert_eq!(&out[l..l + 4], &[0u8; 4]);

        // footer
        let footer = &out[l + PAD_LEN..];
        assert_eq!(footer[0], 0x32);
        assert_eq!(footer[1], 0xc4);
        assert_eq!(footer[2], 0x6a);
        assert_eq!(footer[3], 0x01);
        assert_eq!(
            u32::from_le_bytes(footer[0x10..0x14].try_into().unwrap()),
            0x016a_c432u32 ^ SEED
        );

        // the invariant the doc states, on the real bytes
        let a = u32::from_le_bytes(out[l..l + 4].try_into().unwrap());
        let b = u32::from_le_bytes(out[l + 8..l + 12].try_into().unwrap());
        assert_eq!(a ^ b, MARK);
    }
}
