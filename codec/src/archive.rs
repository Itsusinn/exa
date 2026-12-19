//! The common archive envelope. Only the header is materialized.
use vest_lib::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::bytes::{
    lemma_auto_spec_u64_to_from_le_bytes, spec_u64_from_le_bytes, spec_u64_to_le_bytes,
    spec_u64_to_le_bytes_to_open,
};

verus! {

/* A fixed prefix keeps the rkyv payload aligned. Check the file limit before addition.
 * Origin Rust: <none; new executable code>
 */
pub const HEADER: usize = 16;
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    Length,
    Magic,
    Payload,
}

// The reference layout is independent of the Vest format.
pub open spec fn header(magic: Seq<u8>, payload: u64) -> Seq<u8> {
    magic + spec_u64_to_le_bytes(payload)
}

pub open spec fn check(file: Seq<u8>, magic: Seq<u8>) -> Result<u64, Error> {
    if file.len() < 16 || file.len() > 64 * 1024 * 1024 {
        Err(Error::Length)
    } else if file[..8] != magic {
        Err(Error::Magic)
    } else {
        let n = spec_u64_from_le_bytes(file[8..16]);
        if n == file.len() - 16 { Ok(n) } else { Err(Error::Payload) }
    }
}

proof fn layout(magic: Seq<u8>, n: u64)
    requires magic.len() == 8,
    ensures
        header(magic, n).len() == 16,
        Pair(Fixed::<8>, U64Le).spec_serialize((magic, n)) == header(magic, n),
        Pair(Fixed::<8>, U64Le).spec_parse(header(magic, n)) == Some((16int, (magic, n))),
{
    let fmt = Pair(Fixed::<8>, U64Le);
    spec_u64_to_le_bytes_to_open(n);
    assert(U64Le.spec_serialize(n) =~= spec_u64_to_le_bytes(n));
    fmt.theorem_serialize_parse_roundtrip((magic, n));
}

pub proof fn roundtrip(magic: Seq<u8>, n: u64, payload: Seq<u8>)
    requires magic.len() == 8,
    ensures
        check(header(magic, n) + payload, magic) ==
            if payload.len() > 64 * 1024 * 1024 - 16 { Err(Error::Length) }
            else if payload.len() != n { Err(Error::Payload) }
            else { Ok(n) },
{
    lemma_auto_spec_u64_to_from_le_bytes();
    let file = header(magic, n) + payload;
    assert(file[..8] =~= magic);
    assert(file[8..16] =~= spec_u64_to_le_bytes(n));
}

}

/* Use the same verified bounds before mapping and when checking a byte slice.
 * Origin Rust: <none; new executable code>
 */
#[verus_spec(returns 16 <= length <= 64 * 1024 * 1024)]
pub fn valid_length(length: u64) -> bool {
    HEADER as u64 <= length && length <= MAX_BYTES
}

/* Serialize the fixed prefix and size the file before creating it.
 * Origin Rust: <none; new executable code>
 */
#[verus_spec(r =>
    ensures
        r is Some <==> payload <= 64 * 1024 * 1024 - 16,
        r matches Some((bytes, total)) ==> {
            &&& bytes@ == header(magic@, payload as u64)
            &&& total == 16 + payload
            &&& 16 <= total <= 64 * 1024 * 1024
        },
)]
pub fn encode(magic: &[u8; 8], payload: usize) -> Option<([u8; HEADER], u64)> {
    if payload > MAX_BYTES as usize - HEADER {
        return None;
    }
    let n = payload as u64;
    let mut bytes = [0u8; HEADER];
    proof! { layout(magic@, n); }
    Pair(Fixed::<8>, U64Le).serialize(&(*magic, n), &mut bytes);
    Some((bytes, n + HEADER as u64))
}

/* Verify the entire envelope without reading or allocating the payload.
 * Origin Rust: <none; new executable code>
 */
#[verus_spec(returns check(file@, magic@))]
pub fn decode(file: &[u8], magic: &[u8; 8]) -> Result<u64, Error> {
    if !valid_length(file.len() as u64) {
        return Err(Error::Length);
    }
    proof! {
        lemma_auto_spec_u64_to_from_le_bytes();
        let n = spec_u64_from_le_bytes(file@[8..16]);
        layout(file@[..8], n);
        assert(file@[..16] =~= header(file@[..8], n));
    }
    let Ok((_, (actual, n))) = Pair(Fixed::<8>, U64Le).parse(&&file[..HEADER]) else {
        return Err(Error::Length);
    };
    if actual != magic.as_slice() {
        return Err(Error::Magic);
    }
    proof! { assert(actual@ == magic@); }
    if n != (file.len() - HEADER) as u64 {
        return Err(Error::Payload);
    }
    Ok(n)
}
