use super::*;
use exa_native_client::settings::{Settings, Startup};
use std::{
    cell::RefCell,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

fn root() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("sound-{}-{stamp}", std::process::id()))
}

fn world() -> (Controller, Startup, Settings) {
    let dir = root();
    let start = Startup::resolve(["--demo"], &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })
    .unwrap();
    let (mut game, file) = Controller::open(&start, Mode::Virtual).unwrap();
    let _ = game.focus(true);
    let _ = game.tick(0.04);
    (game, start, file.values)
}

fn options<'a>(start: &'a Startup, settings: &'a Settings) -> Options<'a> {
    Options {
        features: &start.features,
        settings,
        focused: true,
        menu_visible: false,
        gi_ready: false,
    }
}

#[cfg(feature = "window-check")]
pub(crate) fn footstep(sound: &Sound, id: u32) -> Option<exa_native_client::audio::Footstep> {
    let playback = sound
        .playback
        .as_ref()
        .expect("Missing virtual audio output");
    assert!(playback.memory.is_some());
    playback.mixer.footstep(id)
}

#[cfg(feature = "window-check")]
pub(crate) fn peak(sound: &Sound) -> f32 {
    let p = sound.playback.as_ref().expect("No virtual output");
    assert!(p.memory.is_some());
    assert_eq!(p.writer.len(), ahead(p.rate));
    p.writer.peak()
}

pub(crate) fn audible(sound: &mut Sound) -> bool {
    let mut pcm = [1.; 1024];
    sound
        .playback
        .as_mut()
        .unwrap()
        .memory
        .as_mut()
        .expect("Test opened a device")
        .render(&mut pcm, 2, |v| v);
    pcm.iter().any(|v| v.abs() > 0.)
}

#[test]
fn prefer_packaged_audio_without_using_cwd() {
    let root = root();
    let exe = root.join("exa.exe");
    assert!(open_mixer(Some(&exe), 48_000).is_ok());
    assert!(open_mixer(None, 48_000).is_ok());
    assert!(open_mixer(None, 0).is_err());
    let audio = root.join("audio");
    std::fs::create_dir_all(&audio).unwrap();
    assert!(open_mixer(Some(&exe), 48_000).is_err());
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio");
    let mut count = 0;
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|s| s == "wav") {
            std::fs::copy(entry.path(), audio.join(entry.file_name())).unwrap();
            count += 1;
        }
    }
    assert_eq!(count, 22);
    assert!(open_mixer(Some(&exe), 48_000).is_ok());
    std::fs::write(audio.join("sand2.wav"), b"truncated").unwrap();
    assert!(open_mixer(Some(&exe), 48_000).is_err());
}

#[cfg(feature = "window-check")]
#[test]
fn virtual_peak_observes_only_unread_stereo_samples() {
    let (mut writer, mut reader) = queue::channel(2);
    assert_eq!(writer.push(&[[0., -0.8], [0.1, 0.]]), 2);
    assert_eq!(writer.peak(), 0.8);
    let mut pcm = [0.; 2];
    reader.render(&mut pcm, 2, |v| v);
    assert_eq!(pcm, [0., -0.8]);
    assert_eq!(writer.peak(), 0.1);
    assert_eq!(writer.push(&[[-0.6, 0.]]), 1);
    assert_eq!(writer.peak(), 0.6);
    writer.clear();
    assert_eq!(writer.peak(), 0.);
    assert_eq!(writer.push(&[[0., 0.]]), 1);
    assert_eq!(writer.peak(), 0.);
}

#[test]
fn channels_wrap_overflow_underflow_and_shutdown() {
    let (mut writer, mut reader) = queue::channel(2);
    let frames = [[0.25, -0.75], [0.5, 1.], [1., 1.]];
    assert_eq!(writer.push(&frames), 2);
    assert_eq!(writer.push(&frames), 0);
    let mut mono = [1.];
    reader.render(&mut mono, 1, |v| v);
    assert_eq!(mono, [-0.25]);
    assert_eq!(writer.push(&frames), 1);
    let mut surround = [1.; 13];
    reader.render(&mut surround, 4, |v| v);
    assert_eq!(
        surround,
        [0.5, 1., 0., 0., 0.25, -0.75, 0., 0., 0., 0., 0., 0., 0.]
    );
    writer.push(&frames);
    drop(writer);
    reader.render(&mut surround, 2, |v| v);
    assert_eq!(surround, [0.; 13]);
}

