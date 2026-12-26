use super::*;
use exa_client_runtime::audio::Mixer;

const RATE: u32 = 48000;

pub(super) fn river_mix(trial: &mut Trial, cam: Camera, opts: Options<'_>) -> Result<()> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio");
    let mut mix = Mixer::load(root, RATE, 17)?;
    let mut replay = Replay::default();
    let mut pcm = [[0.; 2]; RATE as usize / 30];
    let mut samples = Vec::with_capacity(3 * RATE as usize * 4);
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
            samples.extend_from_slice(&((v * 32767.).round() as i16).to_le_bytes());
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
    let size = u32::try_from(samples.len())?;
    ensure!(size == 3 * RATE * 4);
    let mut file = File::create_new(trial.out.join("river.wav"))?;
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + size).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16_u32.to_le_bytes())?;
    file.write_all(&1_u16.to_le_bytes())?;
    file.write_all(&2_u16.to_le_bytes())?;
    file.write_all(&RATE.to_le_bytes())?;
    file.write_all(&(RATE * 4).to_le_bytes())?;
    file.write_all(&4_u16.to_le_bytes())?;
    file.write_all(&16_u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&size.to_le_bytes())?;
    file.write_all(&samples)?;
    writeln!(
        trial.images,
        "river.wav frames={} peak={peak} rms={rms}",
        RATE * 3
    )?;
    Ok(())
}
