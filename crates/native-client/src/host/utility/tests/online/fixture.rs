use super::*;
use std::path::PathBuf;

#[path = "../../../../../../../tests/support/utility_fixture.rs"]
mod shared;
pub(super) struct Fixture {
    dir: PathBuf,
    startup: Startup,
}

impl Fixture {
    pub(super) fn claim() -> Self {
        let (dir, user) = shared::claim("m8i1");
        let mut startup = Startup::resolve(
            ["--singleplayer", "--survival", "--name", "Alice"],
            &user,
            Some(&user),
            |_| None,
        )
        .unwrap();
        startup.paths.save_override = Some(dir.join("world.bin"));

        Self { dir, startup }
    }

    pub(super) fn login(&self) -> Controller {
        let (mut g, _) =
            Controller::open_with_launcher(&self.startup, Mode::Virtual, exa_local_server::start)
                .unwrap();
        assert!(g.set_identity_path(self.dir.join("alice.uuid")));
        let _ = g.focus(true);
        let _ = g.menu_presented();
        let _ = g.menu_presented();
        wait(&mut g, |g| {
            let f = g.frame();
            f.flow == Flow::World
                && f.local_running
                && f.connected
                && f.world.body.grounded
                && f.world.terrain.equipment.len() == 4
        });
        let f = g.frame();
        assert_eq!(f.world.calendar.unwrap().0, GameMode::Survival);
        let [x, y, z] = f.world.body.position;
        assert_eq!([x, z], [31.5, 33.5]);
        assert!((y - 110.).abs() < 0.01);
        assert_eq!(g.utility_status(), &UtilityStatus::Idle);
        g
    }

    pub(super) fn shutdown(&self, mut g: Controller) {
        let _ = g.request_exit();
        wait(&mut g, |g| {
            g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
        });
        let f = g.frame();
        assert!(!f.local_error && !f.connected && !f.local_running);
        assert_eq!(g.utility_status(), &UtilityStatus::Idle);
        shared::released(&self.dir);
        eprintln!("clean exit and world lock released");
    }
}
