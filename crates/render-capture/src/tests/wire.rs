//! Current sandbox frame fixture.
use exa_protocol::{
    frontier::{
        frame::FrontierSnapshot, ground::GroundUpdate, notices::Notices, world::WorldFrame,
    },
    Actor3d, ServerMessage, Snapshot3d,
};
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
