//! Observe one claimed deadline through two independent V panels and a server restart.
use super::*;
use exa_client::local_server::{LocalEvent, LocalServer};
use exa_native_client::settings::Mode as Launch;
use exa_protocol::community::{Action as Resident, Holder, Notice, NoticeState, Phase};
use std::io::Write;

const NPC: u32 = 0x8280_0800;
const DUE: u64 = 14_400;
const POST: u64 = 15_300;
const NEXT: u64 = 18_000;
const NAMES: [&str; 2] = ["owner", "witness"];

fn notice(f: &Frame<'_>) -> Notice {
    let online = f.world.online().unwrap();
    let npc = online.scene().unwrap().rows().resident(NPC).unwrap();
    assert_eq!(npc.faction, 1);
    let n = *online.notices().unwrap().get(NPC).unwrap();
    assert_eq!((n.id, n.created_at), (NPC, 0));
    assert!((DUE - 360..NEXT).contains(&n.tick));
    let (serial, supply, state) = if n.tick < DUE {
        (
            1,
            DUE,
            NoticeState::Claimed {
                quantity: 2,
                deadline: DUE,
            },
        )
    } else if n.tick < POST {
        (1, NEXT, NoticeState::Waiting { ready_at: POST })
    } else {
        (
            2,
            NEXT,
            NoticeState::Posted {
                quantity: 2,
                deadline: NEXT,
            },
        )
    };
    assert_eq!((n.serial, n.next_supply, n.state), (serial, supply, state));
    n
}

fn verify(d: &Driver, owner: bool) -> Notice {
    let f = d.game.frame();
    assert!(f.connected && f.flow == Flow::World && !f.local_running && !f.local_error);
    let n = notice(&f);
    let private = f.world.online().unwrap().private().unwrap();
    assert_eq!(
        (private.player_id, private.generation),
        (f.world.player_id, 1)
    );
    assert_eq!(private.elapsed_ticks, n.tick);
    let mine = owner && n.tick < DUE;
    let score = -i8::from(owner && !mine);
    assert_eq!(
        (private.scores.valley_aid, private.scores.road_crew),
        (score, 0)
    );
    let page = &private.tracking;
    assert_eq!(page.total, u32::from(mine));
    assert!(page.next_after.is_none() && page.after.is_none());
    assert_eq!(page.rows.len(), usize::from(mine));
    if mine {
        let row = &page.rows[0];
        assert_eq!(
            (row.id, row.serial, row.quantity, row.tick, row.deadline),
            (NPC, 1, 2, n.tick, DUE)
        );
    }
    if !owner {
        assert!(private.selection.is_none() && private.receipt.is_none());
    }
    assert_eq!(f.world.inventory.revision, 0);
    n
}

fn labels(d: &mut Driver, owner: bool) {
    let n = verify(d, owner);
    let mine = owner && n.tick < DUE;
    let score = -i8::from(owner && !mine);
    let summary = format!(
        "委托追踪  ·  共 {} 项    河谷声望 {score}    道路声望 0",
        u8::from(mine)
    );
    let mut counts = [0; 3];
    let out = d.render(vec![], |full| {
        for shape in &full.shapes {
            let egui::Shape::Text(t) = &shape.shape else {
                continue;
            };
            let text = t.galley.text();
            let index = if text == summary {
                0
            } else if text.starts_with("河谷救援队 #1  饮用水 × 2") {
                1
            } else if text == "刷新首页" {
                2
            } else {
                continue;
            };
            let rect = t.galley.rect.translate(t.pos.to_vec2());
            assert!(
                !t.galley.elided && rect.is_positive() && shape.clip_rect.contains_rect(rect),
                "Clipped label {index} {rect:?} clip={:?}",
                shape.clip_rect
            );
            counts[index] += 1;
        }
    });
    assert!(out.request.is_none() && out.error.is_none());
    assert_eq!(counts, [1, usize::from(mine), 1]);
    assert_eq!(
        d.state
            .controls
            .hits
            .iter()
            .filter(|(k, _)| matches!(k, Control::Row(_)))
            .count(),
        usize::from(mine)
    );
}

fn talk(d: &mut Driver) {
    d.idle();
    let key = d.find(|a| matches!(a, Action::Resident(Resident::View { id: NPC })));
    let r = d.click(key).request.unwrap();
    assert_eq!(r.dispatch(&mut d.state, &mut d.game).dispatch, Some(Ok(())));
    d.wait(|f| {
        f.world
            .online()
            .unwrap()
            .private()
            .unwrap()
            .selection
            .is_some()
    });
    assert!(matches!(
        d.state.feedback().resident,
        Status::Completed(1, _)
    ));
    d.idle();
}

