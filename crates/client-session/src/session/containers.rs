//! Open has no request ID. The server handles Ping after Open on the same
//! ordered stream and queues Pong alongside live snapshots. Discard every
//! container publication before that marker, even for a matching coordinate.
use super::*;

#[derive(Default)]
pub(super) struct Containers {
    seq: u32,
    access: Access,
}

#[derive(Default)]
enum Access {
    #[default]
    Closed,
    Closing(u32),
    Watching {
        position: [i32; 3],
        player: u32,
        life: u32,
        marker: Marker,
    },
    Denied,
}

#[derive(PartialEq)]
enum Marker {
    Unsent,
    Sent,
    Confirmed,
}

impl Session {
    pub fn container(&mut self, command: ContainerCommand) {
        if let Err(error) = self.send_container(command) {
            self.model.container_error = error;
        }
    }

    /// Return the enqueue result directly, preserving the last published container error.
    pub fn send_container(&mut self, command: ContainerCommand) -> Result<(), String> {
        let life = self.life_generation();
        if command == ContainerCommand::Close {
            self.model.container = None;
            self.containers.access = Access::Closing(life);
            return self.flush_container_close();
        }
        self.flush_container_close()?;
        let wire = self.connection.transport().ok_or("连接已断开。")?;
        if let ContainerCommand::Open { position } = command {
            let seq = self
                .containers
                .seq
                .checked_add(1)
                .ok_or("请重连后再打开容器。")?;
            wire.send(ClientMessage::Container(life, command))?;
            self.model.container = None;
            self.containers.seq = seq;
            self.containers.access = Access::Watching {
                position,
                player: self.model.player_id,
                life,
                marker: Marker::Unsent,
            };
            self.flush_container_marker();
            Ok(())
        } else {
            wire.send(ClientMessage::Container(life, command))
        }
    }

    /// A full queue must never let a later action overtake revocation.
    pub fn flush_container_close(&mut self) -> Result<(), String> {
        if let Access::Closing(life) = self.containers.access {
            let wire = self.connection.transport().ok_or("连接已断开。")?;
            wire.send(ClientMessage::Container(life, ContainerCommand::Close))?;
            self.containers.access = Access::Closed;
        }
        Ok(())
    }

    pub(super) fn flush_container_marker(&mut self) {
        if let Access::Watching { marker, .. } = &mut self.containers.access {
            if *marker == Marker::Unsent
                && self.connection.transport().is_some_and(|wire| {
                    wire.send(ClientMessage::Ping {
                        seq: self.containers.seq,
                    })
                    .is_ok()
                })
            {
                *marker = Marker::Sent;
            }
        }
    }

    pub(super) fn observe_container_marker(&mut self, seq: u32) {
        if let Access::Watching { marker, .. } = &mut self.containers.access {
            if seq == self.containers.seq && *marker == Marker::Sent {
                *marker = Marker::Confirmed;
            }
        }
    }

    pub(super) fn publish_container(&mut self) {
        if let Access::Watching {
            position,
            player,
            life,
            ref marker,
        } = self.containers.access
        {
            if self.model.dead()
                || self.model.hp <= 0
                || self.model.player_id != player
                || self.life_generation() != life
            {
                self.container(ContainerCommand::Close);
                return;
            }
            if *marker == Marker::Confirmed {
                if self
                    .model
                    .container
                    .as_ref()
                    .is_some_and(|c| c.position == position && c.items.len() <= CONTAINER_SLOTS)
                {
                    return;
                }
                self.containers.access = Access::Denied;
            }
        }
        self.model.container = None;
    }

    pub fn container_denied(&self) -> bool {
        matches!(self.containers.access, Access::Denied)
    }