#[test]
fn clear_during_callback_cannot_replay_or_consume_replacement() {
    let (mut writer, mut reader) = queue::channel(2);
    writer.push(&[[1., 1.]; 2]);
    let writer = RefCell::new(writer);
    let mut pcm = [1.; 4];
    reader.render(&mut pcm, 2, |sample| {
        if sample == 1. {
            let mut writer = writer.borrow_mut();
            writer.clear();
            writer.push(&[[0.25, 0.5]; 2]);
        }
        sample
    });
    assert_eq!(pcm, [0.; 4]);
    reader.render(&mut pcm, 2, |v| v);
    assert_eq!(pcm, [0.25, 0.5, 0.25, 0.5]);
}

#[test]
fn real_click_duration_and_resampling_survive_delivery() {
    for rate in [8_000, 22_050, 44_100, 48_000, 96_000, 384_000] {
        let mut mixer = open_mixer(None, rate).unwrap();
        mixer.configure(true, 0., true);
        assert!(mixer.cue(Cue::Click, 0));
        assert!(!mixer.cue(Cue::Item, 20));
        let n = ahead(rate);
        let mut pcm = vec![[0.; 2]; n];
        mixer.mix(&mut pcm);
        let (mut writer, mut reader) = queue::channel(n);
        assert_eq!(writer.push(&pcm), n);
        let mut out = vec![1.; n * 2];
        reader.render(&mut out, 2, |v| v);
        assert_eq!(out, pcm.as_flattened());
        // The envelope tail quantizes to zero. Compare the waveform at matching times at the original sample rate.
        let mut source = open_mixer(None, 22_050).unwrap();
        source.configure(true, 0., true);
        assert!(source.cue(Cue::Click, 0));
        let mut reference = vec![[0.; 2]; ahead(22_050) + 2];
        source.mix(&mut reference);
        assert!(pcm.iter().any(|f| f[0].abs() > 0.01));
        for (i, frame) in pcm.iter().enumerate() {
            let t = i as f64 * 22_050. / f64::from(rate);
            let j = t as usize;
            let expected =
                reference[j][0] + (reference[j + 1][0] - reference[j][0]) * t.fract() as f32;
            assert!((frame[0] - expected).abs() < 1e-6, "{rate} Hz frame {i}");
        }
    }
}

#[test]
fn controller_world_pause_focus_settings_and_v7_fallback() {
    let (game, mut start, mut settings) = world();
    let mut sound = Sound::new(Mode::Virtual);
    let mut opts = options(&start, &settings);
    let p = sound.present(&game, opts, 0.04, 0).unwrap();
    assert_eq!(p.weather.seconds, 28_800.);
    let revision = p.sample_revision;
    assert!(audible(&mut sound));
    assert_eq!(
        sound.playback.as_ref().unwrap().mixer.spatial_counts(),
        (1, 0)
    );
    opts.menu_visible = true;
    assert_eq!(
        sound
            .present(&game, opts, 0.1, 100)
            .unwrap()
            .sample_revision,
        revision
    );
    assert!(audible(&mut sound));
    sound.silence();
    assert!(!audible(&mut sound));
    opts.focused = false;
    sound.event(&game.frame(), opts, Some(Cue::Click), 200);
    sound.present(&game, opts, 0.1, 200);
    assert!(!audible(&mut sound));
    opts.focused = true;
    sound.present(&game, opts, 0.1, 300);
    assert!(audible(&mut sound));
    settings.world_muted = true;
    let opts = options(&start, &settings);
    sound.event(&game.frame(), opts, None, 400);
    assert!(!audible(&mut sound));
    sound.event(&game.frame(), opts, Some(Cue::Click), 420);
    sound.present(&game, opts, 0.1, 430);
    assert!(audible(&mut sound));
    settings.ui_sound = false;
    let opts = options(&start, &settings);
    sound.event(&game.frame(), opts, Some(Cue::Click), 600);
    sound.present(&game, opts, 0.1, 610);
    assert!(!audible(&mut sound));
    settings.world_muted = false;
    settings.ui_sound = true;
    start.features.v7 = false;
    let opts = options(&start, &settings);
    assert!(sound.present(&game, opts, 0.1, 700).is_none());
    assert!(!audible(&mut sound));
    sound.event(&game.frame(), opts, Some(Cue::Click), 710);
    sound.present(&game, opts, 0.1, 720);
    assert!(audible(&mut sound));
}

