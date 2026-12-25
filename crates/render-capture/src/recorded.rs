//! Bounded A2-only decoding. Never used by login or the live collector.
use super::*;
use exa_codec::frame;
use std::io::Cursor;

pub struct RecordedMessage(ServerMessage);

impl From<ServerMessage> for RecordedMessage {
    fn from(msg: ServerMessage) -> Self {
        Self(msg)
    }
}

impl RecordedMessage {
    pub fn take(version: u32, rest: &mut &[u8]) -> Result<Self> {
        ensure!(version == 3, "unsupported capture version");
        let input = &rest[..rest.len().min(frame::MAX_BODY)];
        ensure!(
            matches!(input, [0x81, 0xa0..=0xbf, ..]),
            "expected compact A2 tag"
        );
        let mut stream = Cursor::new(input);
        let msg: ServerMessage = rmp_serde::from_read(&mut stream)?;
        let consumed = stream.position() as usize;
        ensure!(
            rmp_serde::to_vec(&msg)? == input[..consumed],
            "noncanonical capture message"
        );
        *rest = &rest[consumed..];
        Ok(Self(msg))
    }

    pub fn body(version: u32, mut bytes: &[u8]) -> Result<Self> {
        let message = Self::take(version, &mut bytes)?;
        ensure!(bytes.is_empty(), "trailing A2 frame bytes");
        Ok(message)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(rmp_serde::to_vec(&self.0)?)
    }

    pub fn common(&self) -> &ServerMessage {
        &self.0
    }

    pub fn apply_at(self, source: u64, rx: &mut Receiver) -> Result<()> {
        rx.apply_from(source, self.0)
    }

    pub fn apply(self, rx: &mut Receiver) -> Result<()> {
        rx.apply(self.0)
    }
}
