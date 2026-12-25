//! Accept only a single-use initial save exported by utility_bridge_fixture in this worktree.
use super::*;
use exa_native_client::{input::Mode, settings::Startup};

use std::path::PathBuf;

#[path = "../../../../../../../../tests/support/utility_fixture.rs"]
mod shared;
pub(super) struct Fixture {
    root: PathBuf,
    host: PathBuf,
}

impl Fixture {
    pub(super) fn claim() -> Self {
        let (root, host) = shared::claim("m8i2");
        Self { root, host }
    }

    pub(super) fn login(&self) -> Screen {
        let mut start = Startup::resolve(
            ["--singleplayer", "--survival", "--name", "Alice"],
            &self.host,
            Some(&self.host),
            |_| None,
        )
        .unwrap();
        start.paths.save_override = Some(self.root.join("world.bin"));
        let (mut game, settings) =
            Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
        assert!(game.set_identity_path(self.root.join("alice.uuid")));
        let mut ui = Status::new(&start, settings, Mode::Virtual);
        ui.install_for_layout_test();
        let mut c = Controls::new(game, Mode::Virtual, ui);
        c.focus(true, &Forbidden);
        let mut d = Screen {
            c,
            keys: Default::default(),
            size: [1280, 800],
        };
        for _ in 0..3 {
            d.frame();
        }
        d.wait(|g| {
            let f = g.frame();
            f.flow == Flow::World
                && f.connected
                && f.local_running
                && f.world.body.grounded
                && f.world.terrain.equipment.len() == 4
                && f.world.inventory.slots[11].is_some()
        });
        assert_eq!(d.c.game.utility_status(), &UtilityStatus::Idle);
        let [x, y, z] = d.c.game.frame().world.body.position;
        assert_eq!([x, z], [31.5, 33.5]);
        assert!((y - 110.).abs() < 0.01);
        d
    }

    pub(super) fn save(&self, mut d: Screen) {
        let effects = d.c.game.request_exit();
        d.c.apply(effects, &Forbidden);
        d.wait(|g| {
            let f = g.frame();
            f.flow == Flow::Exited && !f.connected && !f.local_running && !f.shutdown_pending
        });
        shared::released(&self.root);
        eprintln!("Survival save closed normally, world and identity locks released");
    }
}
