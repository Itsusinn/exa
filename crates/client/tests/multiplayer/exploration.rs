//! Shared pursuit, road traversal and persistent settlement guards.
use super::*;

#[tokio::test]
async fn visible_pursuit_matches_on_both_quic_clients() {
    paired_pursuit(false).await;
}

#[tokio::test]
async fn audible_swing_beyond_sight_matches_on_both_quic_clients() {
    paired_pursuit(true).await;
}

async fn paired_pursuit(audible: bool) {
    async fn movement(recv: &mut quinn::RecvStream, start: &Actor3d) -> Vec<Actor3d> {
        let mut samples = Vec::new();
        while samples.len() < 6 {
            let s = snapshot(recv, 0).await;
            let zombie = s.actors.into_iter().find(|a| a.id == start.id).unwrap();
            let [x, _, z] = zombie.position;
            if (x - start.position[0]).hypot(z - start.position[2]) > 0.02 {
                samples.push(zombie);
            }
        }
        samples
    }

    tokio::time::timeout(Duration::from_secs(25), async {
        let manager = Arc::new(Mutex::new(VoxelWorld::new(200).unwrap()));
        let (address, cert, server) = loopback::Server::start(manager.clone());
        let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
        let (_e2, c2) = connect_endpoint(address, cert).await.unwrap();
        let (mut s1, mut r1) = c1.open_bi().await.unwrap();
        let (mut s2, mut r2) = c2.open_bi().await.unwrap();
        login(&mut s1, &mut r1, "Target").await;
        login(&mut s2, &mut r2, "Observer").await;
        let initial = snapshot(&mut r2, 0).await;
        // Use the natural surface and a regular sandbox teleport. The long
        // lane starts outside sight but inside unobstructed swing range.
        let (start, [x, y, z]) = if audible {
            // Seed 200, one metre down the western slope. 13 horizontal
            // cells plus one vertical cell leaves exactly one sound unit.
            let start = initial
                .actors
                .iter()
                .find(|a| a.kind == 1 && a.position[0] == 42.5 && a.position[2] == 24.5)
                .unwrap();
            (start, [29.1, 27., 24.5])
        } else {
            let world = manager.lock().await;
            initial
                .actors
                .iter()
                .filter(|a| a.kind == 1)
                .find_map(|a| {
                    let [x, y, z] = a.position;
                    [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)]
                        .into_iter()
                        .find_map(|(dx, dz)| {
                            let at = |i: f32| [x + i * dx, y, z + i * dz];
                            (1..=3)
                                .all(|i| {
                                    let p = at(i as f32);
                                    let [u, v, w] = p.map(|f| f.floor() as i32);
                                    world.terrain.solid([u, v - 1, w])
                                        && !exa_simulation::overlaps_grid(p, &world.terrain)
                                })
                                .then_some((a, at(3.)))
                        })
                })
                .expect("clear pursuit lane")
        };
        chat(&mut s1, format!("/tp {x} {y} {z}")).await;
        if audible {
            let mut quiet = 0;
            while quiet < 14 {
                let s = snapshot(&mut r1, 0).await;
                if exa_simulation::distance(s.body.position, [x, y, z]) < 0.01 {
                    let idle = s.actors.iter().find(|a| a.id == start.id).unwrap();
                    assert!(exa_simulation::distance(idle.position, start.position) < 0.01);
                    quiet += 1;
                }
            }
            sandbox_input(
                &mut s1,
                1,
                PlayerInput {
                    attack: true,
                    ..Default::default()
                },
            )
            .await;
        }
        let (a, b) = tokio::join!(movement(&mut r1, start), movement(&mut r2, start));
        assert_eq!(a, b);
        eprintln!(
            "Matched pursuit id={} start={:?} end={:?} target={x},{y},{z}",
            start.id,
            start.position,
            a.last().unwrap().position
        );
        let remaining = |zombie: &Actor3d| exa_simulation::distance(zombie.position, [x, y, z]);
        if audible {
            assert!(a.iter().all(|actor| remaining(actor) > 13.));
        }
        assert!(a
            .windows(2)
            .all(|pair| remaining(&pair[1]) < remaining(&pair[0])));
        c1.close(0u32.into(), b"done");
        c2.close(0u32.into(), b"done");
        server.shutdown().await;
    })
    .await
    .expect("pursuit snapshots timed out");
}

