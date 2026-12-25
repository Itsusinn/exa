use exa_codec::archive::{decode, encode, valid_length, Error};

const MAX: usize = 64 * 1024 * 1024;
const MAGIC: &[u8; 8] = b"DNGIND07";

// Independent of Vest and the production constants.
fn reference(magic: &[u8; 8], declared: u64) -> Vec<u8> {
    let mut bytes = magic.to_vec();
    bytes.extend_from_slice(&declared.to_le_bytes());
    bytes
}

#[test]
fn legacy_bytes_and_sizes() {
    for magic in [*MAGIC, [0; 8], [255; 8], [1, 0, 3, 128, 5, 6, 7, 255]] {
        for n in (0..=1024).chain([65535, 65536, 0x01020304, MAX - 17, MAX - 16]) {
            let (bytes, total) = encode(&magic, n).unwrap();
            assert_eq!(bytes.as_slice(), reference(&magic, n as u64));
            assert_eq!(total, (n + 16) as u64);
            assert!(valid_length(total));
            if n <= 1024 {
                let mut file = reference(&magic, n as u64);
                file.resize(16 + n, 0xa5);
                assert_eq!(decode(&file, &magic).unwrap(), n as u64);
            }
        }
    }
    for n in [MAX - 15, MAX, usize::MAX] {
        assert!(encode(MAGIC, n).is_none());
    }
    for length in [0, 15, MAX as u64 + 1, u64::MAX] {
        assert!(!valid_length(length));
    }
}

#[test]
fn malformed_headers_and_error_order() {
    let bytes = reference(MAGIC, 0);
    for end in 0..16 {
        assert!(matches!(decode(&bytes[..end], &[0; 8]), Err(Error::Length)));
    }
    for index in 0..16 {
        let mut corrupt = bytes.clone();
        corrupt[index] ^= 0x80;
        let error = decode(&corrupt, MAGIC).unwrap_err();
        if index < 8 {
            assert!(matches!(error, Error::Magic));
        } else {
            assert!(matches!(error, Error::Payload));
        }
    }
    for n in [0, 2, (MAX - 15) as u64, 0x0102030405060708, u64::MAX] {
        let mut file = reference(MAGIC, n);
        file.push(1);
        assert!(matches!(decode(&file, MAGIC), Err(Error::Payload)));
        assert!(matches!(decode(&file, &[0; 8]), Err(Error::Magic)));
    }
    let mut oversized = vec![0; MAX + 1];
    assert!(matches!(decode(&oversized, MAGIC), Err(Error::Length)));
    oversized[..16].copy_from_slice(&reference(MAGIC, (MAX - 15) as u64));
    assert!(matches!(decode(&oversized, MAGIC), Err(Error::Length)));
}
