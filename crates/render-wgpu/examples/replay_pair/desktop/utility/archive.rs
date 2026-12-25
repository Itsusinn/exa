//! Accept only the fixture seed, compact column coordinates and matching generations. Never derive paths from manifest strings.
use super::*;
use std::collections::BTreeSet;

pub(in super::super) const KINDS: [(&str, &[u8; 8]); 5] = [
    ("chunks", b"DNGREG01"),
    ("players", b"DNGPLY01"),
    ("entities", b"DNGENT01"),
    ("industry", b"DNGIND08"),
    ("frontier", b"DNGFRT01"),
];

pub(super) fn uuid(id: &str) -> Result<String> {
    ensure!(
        id.len() == 32
            && id
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            && id.as_bytes()[12] == b'4'
            && matches!(id.as_bytes()[16], b'8' | b'9' | b'a' | b'b'),
        "lowercase v4 fixture ID required"
    );
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &id[..8],
        &id[8..12],
        &id[12..16],
        &id[16..20],
        &id[20..]
    ))
}

pub(in super::super) fn canonical(bytes: &[u8]) -> Result<&str> {
    ensure!(bytes.len() == 36);
    let s = std::str::from_utf8(bytes)?;
    ensure!(uuid(&s.replace('-', ""))? == s, "invalid UUID");
    Ok(s)
}

pub(in super::super) struct Manifest<'a> {
    pub generation: &'a str,
    pub regions: BTreeSet<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Phase {
    Initial,
    Saved,
}

impl Phase {
    pub fn keys(self) -> &'static [[i32; 2]] {
        match self {
            Self::Initial => &[[0, 0]],
            Self::Saved => &[[-1, -1], [-1, 0], [0, -1], [0, 0]],
        }
    }
}

pub(in super::super) fn manifest(data: &[u8], phase: Phase) -> Result<Manifest<'_>> {
    // The initial save has spawn columns only. Entry expands it to a seven-by-seven area around the player.
    let (xs, zs) = match phase {
        Phase::Initial => (0_i8..=3, 0_i8..=3),
        Phase::Saved => (-2_i8..=4, -1_i8..=5),
    };
    columns(data, xs, zs)
}

pub(in super::super) fn columns(
    data: &[u8],
    xs: std::ops::RangeInclusive<i8>,
    zs: std::ops::RangeInclusive<i8>,
) -> Result<Manifest<'_>> {
    ensure!(
        data.len() >= 140
            && data.starts_with(
                b"DNG3D001\xdc\x00\x10\x1d\x93\x00\xcc\x80\x00\xcd\x30\x39\x90\x90\xd9\x24"
            ),
        "expected v29 survival manifest"
    );
    let generation = canonical(&data[24..60])?;
    let reference = &data[22..60];
    ensure!(data[60] == 0xc0 && &data[61..99] == reference && &data[99..137] == reference);
    let count = xs.len() * zs.len();
    ensure!(
        data[137..140] == [0xdc, 0, count as u8],
        "unexpected column count at save stage"
    );
    let start = 140;
    let end = start + 3 * count;
    ensure!(end + 47 <= data.len() - 43);
    ensure!(&data[end..end + 38] == reference && &data[end + 38..end + 47] == b"\xa8survival");
    let tail = &data[data.len() - 43..];
    ensure!(tail[0] == 0x92 && &tail[1..39] == reference && tail[39] == 0x93);
    let mut regions = BTreeSet::new();
    let mut columns = BTreeSet::new();
    for &[tag, x, z] in data[start..end].as_chunks::<3>().0 {
        ensure!(tag == 0x92 && columns.insert((x, z)));
        let [x, z] = [x as i8, z as i8];
        ensure!(
            xs.contains(&x) && zs.contains(&z),
            "column outside stage bounds"
        );
        regions.insert(format!(
            "r-{}-{}-{generation}.rkyv",
            x.div_euclid(16),
            z.div_euclid(16)
        ));
    }
    Ok(Manifest {
        generation,
        regions,
    })
}

pub(in super::super) fn payload<'a>(data: &'a [u8], magic: &[u8; 8]) -> Result<&'a [u8]> {
    ensure!(data.len() > 16 && data.starts_with(magic));
    ensure!(u64::from_le_bytes(data[8..16].try_into()?) == (data.len() - 16) as u64);
    Ok(&data[16..])
}

pub(in super::super) fn player(data: &[u8], identity: &[u8]) -> Result<()> {
    let hex = canonical(identity)?.replace('-', "");
    let key = u128::from_str_radix(&hex, 16)?.to_be_bytes();
    ensure!(
        data.windows(16).filter(|w| *w == key).count() == 1,
        "player identity mismatch"
    );
    Ok(())
}

pub(super) fn devices(data: &[u8]) -> Result<()> {
    for kind in [
        "game:generator",
        "game:cable",
        "game:water_purifier",
        "game:tank",
    ] {
        ensure!(
            data.windows(kind.len()).any(|w| w == kind.as_bytes()),
            "missing utility devices in sidecar"
        );
    }
    Ok(())
}
