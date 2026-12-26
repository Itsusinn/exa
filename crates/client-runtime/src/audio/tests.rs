use super::*;
use std::cell::Cell;
use std::path::PathBuf;

const TICK: f32 = 1.0 / 30.0;
const DX: f32 = 1.344 * TICK;

pub(super) fn assets() -> PathBuf {
    if let Some(root) = std::env::var_os("EXA_TEST_AUDIO_ROOT") {
        return root.into();
    }
    // Cargo runs from the package and standalone rustc tests from the repository root.
    Path::new(option_env!("CARGO_MANIFEST_DIR").unwrap_or("crates/client-runtime"))
        .join("../../assets/audio")
}

fn mixer(rate: u32) -> Mixer {
    let mut m = Mixer::load(assets(), rate, 17).unwrap();
    m.configure(true, 1.0, true);
    m
}

fn wet() -> World<'static> {
    World {
        grounded: true,
        floor_id: "exa:grass",
        player_id: 7,
        generation: 42,
        weather: Weather {
            seconds: 28800.0,
            exposure: 1.0,
            wind: 1.0,
            water: 1.0,
            forest: 1.0,
            rain: 1.0,
            snow: 0.0,
        },
        ..World::default()
    }
}

fn advance(m: &mut Mixer, w: &mut World<'_>, frames: usize, dx: f32) {
    for _ in 0..frames {
        w.body[0] += dx;
        m.present(Some(*w), TICK);
    }
}

fn peak(m: &mut Mixer, n: usize) -> [f32; 2] {
    let mut audio = vec![[f32::NAN; 2]; n];
    m.mix(&mut audio);
    let mut p = [0.0_f32; 2];
    for frame in audio {
        for i in 0..2 {
            assert!((-1.0..=1.0).contains(&frame[i]));
            p[i] = p[i].max(frame[i].abs());
        }
    }
    p
}

#[test]
fn real_bank_and_synthesized_cues_are_audible_and_bounded() {
    let mut m = mixer(48000);
    for index in 0..pcm::UI + 3 {
        let samples = m.bank.samples(index);
        if index >= pcm::UI {
            assert_eq!(samples[0], 0.0);
            assert_eq!(samples.last(), Some(&0.0));
        }
        m.ui.voice = Voice::start(index, 1.0, 1.0);
        let frames = samples.len() * 3;
        let level = peak(&mut m, frames);
        assert_eq!(level[0], level[1]);
        assert!(level[0] > 0.001 && level[0] < 0.9, "{index} {level:?}");
        assert_eq!(m.ui.voice.playing, index < 4);
    }
    assert!(Mixer::load(assets(), 0, 1).is_err());
    assert!(Mixer::load(assets().join("missing"), 48000, 1).is_err());
}

#[test]
fn resampling_is_block_independent_and_clips_both_polarities() {
    let mut a = mixer(44100);
    let mut b = mixer(44100);
    for m in [&mut a, &mut b] {
        advance(m, &mut wet(), 10, 0.132);
        assert!(m.cue(Cue::Item, 80));
    }
    let mut flat = [[0.0; 2]; 8192];
    let mut split = flat;
    a.mix(&mut flat);
    for block in split.chunks_mut(137) {
        b.mix(block);
    }
    assert_eq!(flat, split);
    assert!(!a.ui.voice.playing);
    a.reset();
    a.cue(Cue::Click, 0);
    a.mix(&mut flat);
    assert_ne!(flat[800], [0.0; 2]);
    assert!(flat[1984..].iter().all(|frame| *frame == [0.0; 2]));
    assert_eq!(flat[1984], [0.0; 2]);
    a.ui.voice = Voice::start(pcm::STONE, 20.0, 1.0);
    a.mix(&mut flat);
    assert!(flat.contains(&[1.0; 2]) && flat.contains(&[-1.0; 2]));
}

