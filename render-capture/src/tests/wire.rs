//! Independent compact historical fixtures shared with the loopback tests.
use anyhow::Result;
use exa_protocol::{
    frontier::{
        frame::FrontierSnapshot, ground::GroundUpdate, notices::Notices, world::WorldFrame,
    },
    Actor3d, ItemDefinition, ServerMessage, Snapshot3d,
};
use serde::Serialize;

#[derive(Serialize)]
enum Old {
    ItemCatalog(Vec<ItemDefinition>),
    World3d(Box<Snapshot3d>),
}

// The only v36 asset change was these five additions to crafting.json.
pub fn catalog36() -> Result<Vec<u8>> {
    let mut rows: Vec<ItemDefinition> = serde_json::from_str(include_str!("r6-items.json"))?;
    rows.extend(serde_json::from_str::<Vec<ItemDefinition>>(include_str!(
        "v36-vehicles.json"
    ))?);
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(rows.len(), 63);
    Ok(rmp_serde::to_vec(&Old::ItemCatalog(rows))?)
}

pub fn snapshot() -> Snapshot3d {
    Snapshot3d {
        survival: None,
        seq: 123,
        body: Default::default(),
        flying: true,
        actors: vec![],
        items: vec![],
        hp: 100,
        inventory: Default::default(),
        log: vec![],
        container: None,
        container_error: String::new(),
    }
}

pub fn old_world(s: Snapshot3d) -> Result<Vec<u8>> {
    Ok(rmp_serde::to_vec(&Old::World3d(Box::new(s)))?)
}

pub fn frame(tick: u64, ack: u32, ground: GroundUpdate) -> ServerMessage {
    let mut snapshot = snapshot();
    snapshot.seq = ack;
    snapshot.actors.push(Actor3d {
        id: 1,
        kind: 0,
        position: snapshot.body.position,
        yaw: 0.,
        hp: 100,
        max_hp: 100,
    });
    let mut clock = exa_protocol::WorldClock::default();
    clock.advance_tick();
    ServerMessage::World3d(Box::new(WorldFrame {
        snapshot,
        frontier: FrontierSnapshot {
            tick,
            clock,
            scene: Default::default(),
            notices: Notices::new(vec![]).unwrap(),
            private: None,
        },
        ground,
    }))
}
