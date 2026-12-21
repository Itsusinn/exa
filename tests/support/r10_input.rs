//! Test-only R10 controls. Both parent modules are behind cfg(test).
use anyhow::{ensure, Result};
use exa_protocol::{GameMode, ItemDefinition, ServerMessage as Msg, Snapshot3d};
use std::{fmt::Write, io::Cursor};

// R6 272f2f876c93a743db2b90626e43be11a85e5a2f: blocks, equipment, supplies,
// crafting in server/assets/items, sorted by ID and compactly encoded as
// ServerMessage::ItemCatalog (58 definitions). Not a save or a recording.
pub(super) const CATALOG35: &[u8; 3381] = include_bytes!("r10_item_catalog_v35.rmp");

// docs/r10/server-cpu.md, the original complete messages.rmp. A snapshot
// name in editable JSON is insufficient to grant legacy decoding.
const R6_MESSAGES: &str = "395f702d567c8d78b68c3b1a4106c4c9c37d0e4777be7c41f717430308fc7509";
// Compact 63-row ItemCatalog, independently reconstructed by the A2 v2 tests.
const V36_CATALOG: &str = "29f60d1546e101f4f3b133135ebf2afd745a80a9ab25fbedd1382ce052596e0f";
const CATALOG_TAG: &[u8] = b"\x81\xabItemCatalog";
const WORLD_TAG: &[u8] = b"\x81\xa7World3d";