#[test]
fn shelter_day_weather_and_birds() {
    let mut m = mixer(48000);
    let mut w = wet();
    advance(&mut m, &mut w, 150, 0.0);
    let wet_peak = peak(&mut m, 8192)[0];
    assert!((0.004..0.8).contains(&wet_peak));
    let initial = m.environment.layers[3].gain;
    w.weather.exposure = 0.0;
    advance(&mut m, &mut w, 10, 0.0);
    let fading = m.environment.layers[3].gain;
    advance(&mut m, &mut w, 140, 0.0);
    let sheltered = m.environment.layers[3].gain;
    println!("wet={wet_peak} rain={initial}/{fading}/{sheltered}");
    assert!(initial > 0.245 && initial > fading && fading > sheltered && sheltered < 0.03);
    w.weather = Weather {
        exposure: 1.0,
        forest: 1.0,
        ..Weather::default()
    };
    m.environment.next_call = 0.0;
    advance(&mut m, &mut w, 210, 0.0);
    assert!(!m.environment.bird.playing);
    assert!(!m.environment.layers[1].playing && !m.environment.layers[3].playing);
    w.weather.seconds = 28800.0;
    w.weather.snow = 1.0;
    m.environment.next_call = 0.0;
    m.present(Some(w), TICK);
    assert!(!m.environment.bird.playing);
    w.weather.snow = 0.0;
    m.environment.next_call = 0.0;
    m.present(Some(w), TICK);
    assert!(m.environment.bird.playing);
    assert!((12.0..=34.0).contains(&m.environment.next_call));
    w.weather.rain = 1.0;
    m.present(Some(w), TICK);
    assert_eq!(m.environment.bird.gain, 0.0);
}

#[test]
fn strides_follow_ground_material_and_never_repeat_a_variant() {
    let mut m = mixer(48000);
    let mut w = wet();
    m.present(Some(w), TICK);
    for (base, ids) in [
        (
            pcm::GRASS,
            &["grass", "dirt", "leaves", "birch_leaves", "pine_leaves"][..],
        ),
        (
            pcm::WOOD,
            &["wood", "pine_wood", "birch_wood", "plank", "chest"],
        ),
        (pcm::SNOW, &["snow"]),
        (pcm::SAND, &["sand", "clay", "gravel"]),
        (pcm::STONE, &["stone", "other"]),
    ] {
        for id in ids {
            let floor = format!("exa:{id}");
            let before = m.environment.foot.clip;
            for _ in 0..8 {
                w.body[0] += 0.132;
                m.present(
                    Some(World {
                        floor_id: &floor,
                        ..w
                    }),
                    TICK,
                );
            }
            let voice = m.environment.foot;
            assert!(
                voice.playing && (base..base + 3).contains(&voice.clip),
                "{id}"
            );
            assert_ne!(before, voice.clip);
            assert!((0.31..=0.37).contains(&voice.gain));
            assert!((0.939..=1.061).contains(&voice.pitch));
        }
    }
}

#[test]
fn discontinuities_cannot_complete_a_stride() {
    let mut m = mixer(22050);
    for change in 0..9 {
        m.reset();
        let mut w = wet();
        advance(&mut m, &mut w, 8, 0.14);
        let mut delta = TICK;
        match change {
            0 => w.flying = true,
            1 => w.grounded = false,
            2 => w.floor_id = "",
            3 => w.body[0] += 90.0,
            4 => w.body[1] += 0.11,
            5 => delta = 0.26,
            6 => delta = 0.0,
            7 => w.dead = true,
            _ => w.life_generation += 1,
        }
        m.present(Some(w), delta);
        w.flying = false;
        w.grounded = true;
        w.floor_id = "exa:grass";
        w.dead = false;
        advance(&mut m, &mut w, 7, 0.14);
        assert!(!m.environment.foot.playing, "change {change}");
    }
}