#[tokio::test]
async fn road_bridge_and_steps_sync_over_quic() {
    tokio::time::timeout(Duration::from_secs(35), async {
        let manager = Arc::new(Mutex::new(VoxelWorld::new(200).unwrap()));
        let (address, cert, server) = loopback::Server::start(manager);
        let mut peers = Vec::new();
        for (name, x, z) in [("Walker", 29.5, 25.5), ("Observer", 35.5, 24.5)] {
            let (ep, conn) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (mut tx, mut rx) = conn.open_bi().await.unwrap();
            let id = login(&mut tx, &mut rx, name).await;
            chat(&mut tx, format!("/tp {x} 27 {z}")).await;
            let mut grid = exa_simulation::grid::Grid::unknown();
            let start = loop {
                match read_message(&mut rx).await.unwrap() {
                    ServerMessage::Chunk3d { origin, blocks } => {
                        assert!(grid.apply_chunk(origin, &blocks))
                    }
                    ServerMessage::UnloadColumn { column } => grid.unload_column(column),
                    ServerMessage::World3d(frame)
                        if (frame.snapshot.body.position[0] - x).abs() < 0.01
                            && frame.snapshot.body.grounded
                            && grid.nearby_known([41.5, 27., 25.5]) =>
                    {
                        break frame.snapshot.body
                    }
                    _ => {}
                }
            };
            assert_eq!(grid.get([32, 26, 25]), PLANK);
            assert!(road_step(grid.get([41, 27, 25])));
            peers.push((ep, conn, tx, rx, id, grid, start));
        }
        let (_e2, c2, _s2, mut r2, _, _, _) = peers.pop().unwrap();
        let (_e1, c1, mut s1, mut r1, id, map, mut predicted) = peers.pop().unwrap();
        let input = PlayerInput {
            strafe: 1.,
            ..Default::default()
        };
        for seq in 1..=125 {
            sandbox_input(&mut s1, seq, input).await;
            exa_simulation::step_in_grid(&mut predicted, input, &map, &[]);
            let (actual, _) = tokio::join!(snapshot(&mut r1, seq), snapshot(&mut r2, 0));
            assert!(!actual.flying);
            assert!(
                exa_simulation::distance(actual.body.position, predicted.position) < 0.03,
                "seq={seq} {:?} {:?}",
                actual.body,
                predicted
            );
        }
        assert!(predicted.position[0] > 46.0 && predicted.position[1] > 28.9);
        loop {
            let frame = snapshot(&mut r2, 0).await;
            if frame.actors.iter().any(|a| {
                a.id == id && exa_simulation::distance(a.position, predicted.position) < 0.03
            }) {
                break;
            }
        }
        c1.close(0u32.into(), b"done");
        c2.close(0u32.into(), b"done");
        server.shutdown().await;
    })
    .await
    .expect("bridge walk timed out");
}

