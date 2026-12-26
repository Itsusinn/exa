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

pub(super) fn clock_sync(mode: GameMode) -> ServerMessage {
    ServerMessage::ClockSync {
        mode,
        clock: Default::default(),
    }
}

pub(super) fn login() -> [ServerMessage; 4] {
    [
        ServerMessage::Welcome3d {
            player_id: ME,
            seed: 1,
            rotation: [0.; 2],
        },
        clock_sync(GameMode::Survival),
        ServerMessage::ItemCatalog(exa_item_catalog::registry().unwrap().clone()),
        ServerMessage::RecipeCatalog(exa_server::recipes::practice_table().unwrap().into()),
    ]
}

pub(super) fn chunks(center: [i32; 2], floor: i32) -> impl Iterator<Item = ServerMessage> {
    snapshots::chunks(center, Some(floor))
}

pub(super) fn welcome(center: [i32; 2], floor: i32) -> impl Iterator<Item = ServerMessage> {
    login().into_iter().chain(chunks(center, floor))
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
    finished: bool,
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
        self.finished
    }
}

pub(super) struct Peer {
    inbox: Rc<Inbox>,
    pub(super) outgoing: mpsc::Receiver<ClientMessage>,
}

impl Peer {
    pub(super) fn attach(session: &mut Session) -> Self {
        Self::attach_wire(session, false)
    }

    // A closed transport with no background worker retires on the next tick.
    pub(super) fn attach_finished(session: &mut Session) -> Self {
        Self::attach_wire(session, true)
    }

    fn attach_wire(session: &mut Session, finished: bool) -> Self {
        let inbox = Rc::new(Inbox::default());
        let (tx, outgoing) = mpsc::sync_channel(1);
        session.attach_test_transport(Wire {
            inbox: inbox.clone(),
            outgoing: tx,
            finished,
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

    pub(super) fn send(
        &self,
        session: &mut Session,
        messages: impl IntoIterator<Item = ServerMessage>,
    ) {
        for message in messages {
            self.push(message);
        }
        session.tick();
    }

    pub(super) fn snapshot(&self, session: &mut Session, state: Snapshot3d) {
        let update = message(session, state);
        self.send(session, [update]);
        assert!(
            session.connected(),
            "Session check failed at ack {}",
            session.model.last_ack()
        );
    }

    pub(super) fn disconnect(&self, session: &mut Session, reason: &str) {
        self.inbox
            .queue
            .borrow_mut()
            .push_back(NetworkEvent::Disconnected(reason.into()));
        session.tick();
    }

    pub(super) fn assert_input(&self, expected: u32) {
        let ClientMessage::Input3d { seq, .. } = self.outgoing.try_recv().unwrap() else {
            panic!("expected input");
        };
        assert_eq!(seq, expected);
    }

    pub(super) fn remaining(&self) -> usize {
        self.inbox.queue.borrow().len()
    }
    pub(super) fn closed(&self) -> bool {
        self.inbox.closed.get()
    }

    pub(super) fn welcome(&self) {
        for msg in welcome([0, 0], 3) {
            self.push(msg);
        }
    }

    pub(super) fn login(&self, session: &mut Session) {
        self.login_with_frame(session, frame(1, snapshot(1)));
    }

    pub(super) fn login_with_frame(&self, session: &mut Session, first: WorldFrame) {
        self.welcome();
        self.world(first);
        session.tick();
        assert!(
            session.model.ready,
            "Session check failed at ack {}",
            session.model.last_ack()
        );
    }
}