#[test]
fn ui_priority_focus_menu_and_world_gain_are_independent() {
    let mut m = mixer(48000);
    m.configure(true, 0.0, true);
    assert!(m.cue(Cue::Click, 0));
    m.present(None, TICK);
    let click = peak(&mut m, 4096)[0];
    println!("click={click}");
    assert!((0.001..0.1).contains(&click));
    assert!(!m.cue(Cue::Item, 74));
    assert!(m.cue(Cue::Item, 75));
    let mut w = wet();
    m.present(Some(w), TICK);
    assert_eq!(peak(&mut m, 1024), [0.0; 2]);
    assert!(m.cue(Cue::Item, 80));
    assert!(m.cue(Cue::Hit, 81));
    assert!(!m.cue(Cue::Hit, 82));
    assert!(!m.cue(Cue::Click, 200));
    assert!(peak(&mut m, 2048)[0] > 0.001);
    assert!(m.cue(Cue::Click, 201));
    m.configure(false, 1.0, true);
    assert!(!m.cue(Cue::Click, 202));
    assert_eq!(peak(&mut m, 2048), [0.0; 2]);
    m.configure(true, 1.0, false);
    w.menu_visible = true;
    advance(&mut m, &mut w, 100, 0.0);
    assert!(!m.cue(Cue::Click, 203));
    assert!(peak(&mut m, 2048)[0] > 0.004);
    m.configure(true, 1.0, true);
    assert!(!m.cue(Cue::Hit, 204));
    assert!(m.cue(Cue::Click, 204));
    m.configure(true, 0.0, true);
    assert!(peak(&mut m, 512)[0] > 0.001);
    m.configure(true, 0.0, false);
    assert_eq!(peak(&mut m, 1024), [0.0; 2]);
}

fn zombie(x: f32, tick: u32) -> Actor {
    Actor {
        id: 9001,
        hp: 20,
        kind: 1,
        position: [x, 0.0, (tick as f32 - 21.0) * DX],
    }
}

fn camera(revision: u64, row: &dyn Fn(usize) -> Actor) -> Spatial<'_> {
    Spatial {
        ear: [0.0, 1.58, 0.0],
        yaw: 0.0,
        revision,
        len: 1,
        row,
    }
}

fn walk(m: &mut Mixer, w: World<'_>, x: f32, ticks: std::ops::Range<u32>) {
    for i in ticks {
        let row = |_| zombie(x, i);
        m.present(
            Some(World {
                spatial: Some(camera(i.into(), &row)),
                ..w
            }),
            TICK,
        );
    }
}

// As in the legacy spatial probe, silence ambient layers while retaining the production world fader.
fn isolated(m: &mut Mixer) -> [f32; 2] {
    m.environment.reset();
    peak(m, 4096)
}

#[test]
fn spatial_pcm_rolloff_orientation_and_reused_snapshot() {
    let mut m = mixer(48000);
    let mut measure = |x, gain, yaw| {
        m.reset();
        m.configure(true, gain, true);
        walk(&mut m, wet(), x, 0..22);
        let row = |_| panic!("repeated frames must not read rows");
        let scene = Spatial {
            yaw,
            ..camera(21, &row)
        };
        m.present(
            Some(World {
                spatial: Some(scene),
                ..wet()
            }),
            TICK,
        );
        isolated(&mut m)
    };
    let left = measure(-3.0, 1.0, 0.0);
    let right = measure(3.0, 1.0, 0.0);
    let turned = measure(3.0, 1.0, std::f32::consts::PI);
    let quiet = measure(3.0, 0.25, 0.0);
    let far = measure(12.0, 1.0, 0.0);
    let outside = measure(15.0, 1.0, 0.0);
    println!("left={left:?} right={right:?} turned={turned:?} far={far:?} quarter={quiet:?} outside={outside:?}");
    assert!(left[0] > left[1] * 1.8 && right[1] > right[0] * 1.8 && turned[0] > turned[1] * 1.8);
    assert!(right[1] > 0.01 && right[1] > far[1] * 2.0 && far[1] > 0.001);
    assert_eq!(quiet, right.map(|s| s * 0.25));
    assert_eq!(outside, [0.0; 2]);
}

