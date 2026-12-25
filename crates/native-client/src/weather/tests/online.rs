use super::*;
use exa_protocol::{
    frontier::{frame::FrontierSnapshot, ground::GroundUpdate, notices::Notices, PublicScene},
    Actor3d, GameMode, Snapshot3d, WorldClock,
};
use std::time::{Duration, Instant};

fn frame<'a>(game: &'a Controller, world: &'a Model, source: u64) -> Frame<'a> {
    Frame {
        world,
        frontier_source: Some(source),
        demo: false,
        connected: true,
        ..game.frame()
    }
}

#[test]
fn only_published_frames_drive_time_and_actor_revision() {
    let (start, _) = start("--demo");
    let (game, file) = Controller::open(&start, Mode::Virtual).unwrap();
    let opts = options(&start, &file.values);
    let demo = game.frame().world;
    let mut model = Model::default();
    model.begin_online(42, 1, [0.; 2]).unwrap();
    let sync = |clock| ServerMessage::ClockSync {
        mode: GameMode::Sandbox,
        clock,
    };
    let mut clock = WorldClock::default();
    model.receive_aux(42, sync(clock)).unwrap();
    let items = demo.item_registry.as_ref().unwrap().clone();
    model
        .receive_aux(42, ServerMessage::ItemCatalog(items))
        .unwrap();
    for &origin in demo.terrain.blocks.keys() {
        model
            .receive_aux(
                42,
                ServerMessage::Chunk3d {
                    origin,
                    blocks: demo.terrain.chunk(origin),
                },
            )
            .unwrap();
    }
    let mut zombie = demo.actors[0].clone();
    zombie.id = 1 << 31;
    let mut world = Snapshot3d {
        survival: None,
        seq: 0,
        body: demo.body,
        flying: false,
        actors: vec![
            Actor3d {
                id: 1,
                kind: 0,
                position: demo.body.position,
                yaw: 0.,
                hp: 100,
                max_hp: 100,
            },
            zombie,
        ],
        items: vec![],
        hp: 100,
        inventory: Default::default(),
        log: vec![],
        container: None,
        container_error: String::new(),
    };
    let mut d = Driver::default();
    let mut m = mixer();
    let publish = |model: &mut Model, world: &Snapshot3d, tick, clock| {
        let effects = model
            .receive_world(
                42,
                world.clone(),
                FrontierSnapshot {
                    tick,
                    clock,
                    scene: PublicScene::default(),
                    notices: Notices::new(vec![]).unwrap(),
                    private: None,
                },
                GroundUpdate::Inline,
            )
            .unwrap();
        assert!(!effects.life_changed && !effects.reset_interpolation);
    };
    // World ticks must advance each frame. Calendar time can lag behind.
    const MIDNIGHT: u64 = 57600 * 30;
    publish(&mut model, &world, MIDNIGHT - 1, clock);
    let camera = game.camera();
    let p = d
        .present_frame(&frame(&game, &model, 42), camera, opts, 0.1, Some(&mut m))
        .unwrap();
    assert_eq!(p.weather.seconds, START);
    let serial = p.sample_revision;
    for _ in 0..MIDNIGHT {
        clock.advance_tick();
    }
    model.receive_aux(42, sync(clock)).unwrap();
    let p = d
        .present_frame(&frame(&game, &model, 42), camera, opts, 0.25, Some(&mut m))
        .unwrap();
    assert_eq!(
        (p.weather.seconds, p.sample_revision),
        (START + 0.25, serial)
    );
    for i in 0..=5 {
        world.actors[1].position[0] += 0.2;
        publish(&mut model, &world, clock.elapsed_ticks() + i, clock);
        let p = d
            .present_frame(&frame(&game, &model, 42), camera, opts, 0.1, Some(&mut m))
            .unwrap();
        assert_eq!(p.sample_revision, serial + 1);
        assert!((p.weather.seconds - 86400. - i as f64 * 0.1).abs() < 1e-6);
        assert_eq!(p.water_daylight, Some(0.));
    }
    assert_eq!(m.spatial_counts(), (1, 1));
    let direct = Options {
        gi_ready: false,
        ..opts
    };
    let p = d
        .present_frame(&frame(&game, &model, 42), camera, direct, 0., Some(&mut m))
        .unwrap();
    assert_eq!(p.water_daylight, Some(1.));
    assert_eq!(m.spatial_counts(), (0, 0));
    assert!(d
        .present_frame(&frame(&game, &model, 41), camera, opts, 0.1, Some(&mut m))
        .is_none());
    assert!(!audible(&mut m));
    let p = d
        .present_frame(&frame(&game, &model, 42), camera, opts, 0.1, Some(&mut m))
        .unwrap();
    assert_eq!(p.weather.seconds, 86400.);
    assert!(model.receive_aux(42, sync(WorldClock::default())).is_err());
    assert!(d
        .present_frame(&frame(&game, &model, 42), camera, opts, 0.1, Some(&mut m))
        .is_none());
}

#[test]
#[ignore = "requires exclusive loopback and a new EXA_HOST_TEST_DIR"]
fn isolated_controller_clock_and_disconnect() {
    assert!(std::env::var_os("EXA_HOST_TEST_DIR").is_some());
    let (start, dir) = start("--singleplayer");
    std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
    std::fs::create_dir(&dir).unwrap();
    eprintln!("weather test {dir:?}");
    let (mut game, file) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
    assert!(game.set_identity_path(dir.join("client.uuid")));
    let _ = game.focus(true);
    let _ = game.menu_presented();
    let _ = game.menu_presented();
    let mut m = mixer();
    let mut driver = Driver::default();
    let opts = options(&start, &file.values);
    let end = Instant::now() + Duration::from_secs(60);
    let mut initial = None;
    loop {
        let _ = game.tick(0.01);
        let f = game.frame();
        assert!(
            Instant::now() < end && !f.local_error,
            "Session check failed: {:?}",
            f
        );
        if let Some(p) = driver.present(&game, opts, 0.01, Some(&mut m)) {
            assert!(f.local_running && f.connected && !f.demo);
            let elapsed = f.world.calendar.unwrap().1.elapsed_seconds();
            let current = START + elapsed as f64;
            assert!((current..=current + 1.).contains(&p.weather.seconds));
            if elapsed > *initial.get_or_insert(elapsed)
                && p.surface.heights.iter().all(|h| *h >= 0)
            {
                assert!(audible(&mut m));
                eprintln!(
                    "tick={:?} elapsed={elapsed} seconds={} origin={:?} floor={}",
                    f.world.online().unwrap().tick(),
                    p.weather.seconds,
                    p.surface.origin,
                    p.surface.floor_id
                );
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = game.request_exit();
    assert!(driver.present(&game, opts, 0., Some(&mut m)).is_none());
    assert!(!audible(&mut m));
    let end = Instant::now() + Duration::from_secs(30);
    while game.frame().flow != Flow::Exited {
        let _ = game.tick(0.);
        assert!(Instant::now() < end && !game.frame().local_error);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(dir.join("world.bin").is_file());
}