fn quote(d: &Driver) {
    let f = d.game.frame();
    let n = notice(&f);
    let p = f.world.online().unwrap().private().unwrap();
    let Some(frontier::Selection::Resident(panel)) = &p.selection else {
        panic!("Missing resident quote")
    };
    assert_eq!(
        (panel.key.id, panel.tick, panel.serial),
        (NPC, n.tick, n.serial)
    );
    assert_eq!(panel.scores, p.scores);
    assert_eq!((panel.stock.bandages, panel.stock.drinks), (11, 0));
    let (revision, phase) = if n.tick < DUE {
        (
            3,
            Phase::Active {
                opened_at: 0,
                quantity: 2,
                holder: Holder::Mine { accepted_at: 0 },
            },
        )
    } else if n.tick < POST {
        (4, Phase::Waiting { ready_at: POST })
    } else {
        (
            5,
            Phase::Active {
                opened_at: POST,
                quantity: 2,
                holder: Holder::Posted,
            },
        )
    };
    assert_eq!((panel.key.revision, panel.phase), (revision, phase));
    assert!(p
        .receipt
        .as_ref()
        .is_some_and(|r| r.request_id == 1 && r.success));
}

fn observe_until(clients: &mut [Driver; 2], target: u64) {
    let end = Instant::now() + Duration::from_secs(50);
    let bags = clients
        .each_ref()
        .map(|d| d.game.frame().world.inventory.clone());
    loop {
        assert!(
            Instant::now() < end,
            "Authority never reached tick {target}"
        );
        let mut ticks = [0; 2];
        for (i, d) in clients.iter_mut().enumerate() {
            let _ = d.game.tick(0.);
            d.state.observe(&mut d.game);
            ticks[i] = verify(d, i == 0).tick;
            assert_eq!(d.game.frame().world.inventory, bags[i]);
        }
        quote(&clients[0]);
        if ticks.iter().all(|&t| t >= target) {
            for (i, d) in clients.iter_mut().enumerate() {
                labels(d, i == 0);
            }
            let [a, mut b] = clients.each_ref().map(|d| notice(&d.game.frame()));
            b.tick = a.tick;
            assert_eq!(a, b);
            eprintln!(
                "Public and private checks ticks={ticks:?} state={:?}",
                a.state
            );
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn login(d: &mut Driver, start: &Startup) {
    let _ = d.game.start(start, Launch::Multiplayer).unwrap();
    d.wait(|f| {
        f.connected
            && f.flow == Flow::World
            && f.world
                .online()
                .and_then(|o| o.notices())
                .and_then(|n| n.get(NPC))
                .is_some()
            && f.world.terrain.blocks.len() == 392
    });
    let f = d.game.frame();
    let p = f.world.online().unwrap().private().unwrap();
    assert!(p.selection.is_none() && p.receipt.is_none() && p.tracking.request_id == 0);
    assert!(f.frontier_source.is_some());
}

fn refresh(d: &mut Driver, owner: bool) {
    d.open_v();
    labels(d, owner);
    d.refresh(1);
    d.receipt(1);
    labels(d, owner);
}

fn disconnected([owner, witness]: &mut [Driver; 2], start: &Startup) {
    let f = owner.game.frame();
    let source = f.frontier_source;
    let previous = f.world.player_id;
    let bag = f.world.inventory.clone();
    owner.close_v(Key::V, egui::Key::V);
    let _ = owner.game.disconnect();
    owner.wait(|f| !f.connected && !f.shutdown_pending && f.flow == Flow::Home);
    witness.wait(|f| {
        f.world
            .actors
            .iter()
            .all(|a| a.kind != 0 || a.id != previous)
    });
    let tick = verify(witness, false).tick;
    assert!(tick < DUE);
    witness.wait(|f| notice(f).tick >= DUE);
    labels(witness, false);
    let due = verify(witness, false).tick;
    assert!(due < POST);
    login(owner, start);
    let f = owner.game.frame();
    assert_ne!(f.frontier_source, source);
    assert_eq!(f.world.inventory, bag);
    assert!((DUE..POST).contains(&verify(owner, true).tick));
    refresh(owner, true);
    talk(owner);
    eprintln!("Owner offline before deadline at {tick}, witness saw default at {due}, owner returned on new connection");
}

fn exercise(clients: &mut [Driver; 2], restart: bool, offline: bool, start: &Startup) {
    for (i, d) in clients.iter_mut().enumerate() {
        let n = verify(d, i == 0);
        assert!(if restart {
            n.tick >= POST
        } else {
            n.tick < DUE
        });
        refresh(d, i == 0);
    }
    talk(&mut clients[0]);
    if !restart {
        observe_until(clients, DUE - 360);
        let d = &mut clients[0];
        let deliver =
            d.find(|a| matches!(a, Action::Resident(Resident::Deliver { serial: 1, .. })));
        let old = d.click(deliver).request.unwrap();
        let ticket = old.ticket;
        if offline {
            disconnected(clients, start);
        }
        observe_until(clients, DUE);
        let d = &mut clients[0];
        assert_eq!(
            old.dispatch(&mut d.state, &mut d.game).dispatch,
            Some(Err(CommandError::Stale))
        );
        assert_eq!(
            d.state.model.press(&mut d.game, ticket).dispatch,
            Some(Err(CommandError::Stale))
        );
        assert!(d
            .game
            .frame()
            .world
            .online()
            .unwrap()
            .dialogue()
            .unwrap()
            .pending_resident()
            .is_none());
    }
    observe_until(clients, POST);
    let _ = clients[0].find(|a| matches!(a, Action::Resident(Resident::Accept { serial: 2, .. })));
    for d in clients {
        d.close_v(Key::V, egui::Key::V);
    }
}

fn event(server: &mut LocalServer) -> LocalEvent {
    let end = Instant::now() + Duration::from_secs(45);
    loop {
        if let Some(e) = server.poll() {
            return e;
        }
        assert!(Instant::now() < end, "Server timeout");
        thread::sleep(Duration::from_millis(5));
    }
}

fn session(
    dir: &Path,
    clients: &mut [Driver; 2],
    restart: bool,
    offline: bool,
    previous: &mut [Option<u64>; 2],
) {
    let mut server = LocalServer::start(dir.join("world.bin")).unwrap();
    let LocalEvent::Ready(address, bytes) = event(&mut server) else {
        panic!("Local startup failed")
    };
    assert!(address.ip().is_loopback());
    let cert = dir.join(if restart { "second.der" } else { "first.der" });
    fs::File::create_new(&cert)
        .unwrap()
        .write_all(&bytes)
        .unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let starts = NAMES.map(|name| {
            Startup::resolve(
                [
                    "--connect",
                    "--server",
                    &address.to_string(),
                    "--cert",
                    cert.to_str().unwrap(),
                    "--name",
                    name,
                ],
                dir,
                Some(dir),
                |_| None,
            )
            .unwrap()
        });
        for i in if restart { [1, 0] } else { [0, 1] } {
            login(&mut clients[i], &starts[i]);
            let f = clients[i].game.frame();
            assert_ne!(f.frontier_source, previous[i]);
            assert_eq!(
                f.world.player_id,
                if restart { 2 - i as u32 } else { i as u32 + 1 }
            );
        }
        exercise(clients, restart, offline, &starts[0]);
        *previous = clients.each_ref().map(|d| d.game.frame().frontier_source);
    }));
    for d in clients {
        let exiting = restart || result.is_err();
        let _ = if exiting {
            d.game.request_exit()
        } else {
            d.game.disconnect()
        };
        d.wait(|f| {
            !f.connected
                && !f.shutdown_pending
                && f.flow == if exiting { Flow::Exited } else { Flow::Home }
        });
        assert_eq!(d.state.feedback().page, Status::Idle);
        assert_eq!(d.state.feedback().resident, Status::Idle);
    }
    server.stop();
    let LocalEvent::Finished(done) = event(&mut server) else {
        panic!("Missing server shutdown")
    };
    done.unwrap();
    let _locks = ["world.bin.lock", "owner.uuid.lock", "witness.uuid.lock"].map(|name| {
        let lock = fs::File::open(dir.join(name)).unwrap();
        assert_eq!(lock.metadata().unwrap().len(), 0);
        lock.try_lock().unwrap();
        lock
    });
    std::net::UdpSocket::bind(address).unwrap();
    eprintln!("Shutdown restart={restart}: verified three locks and loopback port");
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}

