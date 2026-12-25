use super::*;
use std::path::{Path, PathBuf};

fn plain(path: &Path) -> fs::Metadata {
    let m = fs::symlink_metadata(path).unwrap();
    assert!(!m.is_symlink());
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        assert_eq!(
            m.file_attributes() & 0x400,
            0,
            "reparse point rejected at {path:?}"
        );
    }
    m
}

fn check_tree(dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        let m = plain(&p);
        if m.is_dir() {
            check_tree(&p);
        } else {
            assert!(m.is_file());
        }
    }
}

pub(super) struct Fixture {
    dir: PathBuf,
    startup: Startup,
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
                _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
            });
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let target = root.join("target");
        let mut dir = target.clone();
        assert!(plain(&dir).is_dir());
        for name in ["r6-d2-validation", "quic", &id] {
            dir.push(name);
            assert!(plain(&dir).is_dir());
        }
        check_tree(&dir);
        assert_eq!(
            fs::read(dir.join("utility-bridge.txt")).unwrap(),
            id.as_bytes()
        );
        for name in ["world.bin", "alice.uuid"] {
            let m = plain(&dir.join(name));
            assert!(m.is_file() && m.len() > 0);
        }
        assert!(!dir.join("world.bin.lock").try_exists().unwrap());
        let user = target.join(format!("m8i1-host-{id}"));
        assert_eq!(
            PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").unwrap()),
            user
        );
        fs::create_dir(&user).unwrap();
        fs::File::create_new(dir.join("started")).unwrap();
        let mut startup = Startup::resolve(
            ["--singleplayer", "--survival", "--name", "Alice"],
            &user,
            Some(&user),
            |_| None,
        )
        .unwrap();
        startup.paths.save_override = Some(dir.join("world.bin"));
        eprintln!("fixture {id}");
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
        let lock = fs::OpenOptions::new()
            .write(true)
            .open(self.dir.join("world.bin.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        eprintln!("clean exit and world lock released");
    }
}
