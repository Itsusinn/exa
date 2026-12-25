use exa_codec::frame::{decode, encode, Error};

// The legacy format and limit are intentionally independent of codec constants.
const LIMIT: usize = 1 << 20;

#[test]
fn legacy_wire_bytes_and_original_storage() {
    let bytes = (0..=255).cycle().take(LIMIT + 1).collect::<Vec<u8>>();
    for n in (0..=1024).chain([65535, 65536, LIMIT - 1, LIMIT]) {
        let payload = &bytes[..n];
        let (prefix, body) = encode(payload).unwrap();
        assert_eq!(prefix, u32::try_from(n).unwrap().to_be_bytes());
        assert!(std::ptr::eq(body, payload));
        let checked = decode(&prefix).unwrap();
        let mut buffer = checked.buffer();
        assert_eq!(buffer.len(), n);
        buffer.copy_from_slice(payload);
        let ptr = buffer.as_ptr();
        let result = checked.finish(buffer).unwrap();
        assert_eq!(result.as_ptr(), ptr);
        assert_eq!(result, payload);
    }
    assert!(encode(&bytes).is_none());
}

#[test]
fn malformed_lengths_and_incomplete_frames() {
    for len in 0..4 {
        assert!(matches!(decode(&[255; 4][..len]), Err(Error::ShortHeader)));
    }
    for n in [1_048_577u32, 0x01020304, 0x80000000, u32::MAX] {
        assert!(matches!(decode(&n.to_be_bytes()), Err(Error::TooLarge(actual)) if actual == n));
    }
    for n in [0u32, 1, 255, 256, 65536, 1_048_576] {
        let prefix = n.to_be_bytes();
        let size = usize::try_from(n).unwrap();
        if size != 0 {
            assert!(decode(&prefix).unwrap().finish(vec![0; size - 1]).is_none());
        }
        assert!(decode(&prefix).unwrap().finish(vec![0; size + 1]).is_none());
    }
}

#[test]
fn consecutive_legacy_frames_keep_the_suffix() {
    let bodies: &[&[u8]] = &[b"", b"abc", &[255; 256], b"", b"end"];
    let mut wire = Vec::new();
    for body in bodies {
        wire.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
        wire.extend_from_slice(body);
    }
    let mut rest = wire.as_slice();
    for body in bodies {
        let checked = decode(rest).unwrap();
        let mut data = checked.buffer();
        let (next, suffix) = rest[4..].split_at(data.len());
        data.copy_from_slice(next);
        assert_eq!(checked.finish(data).unwrap(), *body);
        rest = suffix;
    }
    assert!(rest.is_empty());
}