#[test]
fn generation_disconnect_home_click_reentry_and_exit() {
    let (mut game, start, settings) = world();
    let opts = options(&start, &settings);
    let mut sound = Sound::new(Mode::Virtual);
    sound.present(&game, opts, 0.04, 0);
    assert!(audible(&mut sound));
    let mut next = Source::read(&game.frame());
    next.life += 1;
    sound.sync(next, opts);
    assert!(!audible(&mut sound));
    sound.present(&game, opts, 0.04, 40);
    assert!(audible(&mut sound));
    let _ = game.disconnect();
    assert_eq!(game.frame().flow, Flow::Home);
    sound.event(&game.frame(), opts, None, 50);
    assert!(!audible(&mut sound));
    assert!(sound.present(&game, opts, 0.1, 150).is_none());
    assert!(!audible(&mut sound));
    sound.event(&game.frame(), opts, Some(Cue::Click), 160);
    sound.present(&game, opts, 0.1, 170);
    assert!(audible(&mut sound));
    let _ = game.start(&start, start.launch.mode).unwrap();
    sound.event(&game.frame(), opts, None, 180);
    assert!(!audible(&mut sound));
    assert!(sound.present(&game, opts, 0.1, 190).is_some());
    assert!(audible(&mut sound));
    let _ = game.request_exit();
    sound.present(&game, opts, 0.1, 200);
    assert!(sound.playback.is_none());
}

#[test]
fn feedback_deduplicates_authoritative_changes_and_prioritizes_damage() {
    let (game, _, _) = world();
    let mut feedback = Feedback::default();
    let mut model = Default::default();
    let mut observe = |world: &_| {
        feedback.observe(&Frame {
            world,
            ..game.frame()
        })
    };
    assert_eq!(observe(&model), None);
    model.inventory.selected = 2;
    assert_eq!(observe(&model), Some(Cue::Item));
    assert_eq!(observe(&model), None);
    model.hp -= 1;
    model.inventory.selected = 4;
    assert_eq!(observe(&model), Some(Cue::Hit));
    assert_eq!(observe(&model), None);
    model.hp += 1;
    model.inventory.revision += 1;
    assert_eq!(observe(&model), None);
}

#[test]
fn unavailable_output_keeps_weather_and_does_not_queue_missed_cues() {
    let (game, start, mut settings) = world();
    settings.world_muted = true;
    let opts = options(&start, &settings);
    let mut sound = Sound::new(Mode::Virtual);
    sound.retry = Instant::now() + Duration::from_secs(30);
    let revision = sound.present(&game, opts, 0.04, 0).unwrap().sample_revision;
    sound.event(&game.frame(), opts, Some(Cue::Click), 10);
    assert!(sound.playback.is_none());
    sound.retry = Instant::now();
    let p = sound.present(&game, opts, 0.04, 40).unwrap();
    assert_eq!(p.sample_revision, revision);
    assert!(!audible(&mut sound));
}

#[cfg(windows)]
#[test]
fn signed_and_unsigned_device_samples_have_digital_silence() {
    use cpal::Sample;
    let (mut writer, mut reader) = queue::channel(2);
    writer.push(&[[-0.5, 0.5]; 2]);
    let mut signed = [0_i16; 2];
    reader.render(&mut signed, 2, i16::from_sample);
    assert_eq!(signed, [-16384, 16384]);
    let mut unsigned = [0_u8; 4];
    reader.render(&mut unsigned, 2, u8::from_sample);
    assert_eq!(unsigned, [64, 192, 128, 128]);
}
