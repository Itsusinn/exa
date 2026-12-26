//! Real login messages and authoritative frames for tests that exercise tick.
use super::*;
use exa_protocol::frontier::{ground::GroundUpdate, world::WorldFrame};
use exa_snapshot_fixtures as snapshots;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    sync::mpsc,
};

pub(super) const ME: u32 = 7;

pub(super) fn login() -> [ServerMessage; 4] {
    [
        ServerMessage::Welcome3d {
            player_id: ME,
            seed: 1,
            rotation: [0.; 2],
        },
        ServerMessage::ClockSync {
            mode: GameMode::Survival,
            clock: Default::default(),
        },
        ServerMessage::ItemCatalog(exa_catalog::registry().unwrap().clone()),
        ServerMessage::RecipeCatalog(exa_server::recipes::practice_table().unwrap().into()),
    ]
}

pub(super) fn chunks(center: [i32; 2], floor: i32) -> impl Iterator<Item = ServerMessage> {
    snapshots::chunks(center, Some(floor))
}

pub(super) fn snapshot(generation: u32) -> Snapshot3d {
    snapshots::snapshot(generation, [5.5, 4., 9.])
}

pub(super) fn dead(mut snapshot: Snapshot3d) -> Snapshot3d {
    snapshot.hp = 0;
    let owner = snapshot.survival.as_mut().unwrap();
    owner.life.died_at = Some(Default::default());
    owner.death_cause = Some(DeathCause::Combat);
    snapshot
}

pub(super) fn frame(tick: u64, mut snapshot: Snapshot3d) -> WorldFrame {
    let private = snapshot
        .survival
        .as_ref()
        .filter(|s| s.life.died_at.is_none())
        .map(|s| snapshots::private(ME, s.life.generation));
    if private.is_some() || snapshot.survival.is_none() {
        snapshot.actors.push(Actor3d {
            hp: snapshot.hp,
            ..snapshots::actor(ME, snapshot.body.position)
        });
    }
    WorldFrame {
        snapshot,
        frontier: snapshots::frontier(tick, private),
        ground: GroundUpdate::Inline,
    }
}

pub(super) fn message(session: &Session, state: Snapshot3d) -> ServerMessage {
    let tick = session.model.online().unwrap().tick().unwrap_or(0) + 1;
    ServerMessage::World3d(Box::new(frame(tick, state)))
}

#[derive(Default)]
struct Inbox {
    queue: RefCell<VecDeque<NetworkEvent>>,
    closed: Cell<bool>,
}

struct Wire {
    inbox: Rc<Inbox>,
    outgoing: mpsc::SyncSender<ClientMessage>,
}

impl Transport for Wire {
    fn send(&self, message: ClientMessage) -> Result<(), String> {
        self.outgoing.try_send(message).map_err(|e| e.to_string())
    }
    fn poll(&mut self) -> Option<NetworkEvent> {
        assert!(!self.inbox.closed.get(), "retired inbox was polled");
        self.inbox.queue.borrow_mut().pop_front()
    }
    fn close(&mut self) {
        self.inbox.closed.set(true);
    }
    fn finished(&self) -> bool {
        false
    }
}

pub(super) struct Peer {
    inbox: Rc<Inbox>,
    pub(super) outgoing: mpsc::Receiver<ClientMessage>,
}

impl Peer {
    pub(super) fn attach(session: &mut Session) -> Self {
        let inbox = Rc::new(Inbox::default());
        let (tx, outgoing) = mpsc::sync_channel(1);
        session.attach_test_transport(Wire {
            inbox: inbox.clone(),
            outgoing: tx,
        });
        Self { inbox, outgoing }
    }

    pub(super) fn push(&self, msg: ServerMessage) {
        self.inbox
            .queue
            .borrow_mut()
            .push_back(NetworkEvent::Message(msg));
    }

    pub(super) fn world(&self, world: WorldFrame) {
        self.push(ServerMessage::World3d(Box::new(world)));
    }

    pub(super) fn remaining(&self) -> usize {
        self.inbox.queue.borrow().len()
    }
    pub(super) fn closed(&self) -> bool {
        self.inbox.closed.get()
    }

    pub(super) fn welcome(&self) {
        for msg in login().into_iter().chain(chunks([0, 0], 3)) {
            self.push(msg);
        }
    }

    pub(super) fn login(&self, session: &mut Session) {
        self.welcome();
        self.world(frame(1, snapshot(1)));
        session.tick();
        assert!(
            session.model.ready,
            "Session check failed at ack {}",
            session.model.last_ack()
        );
    }
}
