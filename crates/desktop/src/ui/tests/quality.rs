//! Reopen the real preferences after virtual keyboard input. No device or window is created.
use super::*;
use exa_client_runtime::settings::{Antialiasing, Particles, Preset, Quality, Shadow};

const LEGACY: &str = "[video]\nantialiasing=\"taa\"\ngi=false\nfov=83\n[input]\nsensitivity=1.5\n[audio]\nworld_volume=41\nworld_muted=true\n[other]\nkeep=17\n";

fn startup(root: &Path) -> Startup {
    Startup::resolve(["--demo"], root, Some(root), |key| match key {
        "EXA_SETTINGS_PATH" => Some(root.join("preferences.cfg").into_os_string()),
        _ => None,
    })
    .unwrap()
}

#[cfg(feature = "window-check")]
#[test]
fn window_sequence_dispatches_eight_changes() {
    use crate::check::menu::input::{stroke, NoPointer};
    use anyhow::{ensure, Result};
    fn input(step: usize) -> Option<NamedKey> {
        use NamedKey::*;
        Some(match step {
            0 | 376 | 378 => Escape,
            1 => ArrowDown,
            2 => Enter,
            4 | 5 | 249..=251 | 293 => Tab,
            44 | 85 | 126 | 167 | 208 | 252 | 294 => ArrowRight,
            335 => ArrowLeft,
            _ => return None,
        })
    }

    fn changed(step: usize) -> bool {
        step.checked_sub(1)
            .and_then(input)
            .is_some_and(|k| matches!(k, NamedKey::ArrowRight | NamedKey::ArrowLeft))
    }

    fn send(c: &mut Controls, step: usize) -> Result<()> {
        if step == 0 {
            for edge in [Edge::Press, Edge::Release] {
                c.send(
                    Event::Key {
                        logical: Key::Escape,
                        physical: Key::Escape,
                        edge,
                        modifiers: Default::default(),
                    },
                    false,
                    &NoPointer,
                );
            }
            ensure!(c.ui.menu.panel() == Panel::Pause);
        } else if let Some(key) = input(step) {
            stroke(c, Logical::Named(key), None, ModifiersState::empty());
        }
        Ok(())
    }

    let root = Driver::root();
    let s = startup(&root);
    fs::write(&s.paths.settings, LEGACY).unwrap();
    let mut d = Driver::open(s, &root);
    let mut updates = 0;
    for step in 0..420 {
        let out = d.layout();
        assert_eq!(out.action.is_some(), changed(step), "Step {step}");
        assert!(!d.finish(out));
        if changed(step) {
            updates += 1;
            assert_eq!(
                d.controls.ui.file.values,
                d.start.open_settings().unwrap().values
            );
        }
        let menu = &d.controls.ui.menu;
        let expected = match step {
            1 | 2 | 377 | 378 => Panel::Pause,
            3..=376 => Panel::Settings,
            _ => Panel::None,
        };
        assert_eq!(menu.panel(), expected, "Step {step}");
        match step {
            6..=249 => assert!(
                menu.focused_label() == Some("画质"),
                "Wrong preset focus at {step}"
            ),
            252..=293 => assert!(
                menu.focused_label() == Some("全局光照"),
                "Wrong lighting focus at {step}"
            ),
            294..=376 => assert!(
                menu.focused_label() == Some("抗锯齿"),
                "Wrong antialiasing focus at {step}"
            ),
            _ => {}
        }
        send(&mut d.controls, step).unwrap();
    }
    assert_eq!(updates, 8);
    let q = d.controls.ui.file.values.quality();
    assert!(q.gi && q.antialiasing == Antialiasing::Taa);
}

fn preferences(root: &Path) -> Driver {
    let mut d = Driver::open(startup(root), root);
    d.open_pause();
    d.key(NamedKey::ArrowDown);
    d.key(NamedKey::Enter);
    d.idle();
    assert_eq!(d.controls.ui.menu.panel(), Panel::Settings);
    assert_eq!(d.controls.game.capture(), Capture::Free);
    d
}

fn select(d: &mut Driver, label: &str) {
    for _ in 0..24 {
        if d.controls.ui.menu.focused_label() == Some(label) {
            return;
        }
        d.key(NamedKey::Tab);
    }
    panic!("Expected a reachable preference");
}

fn change(d: &mut Driver, key: NamedKey) {
    let previous = d.controls.ui.file.values.clone();
    d.stroke(Logical::Named(key), None, ModifiersState::empty());
    let out = d.layout();
    assert!(matches!(out.action, Some(Action::Settings(_))));
    assert_eq!(d.controls.ui.file.values, previous);
    assert!(!d.finish(out));
    d.idle();
    let current = &d.controls.ui.file.values;
    assert_ne!(previous, *current);
    assert_eq!(*current, d.start.open_settings().unwrap().values);
}

