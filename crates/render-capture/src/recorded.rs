//! Bounded A2-only decoding. Never used by login or the live collector.
use super::*;
use anyhow::Context;
use exa_codec::frame;
use exa_protocol::ItemDefinition;
use ring::digest;
use std::io::Cursor;

// Compact rmp-serde encoding of R6 ServerMessage::ItemCatalog. Check the
// entire object before allocating rows. No alternate tags, padding or maps.
const TAG: &[u8] = b"\x81\xabItemCatalog";
const LENGTH: usize = 3381;
const SHA256: &str = "aab1cfab369809619891df4630ca2eb4851b4396f4320c6b76661f6f86bee8cb";
const V36_SHA256: &str = "29f60d1546e101f4f3b133135ebf2afd745a80a9ab25fbedd1382ce052596e0f";
const WORLD: &[u8] = b"\x81\xa7World3d";
const PAGE: &[u8] = b"\x81\xaaGroundPage";

// Both v35 and v36 wrote the same externally tagged 11-slot array.
#[derive(Deserialize, Serialize)]
enum LegacyWorld {
    World3d(exa_protocol::Snapshot3d),
}

#[derive(Deserialize, Serialize)]
enum Login35 {
    ItemCatalog(Vec<ItemDefinition>),
}

enum Payload {
    Common(Box<ServerMessage>),
    Catalog(Login35),
    World(Box<LegacyWorld>),
}

/// An offline object with its original wire representation. Historical rows
/// are intentionally never promoted to a production ItemRegistry.
pub struct RecordedMessage(u32, Payload);

impl From<ServerMessage> for RecordedMessage {
    fn from(msg: ServerMessage) -> Self {
        Self(3, Payload::Common(Box::new(msg)))
    }
}

impl RecordedMessage {
    pub fn take(version: u32, rest: &mut &[u8]) -> Result<Self> {
        ensure!(matches!(version, 1..=3), "unknown A2 layout");
        let input = &rest[..rest.len().min(frame::MAX_BODY)];
        ensure!(
            matches!(input, [0x81, 0xa0..=0xbf, ..]),
            "expected compact A2 tag"
        );
        ensure!(
            version == 3 || !input.starts_with(PAGE),
            "page in historical recording"
        );
        let (payload, consumed) = if version < 3 && input.starts_with(WORLD) {
            ensure!(
                input.get(WORLD.len()) == Some(&0x9b),
                "expected bare historical snapshot"
            );
            let mut stream = Cursor::new(input);
            let old: LegacyWorld = rmp_serde::from_read(&mut stream)?;
            let length = stream.position() as usize;
            ensure!(
                rmp_serde::to_vec(&old)? == input[..length],
                "noncanonical historical snapshot"
            );
            (Payload::World(Box::new(old)), length)
        } else if version == 1 && input.starts_with(TAG) {
            let bytes = input.get(..LENGTH).context("short R6 catalog")?;
            let hash = digest::digest(&digest::SHA256, bytes);
            ensure!(dataset::hex(hash) == SHA256, "wrong R6 catalog");
            let catalog: Login35 = rmp_serde::from_slice(bytes)?;
            ensure!(
                rmp_serde::to_vec(&catalog)? == bytes,
                "R6 catalog layout drift"
            );
            (Payload::Catalog(catalog), LENGTH)
        } else {
            if input.starts_with(WORLD) {
                ensure!(
                    input.get(WORLD.len()) == Some(&0x93),
                    "expected v37 world envelope"
                );
            }
            let mut stream = Cursor::new(input);
            let msg: ServerMessage = rmp_serde::from_read(&mut stream)?;
            let length = stream.position() as usize;
            match &msg {
                ServerMessage::ItemCatalog(_) => {
                    ensure!(
                        version != 1 && input.starts_with(TAG),
                        "noncanonical catalog"
                    );
                    if version == 2 {
                        let hash = digest::digest(&digest::SHA256, &input[..length]);
                        ensure!(dataset::hex(hash) == V36_SHA256, "wrong v36 catalog");
                    }
                }
                ServerMessage::World3d(_) => ensure!(
                    version == 3 && input.starts_with(WORLD),
                    "wrong world layout"
                ),
                ServerMessage::GroundPage(_) => {
                    ensure!(version == 3 && input.starts_with(PAGE), "wrong page layout")
                }
                _ => {}
            }
            (Payload::Common(Box::new(msg)), length)
        };
        *rest = &rest[consumed..];
        Ok(Self(version, payload))
    }

    pub fn body(version: u32, mut bytes: &[u8]) -> Result<Self> {
        let message = Self::take(version, &mut bytes)?;
        ensure!(bytes.is_empty(), "trailing A2 frame bytes");
        Ok(message)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(match &self.1 {
            Payload::Common(msg) => rmp_serde::to_vec(msg)?,
            Payload::Catalog(catalog) => rmp_serde::to_vec(catalog)?,
            Payload::World(world) => rmp_serde::to_vec(world)?,
        })
    }

    pub fn common(&self) -> Option<&ServerMessage> {
        match &self.1 {
            Payload::Common(msg) => Some(msg),
            Payload::Catalog(_) | Payload::World(_) => None,
        }
    }

    pub fn kind(&self, common: fn(&ServerMessage) -> &'static str) -> &'static str {
        match &self.1 {
            Payload::Common(msg) => common(msg),
            Payload::Catalog(_) => "ItemCatalog",
            Payload::World(_) => "LegacyWorld3d",
        }
    }

    /// The indexed sample or the loopback stream fixes the source before dispatch.
    pub fn apply_at(self, source: u64, rx: &mut Receiver) -> Result<()> {
        if self.0 == 3 {
            let Payload::Common(msg) = self.1 else {
                anyhow::bail!("historical object on a v37 connection")
            };
            return rx.apply_from(source, *msg);
        }
        self.apply(rx)?;
        ensure!(rx.session == source, "historical session mismatch");
        Ok(())
    }

    pub fn apply(self, rx: &mut Receiver) -> Result<()> {
        rx.bind(self.0)?;
        match self.1 {
            Payload::Catalog(Login35::ItemCatalog(rows)) => {
                ensure!(rx.awaiting_catalog(), "unexpected R6 catalog");
                rx.r6_items = Some(rows);
            }
            Payload::World(old) => {
                let LegacyWorld::World3d(snapshot) = *old;
                rx.check_snapshot(&snapshot)?;
                rx.ack = snapshot.seq;
                rx.model.apply_legacy_snapshot(snapshot);
            }
            Payload::Common(msg) => rx.dispatch(self.0, *msg)?,
        }
        Ok(())
    }
}
