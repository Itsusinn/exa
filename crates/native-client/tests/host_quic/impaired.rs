use super::*;
use exa_protocol::MAX_PENDING_INPUTS;
use std::{
    collections::VecDeque,
    io::ErrorKind,
    net::{SocketAddr, UdpSocket},
};

// Only forward opaque datagrams between this test's two loopback endpoints.
struct Link {
    socket: UdpSocket,
    server: SocketAddr,
    peer: Option<SocketAddr>,
    queue: VecDeque<(Instant, SocketAddr, Vec<u8>)>,
    counts: [usize; 2],
    impaired_until: Instant,
}

impl Link {
    fn new(server: SocketAddr) -> Self {
        assert!(server.ip().is_loopback());
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        Self {
            socket,
            server,
            peer: None,
            queue: VecDeque::new(),
            counts: [0; 2],
            impaired_until: Instant::now(),
        }
    }

    fn pump(&mut self) {
        let mut buf = [0; 65536];
        for _ in 0..256 {
            let (len, from) = match self.socket.recv_from(&mut buf) {
                Ok(packet) => packet,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => panic!("Loopback receive failed: {e}"),
            };
            let inbound = from == self.server;
            let to = if inbound {
                self.peer.unwrap()
            } else {
                assert!(from.ip().is_loopback());
                assert_eq!(*self.peer.get_or_insert(from), from);
                self.server
            };
            let mut due = Instant::now();
            if due < self.impaired_until {
                let n = &mut self.counts[usize::from(inbound)];
                *n += 1;
                if *n % 13 == 1 {
                    continue;
                }
                due += Duration::from_millis(55);
            }
            assert!(self.queue.len() < 4096);
            self.queue.push_back((due, to, buf[..len].to_vec()));
        }
        while self.queue.front().is_some_and(|p| p.0 <= Instant::now()) {
            let (_, to, bytes) = self.queue.pop_front().unwrap();
            assert_eq!(self.socket.send_to(&bytes, to).unwrap(), bytes.len());
        }
    }

    #[track_caller]
    fn until(&mut self, a: &mut Host, b: &mut Host, done: impl Fn(&Frame<'_>, &Frame<'_>) -> bool) {
        let mut observed = None;
        let mut ack = 0;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.pump();
            a.tick(0., None);
            b.tick(0., None);
            let (x, y) = (a.frame(), b.frame());
            ack = ack.max(x.world.last_ack());
            if x.world.ready {
                if let Some(actor) = y
                    .world
                    .actors
                    .iter()
                    .find(|actor| actor.kind == 0 && actor.id == x.world.player_id)
                {
                    observed = Some(actor.position);
                }
            }
            if done(&x, &y) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "Pair timeout: {x:?} {y:?} packets {:?}, ack {}, observer tick {:?}, last observed position {:?}",
                self.counts,
                ack,
                y.world.online().and_then(|o| o.tick()), observed
            );
            thread::sleep(Duration::from_millis(2));
        }
    }
}

fn sees(observer: &Frame<'_>, player: &Frame<'_>) -> bool {
    observer.world.actors.iter().any(|actor| {
        actor.kind == 0
            && actor.id == player.world.player_id
            && actor.position == player.world.authoritative_body().position
    })
}

#[test]
fn delayed_lossy_flight_converges_for_both_clients() {
    flight(Duration::from_secs(1), false);
}

#[test]
#[ignore = "Extended QUIC stress test with sustained bidirectional loss"]
fn sustained_loss_flight() {
    flight(Duration::from_secs(120), false);
}

#[test]
#[ignore = "Two minutes of delayed lossy QUIC input and observer updates"]
fn two_minute_flight() {
    flight(Duration::from_secs(120), true);
}