fn check_projection(d: &mut Driver, expected: Quality) {
    let c = &mut d.controls;
    assert_eq!(c.ui.file.values.quality(), expected);
    assert_eq!(c.game.camera().unwrap().fov_degrees, 83.);
    for ready in [false, true, false] {
        let p = c.ui.environment(&c.game, 1. / 60., ready);
        let a = p.unwrap().atmosphere.unwrap();
        assert_eq!(
            a.bounce_energy.iter().all(|&n| n > 0.),
            ready && expected.gi
        );
        if !ready || !expected.gi {
            assert_eq!(a.bounce_energy, [0.; 2]);
        }
        assert_eq!(
            a.fog_length,
            match expected.shadow {
                Shadow::Ultra => 58.,
                Shadow::High => 38.,
                _ => 0.,
            }
        );
    }
}

#[test]
fn legacy_presets_survive_menu_navigation_and_restart() {
    use Antialiasing::{Fxaa, Msaa2, Msaa4, Taa};
    let root = Driver::root();
    let path = startup(&root).paths.settings;
    fs::write(&path, LEGACY).unwrap();
    let mut d = preferences(&root);
    let custom = d.controls.ui.file.values.quality();
    assert_eq!(custom.antialiasing, Taa);
    assert!(!custom.gi);
    assert_eq!(d.controls.ui.file.values.preset(), Preset::Custom);
    for size in [[800, 500], [1280, 800]] {
        for focused in [false, true] {
            let c = &mut d.controls;
            c.focus(focused, &Forbidden);
            let (mut out, request) = c.ui.layout(&mut c.game, size, 1.25);
            out.full.textures_delta.clear();
            assert!(request.is_none() && out.action.is_none());
            assert!(!d.finish(out));
            assert_eq!(d.controls.ui.menu.panel(), Panel::Settings);
            assert_eq!(d.controls.game.capture(), Capture::Free);
        }
    }
    d.idle();
    select(&mut d, "画质");
    assert_eq!(fs::read(&path).unwrap(), LEGACY.as_bytes());

    for (preset, antialiasing, gi, shadow, particles) in [
        (Preset::Low, Fxaa, false, Shadow::Low, Particles::Sparse),
        (
            Preset::Medium,
            Msaa2,
            true,
            Shadow::Medium,
            Particles::Medium,
        ),
        (Preset::High, Msaa4, true, Shadow::High, Particles::Full),
        (Preset::Ultra, Msaa4, true, Shadow::Ultra, Particles::Full),
    ] {
        let expected = Quality {
            antialiasing,
            gi,
            shadow,
            particles,
        };
        change(&mut d, NamedKey::ArrowRight);
        assert_eq!(d.controls.ui.file.values.preset(), preset);
        check_projection(&mut d, expected);
        drop(d);
        d = preferences(&root);
        assert_eq!(d.controls.ui.file.values.preset(), preset);
        check_projection(&mut d, expected);
        select(&mut d, "画质");
    }
    change(&mut d, NamedKey::ArrowRight);
    check_projection(&mut d, custom);
    select(&mut d, "抗锯齿");
    change(&mut d, NamedKey::ArrowLeft);
    select(&mut d, "全局光照");
    change(&mut d, NamedKey::ArrowRight);
    let high = Quality {
        antialiasing: Msaa4,
        gi: true,
        ..custom
    };
    drop(d);
    let mut d = preferences(&root);
    check_projection(&mut d, high);
    assert_eq!(d.controls.ui.file.values.preset(), Preset::Custom);
    let values = &d.controls.ui.file.values;
    assert!(values.world_muted);
    assert_eq!((values.sensitivity(), values.world_volume()), (1.5, 41.));
    assert!(fs::read_to_string(path).unwrap().contains("keep=17"));
}

#[test]
fn particle_settings_survive_reopening_and_preset_changes() {
    let root = Driver::root();
    let mut d = preferences(&root);
    assert!(!d.start.paths.settings.exists());
    select(&mut d, "雨雪粒子");
    change(&mut d, NamedKey::ArrowRight);
    let manual = d.controls.ui.file.values.quality();
    assert_eq!(manual.particles, Particles::Sparse);
    assert_eq!(d.controls.ui.file.values.preset(), Preset::Custom);
    drop(d);

    let mut d = preferences(&root);
    select(&mut d, "画质");
    change(&mut d, NamedKey::ArrowLeft);
    assert_eq!(d.controls.ui.file.values.preset(), Preset::Ultra);
    drop(d);

    let mut d = preferences(&root);
    select(&mut d, "画质");
    change(&mut d, NamedKey::ArrowRight);
    assert_eq!(d.controls.ui.file.values.quality(), manual);
    select(&mut d, "雨雪粒子");
    select(&mut d, "世界音量");
}