    pub(super) fn reset_containers(&mut self) {
        self.containers.access = Access::Closed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixture::{dead, frame, snapshot, Peer};

    const POS: [i32; 3] = [4, 4, 8];
    const OPEN: ContainerCommand = ContainerCommand::Open { position: POS };

    fn published(revision: u64) -> Snapshot3d {
        let mut w = snapshot(1);
        w.container = Some(Box::new(ContainerSnapshot {
            position: POS,
            revision,
            items: vec![],
        }));
        w
    }

    fn open(s: &mut Session, p: &Peer) -> u32 {
        s.container(OPEN);
        assert_eq!(
            p.outgoing.try_recv().unwrap(),
            ClientMessage::Container(1, OPEN)
        );
        // The single send slot was full until Open was drained above.
        s.tick();
        let ClientMessage::Ping { seq } = p.outgoing.try_recv().unwrap() else {
            panic!()
        };
        seq
    }

    #[test]
    fn only_a_publication_after_this_open_can_authorize_reentry() {
        let mut s = Session::default();
        let p = Peer::attach(&mut s);
        p.login(&mut s);
        let old = open(&mut s, &p);
        s.container(ContainerCommand::Close);
        assert_eq!(
            p.outgoing.try_recv().unwrap(),
            ClientMessage::Container(1, ContainerCommand::Close)
        );
        let seq = open(&mut s, &p);
        p.push(ServerMessage::Pong { seq: old });
        p.world(frame(2, published(12)));
        p.push(ServerMessage::Pong { seq });
        s.tick();
        assert!(s.model.container.is_none() && !s.container_denied());
        p.world(frame(3, published(13)));
        s.tick();
        assert_eq!(s.model.container.as_ref().unwrap().revision, 13);
        p.world(frame(4, snapshot(1)));
        p.world(frame(5, published(14)));
        s.tick();
        assert!(s.container_denied() && s.model.container.is_none());
        assert!(p.outgoing.try_recv().is_err());
    }

    #[test]
    fn an_old_login_or_different_coordinate_cannot_satisfy_open() {
        let mut s = Session::default();
        let p = Peer::attach(&mut s);
        p.login(&mut s);
        let first = open(&mut s, &p);
        let before = s.generation;
        p.login(&mut s);
        assert_ne!(before, s.generation);
        let next = open(&mut s, &p);
        assert_ne!(first, next);
        p.push(ServerMessage::Pong { seq: first });
        p.world(frame(2, published(1)));
        s.tick();
        assert!(s.model.container.is_none() && !s.container_denied());
        p.push(ServerMessage::Pong { seq: next });
        let mut wrong = published(2);
        wrong.container.as_mut().unwrap().position[0] += 1;
        p.world(frame(3, wrong));
        s.tick();
        assert!(s.model.container.is_none() && s.container_denied());
    }

    #[test]
    fn failed_close_precedes_reopen_and_cancels_unsent_ping() {
        let mut s = Session::default();
        let p = Peer::attach(&mut s);
        p.login(&mut s);
        s.container(OPEN);
        s.container(ContainerCommand::Close);
        assert!(s.send_container(OPEN).is_err());
        assert_eq!(
            p.outgoing.try_recv().unwrap(),
            ClientMessage::Container(1, OPEN)
        );
        p.world(frame(2, published(5)));
        s.tick();
        assert!(s.model.container.is_none());
        assert_eq!(
            p.outgoing.try_recv().unwrap(),
            ClientMessage::Container(1, ContainerCommand::Close)
        );
        s.tick();
        assert!(p.outgoing.try_recv().is_err());
        let seq = open(&mut s, &p);
        p.push(ServerMessage::Pong { seq });
        p.world(frame(3, dead(snapshot(1))));
        s.tick();
        assert!(s.model.container.is_none() && s.model.dead());
        assert_eq!(
            p.outgoing.try_recv().unwrap(),
            ClientMessage::Container(1, ContainerCommand::Close)
        );
        p.world(frame(4, snapshot(2)));
        s.tick();
        assert!(s.model.ready && !s.model.dead() && s.model.container.is_none());
    }
}
