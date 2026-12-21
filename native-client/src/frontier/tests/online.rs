//! Isolated survival session with virtual input and no window. Verify actual tracking echoes and teardown.
use super::*;
use crate::{
    controller::Ui,
    input::{self, Capture, Edge, Event, Key, Mode, Panel as Screen},
    settings::{Mode as Launch, Startup},
};
use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn wait(
    game: &mut Controller,
    ui: &mut Frontier,
    done: impl Fn(&Frame<'_>) -> bool,
) -> FrontierEvents {
    let until = Instant::now() + Duration::from_secs(45);
    loop {
        let _ = game.tick(0.);
        ui.observe(game);
        let events = ui.take_events();
        assert!(events.vehicle.is_none() && events.resident.is_none());
        let f = game.frame();
        assert!(!f.local_error, "{}", f.status);
        if done(&f) {
            return events;
        }
        assert!(
            events.page.is_none(),
            "receipt arrived before the corresponding page was published"
        );
        assert!(
            Instant::now() < until,
            "{:?} {} {:?}",
            f.flow,
            f.status,
            ui.feedback()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn tap(game: &mut Controller, key: Key) -> input::Command<'static> {
    let event = |edge| Event::Key {
        physical: key,
        logical: key,
        edge,
        modifiers: Default::default(),
    };
    let out = game.event(event(Edge::Press), false);
    let _ = game.event(event(Edge::Release), true);
    assert!(out.cursor.is_none());
    out.intent.unwrap().command
}

fn open_v(game: &mut Controller) {
    for edge in [Edge::Press, Edge::Release] {
        let out = game.event(Event::Button(input::Button::Left, edge), false);
        assert!(out.dispatch.is_none() && out.cursor.is_none());
    }
    assert_eq!(game.capture(), Capture::Captured);
    assert_eq!(tap(game, Key::V), input::Command::Open(Screen::Frontier));
    assert_eq!(game.capture(), Capture::Free);
    let _ = game.set_ui(Ui {
        panel: Screen::Frontier,
        ..Ui::default()
    });
}

#[test]
#[ignore = "requires isolated IPv4 TLS QUIC and EXA_HOST_TEST_DIR"]
fn survival_tracking_reconnect() {
    let root = PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").unwrap());
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = root.join(format!("frontier-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(&dir).unwrap();
    eprintln!("isolated directory {dir:?}");
    let save = dir.join("world.bin");
    let start = Startup::resolve(["--singleplayer", "--survival"], &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| save.clone().into_os_string())
    })
    .unwrap();
    let (mut game, _) = Controller::open(&start, Mode::Virtual).unwrap();
    assert!(game.set_identity_path(dir.join("identity")));
    let _ = game.focus(true);
    let _ = game.menu_presented();
    let _ = game.menu_presented();
    let mut ui = Frontier::default();
    let mut previous = None;
    for close_key in [Key::Escape, Key::V] {
        let events = wait(&mut game, &mut ui, |f| {
            owner(f).is_some() && f.local_running
        });
        assert_eq!(events, FrontierEvents::default());
        let current = owner(&game.frame()).unwrap();
        let tick = game.frame().world.online().unwrap().tick().unwrap();
        eprintln!(
            "first frame tick={tick} source={} player={} generation={}",
            current.source, current.player_id, current.generation
        );
        open_v(&mut game);
        let panel = ui.panel(&game.frame()).unwrap();
        assert_eq!(panel.tracking, TrackingPage::default());
        if let Some((source, ticket)) = previous {
            assert_ne!(source, current.source);
            assert_eq!(
                ui.press(&mut game, ticket).dispatch,
                Some(Err(CommandError::Stale))
            );
            assert_eq!(ui.feedback().page, Status::Idle);
        }
        let first = panel.pages[0].ticket;
        assert_eq!(ui.press(&mut game, first).dispatch, Some(Ok(())));
        assert_eq!(ui.feedback().page, Status::Waiting(1));
        assert!(ui.panel(&game.frame()).unwrap().pages.is_empty());
        assert_eq!(
            ui.press(&mut game, first).dispatch,
            Some(Err(CommandError::Stale))
        );
        assert_eq!(
            tap(&mut game, close_key),
            input::Command::Close(Screen::Frontier)
        );
        ui.close();
        let _ = game.set_ui(Ui::default());
        let events = wait(&mut game, &mut ui, |f| {
            f.world
                .online()
                .unwrap()
                .private()
                .unwrap()
                .tracking
                .request_id
                == 1
        });
        let reply = events.page.unwrap();
        eprintln!("Received request #{} after dismissal", reply.request_id);
        assert_eq!(
            (reply.player_id, reply.generation),
            (current.player_id, current.generation)
        );
        assert_eq!((reply.request_id, reply.after), (1, None));
        assert!(matches!(ui.feedback().page, Status::Completed(1, _)));
        assert_eq!(ui.take_events(), FrontierEvents::default());
        open_v(&mut game);
        previous = Some((
            current.source,
            ui.panel(&game.frame()).unwrap().pages[0].ticket,
        ));
        let _ = game.disconnect();
        let events = wait(&mut game, &mut ui, |f| {
            f.flow == Flow::Home && !f.local_running && !f.shutdown_pending
        });
        assert_eq!(events, FrontierEvents::default());
        assert!(save.is_file());
        assert!(ui.panel(&game.frame()).is_none());
        assert_eq!(ui.feedback().page, Status::Idle);
        if close_key == Key::Escape {
            let _ = game.start(&start, Launch::Survival).unwrap();
        }
    }
    let _ = game.request_exit();
    let events = wait(&mut game, &mut ui, |f| {
        f.flow == Flow::Exited && !f.shutdown_pending
    });
    assert_eq!(events, FrontierEvents::default());
}