#[tokio::test]
async fn keep_guard_is_shared_and_stays_dead_across_travel_reconnect_and_restart() {
    use std::cell::Cell;

    const ID: u32 = 0x817e780c;
    const EAST: &str = "/tp -379.5 34 201.5";
    fn guard(s: &Snapshot3d) -> Option<Actor3d> {
        let mut found = s.actors.iter().filter(|a| a.id == ID);
        let actor = found.next().cloned();
        assert!(found.next().is_none());
        actor
    }
    fn assert_initial_guard(s: &Snapshot3d) {
        let actor = guard(s).unwrap();
        assert_eq!((actor.kind, actor.hp, actor.max_hp), (1, 30, 30));
        assert!(exa_simulation::distance(actor.position, [-384.5, 34., 201.5]) < 0.01);
    }
    async fn travel(
        send: &mut quinn::SendStream,
        recv: &mut quinn::RecvStream,
        text: &str,
        x: f32,
    ) -> Snapshot3d {
        chat(send, text.into()).await;
        loop {
            let s = snapshot(recv, 0).await;
            if (s.body.position[0] - x).abs() < 0.1 {
                return s;
            }
        }
    }
    async fn fight(
        recv: &mut quinn::RecvStream,
        mut attack: Option<&mut quinn::SendStream>,
    ) -> Vec<Actor3d> {
        let mut hits = vec![];
        let mut seq = 0;
        let mut hp = 30;
        loop {
            // Check every hit, even while waiting for the previous input's acknowledgement.
            let s = snapshot(recv, 0).await;
            let Some(a) = guard(&s) else {
                assert_eq!(hp, 10);
                assert!(s.body.position[0] < -370. && s.hp > 0);
                return hits;
            };
            if a.hp != hp {
                assert_eq!(a.hp, hp - 10);
                hp = a.hp;
                hits.push(a.clone());
            }
            if let Some(tx) = attack.as_deref_mut() {
                if s.seq >= seq && exa_simulation::distance(a.position, s.body.position) < 2.45 {
                    seq += 1;
                    sandbox_input(
                        tx,
                        seq,
                        PlayerInput {
                            yaw: -std::f32::consts::FRAC_PI_2,
                            pitch: -0.35,
                            attack: true,
                            ..Default::default()
                        },
                    )
                    .await;
                }
            }
        }
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/r4-e2")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("world.bin");
    tokio::time::timeout(Duration::from_secs(45), async {
        for restarted in [false, true] {
            let world = VoxelWorld::open_or_create(&path, GameMode::Sandbox).unwrap();
            let manager = Arc::new(Mutex::new(world));

            let (address, cert, server) = loopback::Server::start(manager.clone());
            let (_e1, c1) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (_e2, c2) = connect_endpoint(address, cert.clone()).await.unwrap();
            let (mut s1, mut r1) = c1.open_bi().await.unwrap();
            let (mut s2, mut r2) = c2.open_bi().await.unwrap();
            login_uuid(&mut s1, &mut r1, "Hunter", [1; 16]).await;
            if !restarted {
                // Each peer owns its stream for the entire scenario. Check milestones
                // between complete snapshots so neither reader abandons a partial frame.
                let scout_ready = Cell::new(false);
                let hunter_done = Cell::new(false);
                let scout = async {
                    login_uuid(&mut s2, &mut r2, "Scout", [2; 16]).await;
                    let west = travel(&mut s2, &mut r2, "/tp -387.5 34 201.5", -387.5).await;
                    assert_initial_guard(&west);
                    scout_ready.set(true);
                    let hits = fight(&mut r2, None).await;
                    // Stay behind the wall throughout Hunter's trip and reconnect.
                    while !hunter_done.get() {
                        assert!(guard(&snapshot(&mut r2, 0).await).is_none());
                    }
                    hits
                };
                let hunter = async {
                    while !scout_ready.get() {
                        snapshot(&mut r1, 0).await;
                    }
                    let outside = travel(&mut s1, &mut r1, "/tp -370.5 34 201.5", -370.5).await;
                    assert_initial_guard(&outside);
                    for _ in 0..16 {
                        assert!(
                            exa_simulation::distance(
                                guard(&snapshot(&mut r1, 0).await).unwrap().position,
                                [-384.5, 34., 201.5]
                            ) < 0.01
                        );
                    }
                    travel(&mut s1, &mut r1, EAST, -379.5).await;
                    let hits = fight(&mut r1, Some(&mut s1)).await;
                    chat(&mut s1, "/spawn".into()).await;
                    while snapshot(&mut r1, 0).await.body.position[0] < 0. {}
                    for _ in 0..16 {
                        assert!(guard(&snapshot(&mut r1, 0).await).is_none());
                    }
                    let returned = travel(&mut s1, &mut r1, EAST, -379.5).await;
                    assert!(guard(&returned).is_none());
                    c1.close(0u32.into(), b"reconnect");
                    while manager.lock().await.player_count() != 1 {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    let (_e3, c3) = connect_endpoint(address, cert).await.unwrap();
                    let (mut s3, mut r3) = c3.open_bi().await.unwrap();
                    login_uuid(&mut s3, &mut r3, "Hunter", [1; 16]).await;
                    let s = snapshot(&mut r3, 0).await;
                    assert!((s.body.position[0] + 379.5).abs() < 0.1 && guard(&s).is_none());
                    c3.close(0u32.into(), b"done");
                    hunter_done.set(true);
                    hits
                };
                let (a, b) = tokio::join!(hunter, scout);
                assert_eq!(a, b);
                assert!(a.iter().all(|n| n.position[0] > -384.));
                println!("shared hits={a:?}");
            } else {
                async fn check_reopened(rx: &mut quinn::RecvStream, x: f32, done: &Cell<u8>) {
                    // Keep checking the faster stream until both have seen 16 snapshots.
                    let mut seen = 0;
                    while done.get() < 2 {
                        let s = snapshot(rx, 0).await;
                        assert!((s.body.position[0] - x).abs() < 0.1 && guard(&s).is_none());
                        seen += 1;
                        if seen == 16 {
                            done.set(done.get() + 1);
                        }
                    }
                }
                let done = Cell::new(0);
                tokio::join!(check_reopened(&mut r1, -379.5, &done), async {
                    login_uuid(&mut s2, &mut r2, "Scout", [2; 16]).await;
                    check_reopened(&mut r2, -387.5, &done).await;
                });
                assert_eq!(
                    manager.lock().await.terrain.get([-385, 34, 198]),
                    FurnitureKind::Toolbox.block(FurnitureFacing::PosX)
                );
                c1.close(0u32.into(), b"done");
            }
            c2.close(0u32.into(), b"done");
            while manager.lock().await.player_count() != 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            server.shutdown().await;
            assert!(path.exists());
        }
    })
    .await
    .expect("guard lifecycle timed out");
}
