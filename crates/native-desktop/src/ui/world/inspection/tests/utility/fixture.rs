//! Accept only a single-use initial save exported by utility_bridge_fixture in this worktree.
use super::*;
use exa_native_client::{input::Mode, settings::Startup};
use std::fs;
use std::path::{Path, PathBuf};

fn plain(path: &Path) -> fs::Metadata {
    let meta = fs::symlink_metadata(path).unwrap();
    assert!(!meta.is_symlink());
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        assert_eq!(meta.file_attributes() & 0x400, 0, "Reparse point rejected");
    }
    meta
}

fn check_tree(path: &Path) {
    if plain(path).is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            check_tree(&entry.unwrap().path());
        }
    } else {
        assert!(plain(path).is_file());
    }
}

pub(super) struct Fixture {
    root: PathBuf,
    host: PathBuf,
}

impl Fixture {
    pub(super) fn claim() -> Self {
        let id = std::env::var("EXA_UTILITY_FIXTURE").unwrap();
        assert_eq!(id.len(), 36);
        for (i, b) in id.bytes().enumerate() {
            assert!(match i {
                8 | 13 | 18 | 23 => b == b'-',
                14 => b == b'4',
                19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
                _ => b.is_ascii_digit() || matches!(b, b'a'..=b'f'),
            });
        }
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target");
        assert!(plain(&target).is_dir());
        let mut root = target.clone();
        for name in ["r6-d2-validation", "quic", &id] {
            root.push(name);
            assert!(plain(&root).is_dir());
        }
        let host = target.join(format!("m8i2-host-{id}"));
        assert_eq!(
            PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").unwrap()),
            host
        );
        for name in ["started", "world.bin.lock", "alice.uuid.lock"] {
            assert!(!root.join(name).try_exists().unwrap());
        }
        check_tree(&root);
        assert_eq!(
            fs::read(root.join("utility-bridge.txt")).unwrap(),
            id.as_bytes()
        );
        for name in ["world.bin", "alice.uuid"] {
            let meta = plain(&root.join(name));
            assert!(meta.is_file() && meta.len() > 0);
        }
        fs::create_dir(&host).unwrap();
        fs::File::create_new(root.join("started")).unwrap();
        eprintln!("Locked single-use survival save {id}");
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
        for name in ["world.bin.lock", "alice.uuid.lock"] {
            let lock = fs::OpenOptions::new()
                .write(true)
                .open(self.root.join(name))
                .unwrap();
            lock.try_lock().unwrap();
        }
        eprintln!("Survival save closed normally, world and identity locks released");
    }
}