#[test]
#[ignore = "Requires a fresh EXA_EXPIRY_RUN checkpoint, system fonts and exclusive loopback"]
fn deadline_pair() {
    run(false);
}

#[test]
#[ignore = "Requires a fresh EXA_EXPIRY_RUN checkpoint, system fonts and exclusive loopback"]
fn offline_owner() {
    run(true);
}

fn run(offline: bool) {
    let raw = std::env::var("EXA_EXPIRY_RUN").unwrap();
    let id = raw.parse::<i64>().unwrap();
    assert!(id > 0 && raw == id.to_string());
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let dir = target.join(format!("r10-expiry-{id}"));
    for path in [&target, &dir] {
        assert!(fs::symlink_metadata(path).unwrap().is_dir());
    }
    let bytes = fs::read(dir.join("world.bin")).unwrap();
    assert!(bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let identities = NAMES.map(|name| dir.join(format!("{name}.uuid")));
    let original = identities.each_ref().map(|path| fs::read(path).unwrap());
    assert!(original[0] != original[1] && original.iter().all(|b| b.len() == 36));
    fs::File::create_new(dir.join("started")).unwrap();
    let mut clients = identities.each_ref().map(|path| {
        let mut d = Driver::new(&[]);
        assert!(d.game.set_identity_path(path.clone()));
        theme::fonts::install_windows(&d.ctx).unwrap();
        d.scale = 1.25;
        for _ in 0..2 {
            let _ = d.game.menu_presented();
        }
        d
    });
    let mut previous = [None; 2];
    for restart in [false, true] {
        session(&dir, &mut clients, restart, offline, &mut previous);
        assert!(identities.each_ref().map(|path| fs::read(path).unwrap()) == original);
    }
    assert!(fs::read(dir.join("first.der")).unwrap() != fs::read(dir.join("second.der")).unwrap());
    fs::File::create_new(dir.join("reopened")).unwrap();
}