#[test]
fn actor_probe_is_isolated_and_does_not_advance_pcm() {
    let mut m = mixer(48000);
    walk(&mut m, wet(), 2., 0..21);
    assert_eq!(m.footstep(9001), Some(Footstep::Quiet));
    for (ticks, kind) in [
        (21..22, Footstep::Heavy as fn(f32) -> Footstep),
        (22..38, Footstep::Scuff),
    ] {
        walk(&mut m, wet(), 2., ticks);
        m.environment.reset();
        assert_eq!(m.footstep(9002), None);
        let before = m.footstep(9001);
        assert_eq!(m.footstep(9001), before);
        let [l, r] = peak(&mut m, 256);
        assert_eq!(before, Some(kind(l.max(r))));
    }
    m.reset();
    assert_eq!(m.footstep(9001), None);
}

#[test]
fn heavy_then_scuff_and_idle_expiry() {
    let mut m = mixer(48000);
    walk(&mut m, wet(), 2.0, 0..21);
    assert_eq!(m.spatial_counts(), (1, 0));
    walk(&mut m, wet(), 2.0, 21..22);
    let heavy = isolated(&mut m);
    assert_eq!(m.spatial_counts(), (1, 1));
    walk(&mut m, wet(), 2.0, 22..37);
    assert_eq!(m.spatial_counts(), (1, 1));
    walk(&mut m, wet(), 2.0, 37..38);
    let scuff = isolated(&mut m);
    assert!(heavy[1] > 0.01 && scuff[1] > 0.001 && heavy != scuff);
    let row = |_| panic!("duplicate snapshot");
    let mut w = World {
        spatial: Some(camera(37, &row)),
        ..wet()
    };
    advance(&mut m, &mut w, 3, 0.0);
    assert_eq!(m.spatial_counts(), (1, 1));
    advance(&mut m, &mut w, 12, 0.0);
    assert_eq!(m.spatial_counts(), (1, 0));
    walk(&mut m, wet(), 2.0, 38..40);
    assert_eq!(isolated(&mut m), [0.0; 2]);
}

#[test]
fn actor_removal_hitches_falls_and_listener_teleports_stop_live_tails() {
    let mut m = mixer(48000);
    for change in 0..11 {
        m.reset();
        walk(&mut m, wet(), 2.0, 0..22);
        assert!(isolated(&mut m)[1] > 0.001);
        let mut actor = zombie(2.0, 22);
        match change {
            0 => actor.hp = 0,
            1 => actor.kind = 0,
            2 => actor.position[0] += 2.0,
            3 => actor.position[1] -= 0.01,
            4 => actor.position[0] = 15.0,
            5 => actor.id += 1,
            _ => {}
        }
        let row = |_| actor;
        let mut scene = camera(22, &row);
        let mut dt = TICK;
        match change {
            6 => scene.len = 0,
            7 => dt = 0.5,
            8 => {
                scene.ear[0] = 3.0;
                scene.revision = 21;
            }
            9 => dt = 0.0,
            _ => {}
        }
        m.present(
            Some(World {
                spatial: (change != 10).then_some(scene),
                ..wet()
            }),
            dt,
        );
        assert_eq!(isolated(&mut m), [0.0; 2], "change {change}");
        walk(&mut m, wet(), 2.0, 23..25);
        assert_eq!(m.spatial_counts(), (1, 0));
    }
}

