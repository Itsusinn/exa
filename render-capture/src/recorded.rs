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

#[derive(Deserialize, Serialize)]
enum Login35 {
    ItemCatalog(Vec<ItemDefinition>),
}

enum Payload {
    Common(Box<ServerMessage>),
    Catalog(Login35),
}

/// An offline object with its original wire representation. Historical rows
/// are intentionally never promoted to a production ItemRegistry.
pub struct RecordedMessage(Payload);

impl From<ServerMessage> for RecordedMessage {
    fn from(msg: ServerMessage) -> Self {
        Self(Payload::Common(Box::new(msg)))
    }
}

impl RecordedMessage {
    pub fn take(version: u32, rest: &mut &[u8]) -> Result<Self> {
        ensure!(matches!(version, 1 | 2), "unknown A2 layout");
        let input = &rest[..rest.len().min(frame::MAX_BODY)];
        let (payload, consumed) = if version == 1 && input.starts_with(TAG) {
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
            let mut stream = Cursor::new(input);
            let msg: ServerMessage = rmp_serde::from_read(&mut stream)?;
            ensure!(
                version != 1 || !matches!(msg, ServerMessage::ItemCatalog(_)),
                "noncanonical R6 catalog"
            );
            (Payload::Common(Box::new(msg)), stream.position() as usize)
        };
        *rest = &rest[consumed..];
        Ok(Self(payload))
    }

    pub fn body(version: u32, mut bytes: &[u8]) -> Result<Self> {
        let message = Self::take(version, &mut bytes)?;
        ensure!(bytes.is_empty(), "trailing A2 frame bytes");
        Ok(message)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(match &self.0 {
            Payload::Common(msg) => rmp_serde::to_vec(msg)?,
            Payload::Catalog(catalog) => rmp_serde::to_vec(catalog)?,
        })
    }

    pub fn common(&self) -> Option<&ServerMessage> {
        match &self.0 {
            Payload::Common(msg) => Some(msg),
            Payload::Catalog(_) => None,
        }
    }

    pub fn apply(self, rx: &mut Receiver) -> Result<()> {
        let ready = rx.model.item_registry.is_some() || rx.r6_items.is_some();
        let awaiting = rx.session > 0 && rx.model.calendar.is_some() && !ready;
        match self.0 {
            Payload::Catalog(Login35::ItemCatalog(rows)) => {
                ensure!(awaiting, "unexpected R6 catalog");
                rx.r6_items = Some(rows);
            }
            Payload::Common(msg) => {
                match msg.as_ref() {
                    ServerMessage::Welcome3d { .. } => {
                        ensure!(rx.session == 0 || ready, "incomplete previous login");
                        rx.r6_items = None;
                    }
                    ServerMessage::ClockSync { .. } if rx.model.calendar.is_none() => {}
                    ServerMessage::ItemCatalog(_) => ensure!(awaiting, "unexpected catalog"),
                    _ => ensure!(ready, "missing login catalog"),
                }
                rx.apply(*msg)?;
            }
        }
        Ok(())
    }
}
