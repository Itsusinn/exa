//! Test-only R10 controls. Both parent modules are behind cfg(test).
use anyhow::{ensure, Result};
use exa_protocol::{GameMode, ServerMessage as Msg};
use std::{fmt::Write, io::Cursor};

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

pub(super) struct Reader {
    pending_pages: bool,
    awaiting_frame: bool,
    phase: Phase,
    pub(super) session: u64,
    ack: u32,
    last_sync: exa_protocol::WorldClock,
}

impl Reader {
    pub(super) fn open(bytes: &[u8], expected: &str) -> Result<Self> {
        verify(bytes, expected)?;
        Ok(Self {
            pending_pages: false,
            awaiting_frame: false,
            phase: Phase::Welcome,
            session: 0,
            ack: 0,
            last_sync: Default::default(),
        })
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

    pub(super) fn take(&mut self, rest: &mut &[u8]) -> Result<Msg> {
        let mut input = Cursor::new(&rest[..rest.len().min(exa_codec::frame::MAX_BODY)]);
        let msg = rmp_serde::from_read(&mut input)?;
        self.accept(&msg)?;
        *rest = &rest[input.position() as usize..];
        Ok(msg)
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
                self.awaiting_frame = true;
                self.ack = 0;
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
                    self.phase == Phase::Catalog,
                    "unexpected production catalog"
                );
                self.phase = Phase::Ready;
            }
            Msg::GroundPage(_) => {
                self.require_login()?;
                self.pending_pages = true;
            }
            Msg::World3d(frame) => {
                self.require_login()?;
                let s = &frame.snapshot;
                ensure!(
                    s.seq >= self.ack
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
    rmp_serde::encode::write(
        &mut bytes,
        &Msg::ItemCatalog(exa_catalog::registry().unwrap().clone()),
    )
    .unwrap();
    bytes
}