pub(super) fn sha256(bytes: &[u8]) -> String {
    let digest = rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256
        .tls13()
        .unwrap()
        .common
        .hash_provider
        .hash(bytes);
    let mut result = String::new();
    for byte in digest.as_ref() {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

pub(super) fn verify(bytes: &[u8], expected: &str) -> Result<()> {
    ensure!(sha256(bytes) == expected, "wrong A2 input digest");
    Ok(())
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Phase {
    Welcome,
    Clock,
    Catalog,
    Ready,
}

// Chosen before decoding a single object. Only v35 has a different catalog,
// while both v35 and v36 use the same bare world snapshot.
#[derive(PartialEq, Eq, Clone, Copy)]
enum Layout {
    R6,
    V36,
    V37,
}

pub(super) struct Reader {
    layout: Layout,
    pending_pages: bool,
    awaiting_frame: bool,
    phase: Phase,
    pub(super) session: u64,
    ack: u32,
    last_sync: exa_protocol::WorldClock,
    // Keep the original fields outside the production registry.
    rows: Option<Vec<ItemDefinition>>,
}

pub(super) enum Record {
    Common(Box<Msg>),
    BareWorld(Box<Snapshot3d>),
    Catalog35,
}

fn bare_world(body: &[u8], ack: u32) -> Result<(Snapshot3d, usize)> {
    let mut input = Cursor::new(body);
    let snapshot: Snapshot3d = rmp_serde::from_read(&mut input)?;
    let n = input.position() as usize;
    ensure!(
        snapshot.seq >= ack
            && snapshot.survival.is_none()
            && exa_protocol::valid_position(snapshot.body.position),
        "invalid bare snapshot"
    );
    ensure!(
        rmp_serde::to_vec(&snapshot)? == body[..n],
        "noncompact bare snapshot"
    );
    Ok((snapshot, WORLD_TAG.len() + n))
}

impl Reader {
    // Only independently verified inputs may opt out of the R6 control.
    pub(super) fn open(bytes: &[u8], v36: Option<&str>, v37: Option<&str>) -> Result<Self> {
        let (layout, expected) = match (v36, v37) {
            (None, None) => (Layout::R6, R6_MESSAGES),
            (Some(hash), None) => (Layout::V36, hash),
            (None, Some(hash)) => (Layout::V37, hash),
            _ => anyhow::bail!("ambiguous A2 layout"),
        };
        if layout != Layout::R6 {
            ensure!(
                exa_protocol::PROTOCOL_VERSION == 37 && expected != R6_MESSAGES,
                "unreviewed catalog layout or mislabeled R6 control"
            );
        }
        verify(bytes, expected)?;
        Ok(Self::new(layout))
    }

    fn new(layout: Layout) -> Self {
        Self {
            layout,
            pending_pages: false,
            awaiting_frame: false,
            phase: Phase::Welcome,
            session: 0,
            ack: 0,
            last_sync: Default::default(),
            rows: None,
        }
    }

    // Only for the short in-module regressions, never the file readers.
    pub(super) fn fixture() -> Self {
        Self::new(Layout::R6)
    }

    pub(super) fn online_layout(&self) -> bool {
        self.layout == Layout::V37
    }

    fn require_login(&self) -> Result<()> {
        ensure!(self.phase == Phase::Ready, "incomplete A2 login");
        Ok(())
    }

    pub(super) fn finish_sample(&self) -> Result<()> {
        self.require_login()?;
        ensure!(!self.pending_pages, "incomplete ground baseline");
        ensure!(!self.awaiting_frame, "missing first world frame");
        Ok(())
    }

    // Consume exactly one compact object within the caller's sample. Never
    // retry a production decoder failure as a historical variant.
    pub(super) fn take(&mut self, rest: &mut &[u8]) -> Result<Record> {
        let bytes = &rest[..rest.len().min(exa_codec::frame::MAX_BODY)];
        let (record, n) = if self.layout == Layout::R6 && bytes.starts_with(CATALOG_TAG) {
            ensure!(self.phase == Phase::Catalog, "unexpected v35 catalog");
            ensure!(bytes.starts_with(CATALOG35), "wrong or short v35 catalog");
            let body = &bytes[CATALOG_TAG.len()..CATALOG35.len()];
            let rows: Vec<ItemDefinition> = rmp_serde::from_slice(body)?;
            ensure!(
                rows.len() == 58 && rmp_serde::to_vec(&rows)? == body,
                "v35 catalog layout drift"
            );
            self.rows = Some(rows);
            self.phase = Phase::Ready;
            (Record::Catalog35, CATALOG35.len())
        } else if let Some(body) = bytes
            .strip_prefix(WORLD_TAG)
            .filter(|_| self.layout != Layout::V37)
        {
            self.require_login()?;
            let (snapshot, n) = bare_world(body, self.ack)?;
            self.ack = snapshot.seq;
            (Record::BareWorld(Box::new(snapshot)), n)
        } else {
            let mut input = Cursor::new(bytes);
            let msg: Msg = rmp_serde::from_read(&mut input)?;
            if self.layout == Layout::V36 && matches!(msg, Msg::ItemCatalog(_)) {
                verify(&bytes[..input.position() as usize], V36_CATALOG)?;
            }
            self.accept(&msg)?;
            (Record::Common(Box::new(msg)), input.position() as usize)
        };
        *rest = &rest[n..];
        Ok(record)
    }

    fn accept(&mut self, msg: &Msg) -> Result<()> {
        match msg {
            Msg::Welcome3d {
                player_id,
                seed,
                rotation,
            } => {
                ensure!(
                    !self.pending_pages
                        && !self.awaiting_frame
                        && matches!(self.phase, Phase::Welcome | Phase::Ready)
                        && self.session < 2
                        && *player_id != 0
                        && *seed == 12345
                        && rotation.iter().all(|x| x.is_finite()),
                    "invalid A2 welcome"
                );
                self.session += 1;
                self.awaiting_frame = self.online_layout();
                self.ack = 0;
                self.rows = None;
                self.phase = Phase::Clock;
            }
            Msg::ClockSync {
                mode: GameMode::Sandbox,
                clock,
            } => {
                ensure!(*clock >= self.last_sync, "A2 clock regression");
                if self.phase == Phase::Clock {
                    self.phase = Phase::Catalog;
                } else {
                    self.require_login()?;
                }
                self.last_sync = *clock;
            }
            Msg::ItemCatalog(_) => {
                ensure!(
                    self.layout != Layout::R6 && self.phase == Phase::Catalog,
                    "unexpected production catalog"
                );
                self.phase = Phase::Ready;
            }
            Msg::GroundPage(_) => {
                self.require_login()?;
                ensure!(self.online_layout(), "unexpected ground page");
                self.pending_pages = true;
            }
            Msg::World3d(frame) => {
                self.require_login()?;
                let s = &frame.snapshot;
                ensure!(
                    self.layout == Layout::V37
                        && s.seq >= self.ack
                        && s.survival.is_none()
                        && exa_protocol::valid_position(s.body.position),
                    "unexpected world layout or snapshot"
                );
                self.ack = s.seq;
                self.pending_pages = false;
                self.awaiting_frame = false;
            }
            Msg::DistantView { .. }
            | Msg::DistantTile { .. }
            | Msg::Chunk3d { .. }
            | Msg::UnloadColumn { .. }
            | Msg::EquipmentState { .. } => self.require_login()?,
            _ => anyhow::bail!("unexpected A2 message"),
        }
        Ok(())
    }
}

// Hand-encoded R6 protocol/src/voxel.rs Snapshot3d. Keep independent of
// ServerMessage::World3d so a later frame wrapper cannot update the fixture.
pub(super) const WORLD35: &[u8] = b"\x81\xa7World3d\x9b\xc0\x07\
    \x93\x93\xca\x3f\x80\x00\x00\xca\x42\x00\x00\x00\xca\x40\x00\x00\x00\
    \x93\xca\x00\x00\x00\x00\xca\x3f\x00\x00\x00\xca\x00\x00\x00\x00\xc2\
    \xc3\x90\x90\x59\x93\xdc\x00\x24\
    \xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\
    \xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\
    \xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\xc0\
    \x09\x02\x91\x93\xa2ok\x03\x04\xc0\xa0";

fn welcome(id: u32) -> Msg {
    Msg::Welcome3d {
        player_id: id,
        seed: 12345,
        rotation: [0.5, -0.25],
    }
}

fn clock() -> Msg {
    Msg::ClockSync {
        mode: GameMode::Sandbox,
        clock: Default::default(),
    }
}

pub(super) fn login(id: u32) -> Vec<u8> {
    let mut bytes = rmp_serde::to_vec(&welcome(id)).unwrap();
    rmp_serde::encode::write(&mut bytes, &clock()).unwrap();
    bytes.extend_from_slice(CATALOG35);
    bytes
}

#[test]
fn v35_is_not_a_production_catalog() {
    let err = rmp_serde::from_read::<_, Msg>(&CATALOG35[..]).unwrap_err();
    assert!(
        err.to_string().contains("missing or invalid vehicle part"),
        "{err}"
    );
}

#[test]
fn pinned_control_cannot_be_claimed_by_a_short_stream() {
    let bytes = login(1);
    assert!(Reader::open(&bytes, None, None).is_err());
    assert!(Reader::open(&bytes, Some(R6_MESSAGES), None).is_err());
    assert!(Reader::open(&bytes, Some(&sha256(&login(2))), None).is_err());
    assert!(Reader::open(&bytes, None, Some(R6_MESSAGES)).is_err());
    let hash = sha256(&bytes);
    assert!(Reader::open(&bytes, Some(&hash), Some(&hash)).is_err());
    let fake=br#"{"snapshot":{"id":"sha256-257151665aa5d3076c70516f3b1a0d3074a8d52c2e56748961676517e8d9c0a8"}}"#;
    assert!(verify(
        fake,
        "8300b438abd9e705a42efd3dbd22c0b92a9356cd00d28fa1f54404c8752dc54a"
    )
    .is_err());
}

#[test]
fn compact_objects_preserve_every_field_and_boundary() -> Result<()> {
    verify(
        CATALOG35,
        "aab1cfab369809619891df4630ca2eb4851b4396f4320c6b76661f6f86bee8cb",
    )?;
    let mut reader = Reader::fixture();
    let mut bytes = login(4);
    bytes.extend_from_slice(WORLD35);
    bytes.extend_from_slice(&login(5));
    let mut rest = bytes.as_slice();
    for id in [4, 5] {
        for msg in [welcome(id), clock()] {
            let before = rest;
            let Record::Common(decoded) = reader.take(&mut rest)? else {
                panic!()
            };
            assert_eq!(*decoded, msg);
            assert_eq!(
                rmp_serde::to_vec(&msg)?,
                before[..before.len() - rest.len()]
            );
        }
        assert!(reader.rows.is_none());
        assert_eq!(reader.ack, 0);
        assert!(reader.finish_sample().is_err());
        let before = rest;
        assert!(matches!(reader.take(&mut rest)?, Record::Catalog35));
        let rows = reader.rows.as_ref().unwrap();
        assert_eq!(rows.len(), 58);
        assert!(rows.windows(2).all(|pair| pair[0].id < pair[1].id));
        assert_eq!(before.len() - rest.len(), CATALOG35.len());
        assert_eq!(rmp_serde::to_vec(rows)?, CATALOG35[CATALOG_TAG.len()..]);
        if id == 4 {
            let Record::BareWorld(snapshot) = reader.take(&mut rest)? else {
                panic!()
            };
            assert_eq!(reader.ack, 7);
            assert_eq!(snapshot.log[0].text, "ok");
            assert_eq!(rmp_serde::to_vec(&snapshot)?, WORLD35[WORLD_TAG.len()..]);
            assert_eq!(rest, login(5));
        }
    }
    assert!(rest.is_empty());
    assert_eq!(reader.session, 2);
    reader.finish_sample()
}

fn feed(reader: &mut Reader, mut bytes: &[u8]) -> Result<()> {
    while !bytes.is_empty() {
        let before = bytes;
        if let Err(e) = reader.take(&mut bytes) {
            assert_eq!(before, bytes);
            return Err(e);
        }
    }
    reader.finish_sample()
}

#[test]
fn missing_duplicate_mixed_and_corrupt_logins_fail_closed() -> Result<()> {
    let valid = login(1);
    let prefix = &valid[..valid.len() - CATALOG35.len()];
    let hello = rmp_serde::to_vec(&welcome(1))?;
    let sync = rmp_serde::to_vec(&clock())?;
    let survival = rmp_serde::to_vec(&Msg::ClockSync {
        mode: GameMode::Survival,
        clock: Default::default(),
    })?;
    let wrong_seed = rmp_serde::to_vec(&Msg::Welcome3d {
        player_id: 1,
        seed: 12346,
        rotation: [0.; 2],
    })?;
    let mut altered = valid.clone();
    *altered.last_mut().unwrap() ^= 1;
    for bad in [
        &[][..],
        CATALOG35,
        &valid[1..],
        &valid[..valid.len() - 1],
        &altered,
        prefix,
        &login(0),
        &[wrong_seed.as_slice(), &sync, CATALOG35].concat(),
        &[hello.as_slice(), CATALOG35].concat(),
        &[hello.as_slice(), &survival, CATALOG35].concat(),
        &[prefix, &sync, CATALOG35].concat(),
        &[prefix, WORLD35].concat(),
        &[prefix, &valid].concat(),
        &[valid.as_slice(), prefix].concat(),
        &[valid.as_slice(), CATALOG35].concat(),
        &[valid.as_slice(), &valid, &valid].concat(),
        &[valid.as_slice(), b"\xc1"].concat(),
    ] {
        assert!(
            feed(&mut Reader::fixture(), bad).is_err(),
            "accepted {} bytes",
            bad.len()
        );
    }
    let mut normal = Reader::open(&valid, Some(&sha256(&valid)), None)?;
    let err = feed(&mut normal, &valid).unwrap_err();
    assert!(
        err.to_string().contains("missing or invalid vehicle part"),
        "{err}"
    );
    Ok(())
}

#[test]
fn world35_requires_a_compact_valid_sandbox_snapshot() -> Result<()> {
    let mut reader = Reader::fixture();
    feed(&mut reader, &login(1))?;
    feed(&mut reader, WORLD35)?;
    feed(&mut reader, &rmp_serde::to_vec(&clock())?)?;
    let mut stale = WORLD35.to_vec();
    stale[WORLD_TAG.len() + 2] = 6;
    let mut invalid = WORLD35.to_vec();
    // First body coordinate, float32 +infinity.
    invalid[WORLD_TAG.len() + 6..WORLD_TAG.len() + 10]
        .copy_from_slice(&f32::INFINITY.to_be_bytes());
    let alternate = [&b"\x81\xd9\x07World3d"[..], &WORLD35[WORLD_TAG.len()..]].concat();
    for bad in [
        &WORLD35[..WORLD35.len() - 1],
        &stale,
        &invalid,
        &alternate,
        b"\x81\xa7World3d\x91\xc0",
    ] {
        assert!(feed(&mut reader, bad).is_err());
        assert_eq!(reader.ack, 7);
    }
    Ok(())
}

#[test]
fn repeated_clock_is_valid_but_reversed_clock_breaks_a_recording() -> Result<()> {
    let mut reader = Reader::fixture();
    feed(&mut reader, &login(1))?;
    let mut earlier = exa_protocol::WorldClock::default();
    for _ in 0..4 {
        earlier.advance_tick();
    }
    let mut later = earlier;
    later.advance_tick();
    let sync = |clock| {
        rmp_serde::to_vec(&Msg::ClockSync {
            mode: GameMode::Sandbox,
            clock,
        })
    };
    feed(&mut reader, &sync(later)?)?;
    feed(&mut reader, &sync(later)?)?;
    let err = feed(&mut reader, &sync(earlier)?).unwrap_err();
    assert!(err.to_string().contains("clock regression"));
    let err = feed(&mut reader, &login(2)).unwrap_err();
    assert!(err.to_string().contains("clock regression"));
    Ok(())
}
