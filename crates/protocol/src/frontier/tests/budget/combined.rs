use super::{sample, Snapshot3d, MAX_BODY};
use crate::{
    frontier::frame::FrontierSnapshot, GameMode, GroundItem3d, ItemRegistry, FIELD_SUPPLIES,
    MAX_ITEM_KEY,
};
use exa_codec::frame;
use fixture::{recipient, View};
use rmp_serde::{from_slice, to_vec};

mod catalog;
mod fixture;
mod world;

const SAVED_ITEMS: usize = 100_000;
fn ground(index: usize) -> GroundItem3d {
    assert!(index < SAVED_ITEMS);
    GroundItem3d {
        id: 0x7000_0000 + index as u32,
        position: [8.5, 24., 8.5],
        item_id: FIELD_SUPPLIES.into(),
        instance: None,
    }
}
