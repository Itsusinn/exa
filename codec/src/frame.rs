//! One big-endian length followed by opaque bytes. The stream adapter reads
//! exactly the prefix, then exactly the checked body, never a speculative suffix.
use vest_lib::prelude::*;

verus! {

/* Keep the body limit independent of the four-byte prefix.
 * Origin Rust: <none; new executable code>
 */
pub const HEADER: usize = 4;
pub const MAX_BODY: usize = 1_048_576;

#[derive(Debug)]
pub enum Error {
    ShortHeader,
    TooLarge(u32),
}

/// Only a checked wire length can authorize a body read.
#[derive(Debug)]
pub struct Body(usize);

impl View for Body {
    type V = usize;
    closed spec fn view(&self) -> usize { self.0 }
}

// Reference format, independent of Vest and the executable constants.
pub open spec fn header(n: u32) -> Seq<u8> {
    seq![((n >> 24) & 255) as u8, ((n >> 16) & 255) as u8,
         ((n >> 8) & 255) as u8, (n & 255) as u8]
}

pub open spec fn declared(input: Seq<u8>) -> u32
    recommends input.len() >= 4,
{
    (input[0] as u32) << 24 | (input[1] as u32) << 16 |
    (input[2] as u32) << 8 | (input[3] as u32)
}

pub open spec fn check(input: Seq<u8>) -> Result<usize, Error> {
    if input.len() < 4 { Err(Error::ShortHeader) }
    else if declared(input) > 1048576 { Err(Error::TooLarge(declared(input))) }
    else { Ok(declared(input) as usize) }
}

proof fn parse_header(input: Seq<u8>)
    ensures
        U32Be.spec_parse(input) == if input.len() < 4 { None }
            else { Some((4int, declared(input))) },
{
    if input.len() >= 4 {
        let n = declared(input);
        let a = input[0];
        let b = input[1];
        let c = input[2];
        let d = input[3];
        assert(n == (a as u32) << 24 | (b as u32) << 16 | (c as u32) << 8 | d as u32
            ==> {
                &&& ((n >> 24) & 255) as u8 == a
                &&& ((n >> 16) & 255) as u8 == b
                &&& ((n >> 8) & 255) as u8 == c
                &&& (n & 255) as u8 == d
            }) by (bit_vector);
        assert(header(n)[..4] =~= input[..4]);
        layout(n);
        U32Be.lemma_no_lookahead(header(n), input);
    }
}

proof fn layout(n: u32)
    ensures
        U32Be.spec_serialize(n) == header(n),
        U32Be.spec_parse(header(n)) == Some((4int, n)),
{
    assert(U32Be.spec_serialize(n) =~= header(n));
    U32Be.theorem_serialize_parse_roundtrip(n);
}

// The second read starts immediately after the prefix. Model any following
// frames as an arbitrary suffix, including when the first body is empty.
pub proof fn roundtrip(payload: Seq<u8>, suffix: Seq<u8>)
    requires payload.len() <= 1048576,
    ensures ({
        let n = payload.len() as usize;
        let wire = header(n as u32) + payload + suffix;
        &&& check(wire) == Ok(n)
        &&& U32Be.spec_parse(wire) == Some((4int, n as u32))
        &&& Varied(n).spec_parse(wire[4..]) == Some((n as int, payload))
        &&& wire[4 + n..] == suffix
    }),
{
    let n = payload.len() as usize;
    let wire = header(n as u32) + payload + suffix;
    layout(n as u32);
    U32Be.corollary_non_extensible(header(n as u32), payload + suffix);
    assert(wire =~= header(n as u32) + (payload + suffix));
    parse_header(wire);
    assert(wire[4..][..n] =~= payload);
    assert(wire[4 + n..] =~= suffix);
}

}

/* Bind the prefix to the original borrowed bytes without assembling a second buffer.
 * Origin Rust: <none; new executable code>
 */
#[verus_spec(r =>
    ensures
        r is Some <==> payload@.len() <= 1048576,
        r matches Some((prefix, body)) ==> {
            &&& body == payload
            &&& prefix@ == header(payload@.len() as u32)
            &&& declared(prefix@) == body@.len()
            &&& check(prefix@) == Ok(body@.len() as usize)
        },
)]
pub fn encode(payload: &[u8]) -> Option<([u8; HEADER], &[u8])> {
    if payload.len() > MAX_BODY {
        return None;
    }
    let n = payload.len() as u32;
    let mut prefix = [0; HEADER];
    proof! {
        layout(n);
        parse_header(header(n));
    }
    U32Be.serialize(&n, &mut prefix);
    Some((prefix, payload))
}

/* Reject invalid lengths before allocating or touching any body bytes.
 * Origin Rust: <none; new executable code>
 */
#[verus_spec(r =>
    ensures
        r matches Ok(body) ==> {
            &&& check(input@) == Ok(body@)
            &&& body@ == declared(input@) <= 1048576
        },
        r matches Err(error) ==> check(input@) == Err(error),
)]
pub fn decode(input: &[u8]) -> Result<Body, Error> {
    proof! { parse_header(input@); }
    let Ok((_, n)) = U32Be.parse(&input) else {
        return Err(Error::ShortHeader);
    };
    if n > MAX_BODY as u32 {
        return Err(Error::TooLarge(n));
    }
    Ok(Body(n as usize))
}

impl Body {
    /* Size the single receive buffer from the checked prefix.
     * Origin Rust: <none; new executable code>
     */
    #[verus_spec(r => ensures r@.len() == self@)]
    pub fn buffer(&self) -> Vec<u8> {
        vec![0; self.0]
    }

    /* Require the entire buffer to be one body and return its original storage.
     * Origin Rust: <none; new executable code>
     */
    #[verus_spec(r =>
        ensures
            r is Some <==> data@.len() == self@,
            r matches Some(body) ==> body@ == data@,
    )]
    pub fn finish(self, data: Vec<u8>) -> Option<Vec<u8>> {
        let (used, _) = Varied(self.0).parse(&data.as_slice()).ok()?;
        if used == data.len() {
            Some(data)
        } else {
            None
        }
    }
}