fn flight(duration: Duration, endurance: bool) {
    let (mut a, dir) = isolated("impaired");
    let mut b = Host::default();
    assert!(b.set_identity_path(dir.join("observer.uuid")));
    let mut server =
        exa_local_server::start(dir.join("world.bin"), exa_protocol::GameMode::Sandbox).unwrap();
    let LocalEvent::Ready(addr, der) = server_event(&mut server) else {
        panic!("Server failed")
    };
    let cert = dir.join("server.der");
    fs::write(&cert, der).unwrap();
    let mut link = Link::new(addr);
    let remote = |address: SocketAddr, name: &str| Destination::Multiplayer {
        address: address.to_string(),
        name: name.into(),
        certificate: cert.to_str().unwrap().into(),
    };
    a.enter(remote(link.socket.local_addr().unwrap(), "Pilot"));
    b.enter(remote(addr, "Observer"));
    link.until(&mut a, &mut b, |x, y| {
        x.world.ready && y.world.ready && sees(x, y) && sees(y, x)
    });
    assert_ne!(a.frame().world.player_id, b.frame().world.player_id);
    let scope = a.frame().scope;
    a.dispatch(scope, Command::Chat("/fly on".into())).unwrap();
    link.until(&mut a, &mut b, |x, _| x.world.flying);
    let start = a.frame().world.authoritative_body().position[1];
    link.impaired_until = Instant::now() + duration;
    // Hold traffic until the prediction queue is full, then reject one extra step.
    let climb = PlayerInput {
        jump: true,
        ..Default::default()
    };
    for _ in 0..MAX_PENDING_INPUTS {
        a.tick(DT, Some((scope, climb)));
    }
    let frozen = a.frame().world.body;
    assert!(frozen.position[1] > start);
    let pending = a.frame().world.pending.clone();
    assert_eq!(pending.len(), MAX_PENDING_INPUTS);
    a.tick(DT, Some((scope, climb)));
    assert_eq!(a.frame().world.pending, pending);
    assert_eq!(a.frame().world.body, frozen);
    assert_eq!(a.frame().world.authoritative_body().position[1], start);
    let full_seq = pending.back().unwrap().0;
    let observer_start = b.frame().world.online().unwrap().tick().unwrap();
    let begin = Instant::now();
    link.until(&mut a, &mut b, |x, y| {
        x.world.last_ack() == full_seq && x.world.pending.is_empty() && sees(y, x)
    });
    let mut peak = 0;
    let mut last = a.frame().world.last_ack();
    eprintln!(
        "Full queue recovered after {:?}, observer ticks {}",
        begin.elapsed(),
        b.frame().world.online().unwrap().tick().unwrap() - observer_start
    );
    for step in 0..30 {
        link.until(&mut a, &mut b, |x, _| {
            x.world.pending.len() < MAX_PENDING_INPUTS
        });
        let input = PlayerInput {
            jump: step < 24,
            ..Default::default()
        };
        a.tick(DT, Some((scope, input)));
        let f = a.frame();
        let &(seq, queued) = f.world.pending.back().unwrap();
        assert_eq!(seq, last + 1);
        assert_eq!(queued, input);
        last = seq;
        peak = peak.max(f.world.pending.len());
        let until = Instant::now() + Duration::from_secs_f32(DT);
        link.until(&mut a, &mut b, |_, _| Instant::now() >= until);
    }
    link.until(&mut a, &mut b, |x, y| {
        x.world.last_ack() == last && x.world.pending.is_empty() && sees(y, x)
    });
    let f = a.frame();
    assert_eq!(f.world.body, f.world.authoritative_body());
    assert!(f.world.body.position[1] > start + 1.);
    if endurance {
        // Keep sampling even when prediction is full. Alternate vertical
        // direction by accepted sequence so rejected steps cannot cause drift.
        let base = last;
        let mut rejected = 0;
        let mut previous = last;
        let mut progress = Instant::now();
        let mut longest = Duration::ZERO;
        let mut report = Instant::now();
        let mut range = [f.world.body.position[1]; 2];
        while Instant::now() < link.impaired_until {
            let next = Instant::now() + Duration::from_secs_f32(DT);
            let up = (last - base) % 60 < 30;
            let input = PlayerInput {
                jump: up,
                descend: !up,
                ..Default::default()
            };
            a.tick(DT, Some((scope, input)));
            let x = a.frame();
            let y = b.frame();
            assert!(
                x.connected && y.connected && x.world.flying,
                "Lost connection at {last}: {x:?} {y:?}"
            );
            let &(seq, queued) = x.world.pending.back().unwrap();
            if seq == last {
                assert_eq!(x.world.pending.len(), MAX_PENDING_INPUTS);
                rejected += 1;
            } else {
                assert_eq!(seq, last + 1);
                assert_eq!(queued, input);
                last = seq;
            }
            peak = peak.max(x.world.pending.len());
            let height = y
                .world
                .actors
                .iter()
                .find(|p| p.kind == 0 && p.id == x.world.player_id)
                .unwrap()
                .position[1];
            range = [range[0].min(height), range[1].max(height)];
            let ack = x.world.last_ack();
            assert!((previous..=last).contains(&ack));
            longest = longest.max(progress.elapsed());
            if ack > previous {
                previous = ack;
                progress = Instant::now();
            }
            if report.elapsed() >= Duration::from_secs(10) {
                eprintln!("Flight {:?}: sent {last}, ack {ack}, rejected {rejected}, max gap {longest:?}, observer height {range:?}", begin.elapsed());
                report = Instant::now();
            }
            link.until(&mut a, &mut b, |_, _| Instant::now() >= next);
        }
        eprintln!("Endurance {:?}: sent {last}, rejected {rejected}, max gap {longest:?}, observer height {range:?}", begin.elapsed());
        assert!(range[1] - range[0] > 2.);
        link.until(&mut a, &mut b, |x, y| {
            x.world.last_ack() == last && x.world.pending.is_empty() && sees(y, x)
        });
        assert_eq!(a.frame().world.body, a.frame().world.authoritative_body());
    }
    eprintln!(
        "Datagrams {:?}, peak pending {peak}, final ack {last}",
        link.counts
    );
    assert!(link.counts.iter().all(|&n| n > 0));
    let before = a.frame().world.distant.tiles.len();
    link.impaired_until = Instant::now();
    link.until(&mut a, &mut b, |x, y| {
        x.world.terrain.blocks.len() == 392
            && y.world.terrain.blocks.len() == 392
            && x.world.distant.tiles.len() > before
            && sees(y, x)
    });
    eprintln!(
        "Recovered both near volumes, pilot tiles {before} -> {}",
        a.frame().world.distant.tiles.len()
    );
    a.disconnect();
    b.disconnect();
    link.until(&mut a, &mut b, |x, y| idle(x) && idle(y));
    server.stop();
    assert!(matches!(
        server_event(&mut server),
        LocalEvent::Finished(Ok(()))
    ));
}
