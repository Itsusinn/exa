//! Protocol 37 uses compact MessagePack inside a bounded, length-prefixed frame.
//! The stream adapters own I/O and decide how to handle malformed messages.
use crate::{ClientMessage, ServerMessage};
use exa_codec::frame;
use std::io::{self, ErrorKind};

pub use exa_codec::frame::HEADER;

/// The length and the original serialized body travel together without concatenation.
#[derive(Debug)]
pub struct Frame {
    header: [u8; HEADER],
    body: Vec<u8>,
}

impl Frame {
    pub fn from_body(body: Vec<u8>) -> io::Result<Self> {
        let (header, _) = frame::encode(&body)
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "message too large"))?;
        Ok(Self { header, body })
    }

    pub fn parts(&self) -> (&[u8; HEADER], &[u8]) {
        (&self.header, &self.body)
    }

    pub fn decode_client(&self) -> Result<ClientMessage, rmp_serde::decode::Error> {
        rmp_serde::from_slice(&self.body)
    }

    pub fn decode_server(&self) -> Result<ServerMessage, rmp_serde::decode::Error> {
        rmp_serde::from_slice(&self.body)
    }
}

fn encode(message: &impl serde::Serialize) -> io::Result<Frame> {
    Frame::from_body(rmp_serde::to_vec(message).map_err(io::Error::other)?)
}

impl ClientMessage {
    pub fn encode_frame(&self) -> io::Result<Frame> {
        encode(self)
    }
}

impl ServerMessage {
    pub fn encode_frame(&self) -> io::Result<Frame> {
        encode(self)
    }
}

/// A checked prefix authorizes exactly one body allocation and stream read.
pub struct Incoming {
    header: [u8; HEADER],
    length: frame::Body,
    body: Vec<u8>,
}

impl Incoming {
    pub fn new(header: [u8; HEADER]) -> io::Result<Self> {
        let length = frame::decode(&header).map_err(|error| match error {
            frame::Error::TooLarge(size) => {
                io::Error::new(ErrorKind::InvalidData, format!("frame too large: {size}"))
            }
            frame::Error::ShortHeader => {
                io::Error::new(ErrorKind::UnexpectedEof, "read frame length")
            }
        })?;
        let body = length.buffer();
        Ok(Self {
            header,
            length,
            body,
        })
    }

    pub fn buffer(&mut self) -> &mut [u8] {
        &mut self.body
    }

    pub fn finish(self) -> io::Result<Frame> {
        let body = self
            .length
            .finish(self.body)
            .ok_or_else(|| io::Error::new(ErrorKind::UnexpectedEof, "read frame body"))?;
        Ok(Frame {
            header: self.header,
            body,
        })
    }
}