#[test]
fn death_keeps_loops_and_revival_has_fresh_baselines() {
    let mut m = mixer(48000);
    let mut w = wet();
    advance(&mut m, &mut w, 150, 0.0);
    walk(&mut m, w, 2.0, 0..22);
    let row = |_| zombie(2.0, 21);
    w.spatial = Some(camera(21, &row));
    advance(&mut m, &mut w, 8, 0.132);
    assert!(m.environment.foot.playing && m.spatial_counts() == (1, 1));
    assert!(m.cue(Cue::Hit, 0));
    let positions = m.environment.layers.map(|v| v.position);
    w.dead = true;
    advance(&mut m, &mut w, 40, 0.132);
    assert_eq!(m.spatial_counts(), (0, 0));
    assert!(!m.environment.foot.playing && !m.ui.voice.playing);
    assert_eq!(positions, m.environment.layers.map(|v| v.position));
    assert!(m.environment.layers[3].gain > 0.245 && peak(&mut m, 8192)[0] > 0.004);
    w.dead = false;
    advance(&mut m, &mut w, 8, 0.132);
    assert!(!m.environment.foot.playing);
    advance(&mut m, &mut w, 1, 0.132);
    assert!(m.environment.foot.playing);
    walk(&mut m, w, 2.0, 22..42);
    assert_eq!(m.spatial_counts(), (1, 0));
    walk(&mut m, w, 2.0, 42..43);
    assert_eq!(m.spatial_counts(), (1, 1));
}

#[test]
fn dense_pages_preserve_late_rows_and_drop_excess_strikes() {
    let mut m = mixer(48000);
    let mut w = wet();
    advance(&mut m, &mut w, 150, 0.0);
    let reads = Cell::new(0);
    for i in 0..25 {
        let row = |index: usize| {
            reads.set(reads.get() + 1);
            let x = if index < 1024 {
                40.0
            } else {
                0.5 + (index - 1024) as f32 * 0.08
            };
            Actor {
                id: index as u32,
                ..zombie(x, i)
            }
        };
        let scene = Spatial {
            len: 1088,
            ..camera(i.into(), &row)
        };
        w.body[0] += 0.132;
        m.present(
            Some(World {
                spatial: Some(scene),
                ..w
            }),
            TICK,
        );
        assert!(reads.replace(0) <= 512 + 16);
    }
    assert_eq!(m.spatial_counts(), (16, 3));
    assert!(m.environment.foot.playing && m.environment.layers[3].gain > 0.245);
    assert!(m.cue(Cue::Hit, 1));
    let p = peak(&mut m, 11520);
    println!("dense={p:?}");
    assert!(p.into_iter().all(|v| (0.02..0.8).contains(&v)));
    // A replacement ID in the same off-page row must start its own trajectory.
    let changed = |index: usize| Actor {
        id: index as u32 + 10000,
        ..zombie(1.0, 25)
    };
    let scene = Spatial {
        len: 1088,
        ..camera(25, &changed)
    };
    m.present(
        Some(World {
            spatial: Some(scene),
            ..w
        }),
        TICK,
    );
    assert_eq!(m.spatial_counts(), (16, 0));
    m.present(Some(w), TICK);
    assert_eq!(m.spatial_counts(), (0, 0));
}

#[test]
fn session_life_identity_focus_and_mute_clear_old_pcm() {
    let mut m = mixer(48000);
    for change in 0..7 {
        m.reset();
        m.configure(true, 1.0, true);
        let mut w = wet();
        let row = |_| zombie(2.0, 21);
        walk(&mut m, w, 2.0, 0..22);
        w.spatial = Some(camera(21, &row));
        advance(&mut m, &mut w, 8, 0.132);
        assert!(m.environment.foot.playing && m.spatial_counts() == (1, 1));
        if change != 5 {
            assert!(m.cue(Cue::Hit, 0));
        }
        assert!(peak(&mut m, 1024)[1] > 0.001);
        match change {
            0 => w.generation += 1,
            1 => w.life_generation += 1,
            2 => w.player_id += 1,
            3 => m.present(None, TICK),
            4 => m.configure(false, 1.0, true),
            5 => m.configure(true, 0.0, true),
            _ => m.reset(),
        }
        if change <= 2 {
            m.present(Some(w), 0.0);
        }
        assert_eq!(peak(&mut m, 2048), [0.0; 2], "change {change}");
        assert!(!m.environment.foot.playing && m.spatial_counts().1 == 0);
        m.configure(true, 1.0, true);
        advance(&mut m, &mut w, 7, 0.14);
        assert!(!m.environment.foot.playing && m.spatial_counts().1 == 0);
    }
}
