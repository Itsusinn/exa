use super::*;
use exa_client_runtime::audio::Mixer;

const RATE: u32 = 48000;

pub(super) fn river_mix(trial: &mut Trial, cam: Camera, opts: Options<'_>) -> Result<()> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio");
    let mut mix = Mixer::load(root, RATE, 17)?;
    let mut replay = Replay::default();
    let mut pcm = [[0.; 2]; RATE as usize / 30];
    let mut samples = Vec::with_capacity(3 * RATE as usize * 2);
    let mut peak = 0f32;
    let mut energy = 0f64;
    for i in 0..90 {
        let at = Duration::from_secs_f64(41760. + i as f64 / 30.);
        let p = replay
            .present(&trial.game, cam, at, opts, 1. / 30., Some(&mut mix))
            .context("Missing river sample")?;
        ensure!(p.exposure == 1. && p.surface.water > 0. && p.weather.rain > 0.);
        mix.mix(&mut pcm);
        for &v in pcm.iter().flatten() {
            ensure!(v.is_finite() && v.abs() < 1.);
            peak = peak.max(v.abs());
            energy += f64::from(v).powi(2);
            samples.push((v * 32767.).round() as i16);
        }
    }
    let rms = (energy / (6 * RATE) as f64).sqrt();
    ensure!(rms > 1e-5 && peak > 0.);
    let lost = Options {
        focused: false,
        ..opts
    };
    ensure!(replay
        .present(
            &trial.game,
            cam,
            Duration::from_secs(41764),
            lost,
            1. / 30.,
            Some(&mut mix)
        )
        .is_some());
    mix.mix(&mut pcm);
    ensure!(pcm.iter().flatten().all(|v| *v == 0.));
    ensure!(samples.len() == 3 * RATE as usize * 2);
    let file = File::create_new(trial.out.join("river.wav"))?;
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(std::io::BufWriter::new(file), spec)?;
    for sample in samples {
        writer.write_sample(sample)?;
    }
    writer.finalize()?;
    writeln!(
        trial.images,
        "river.wav frames={} peak={peak} rms={rms}",
        RATE * 3
    )?;
    Ok(())
}
