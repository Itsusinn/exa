//! Load, validate and allocate bundled sounds and UI cues only during mixer creation.
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub(super) const RATE: u32 = 22_050;
const MAX_BYTES: usize = 1 << 20;
macro_rules! clips {
    ($($name:literal),+ $(,)?) => {
        const FILES: [(&str, &[u8]); 22] = [
            $(($name, include_bytes!(concat!("../../../../assets/audio/", $name)))),+
        ];
    };
}

clips! {
    "wind.wav",
    "brook.wav",
    "canopy.wav",
    "rain.wav",
    "bird0.wav",
    "bird1.wav",
    "bird2.wav",
    "grass0.wav",
    "grass1.wav",
    "grass2.wav",
    "stone0.wav",
    "stone1.wav",
    "stone2.wav",
    "wood0.wav",
    "wood1.wav",
    "wood2.wav",
    "snow0.wav",
    "snow1.wav",
    "snow2.wav",
    "sand0.wav",
    "sand1.wav",
    "sand2.wav",
}
pub(super) const BIRD: usize = 4;
pub(super) const GRASS: usize = 7;
pub(super) const STONE: usize = 10;
pub(super) const WOOD: usize = 13;
pub(super) const SNOW: usize = 16;
pub(super) const SAND: usize = 19;
pub(super) const UI: usize = FILES.len();

pub(super) struct Bank(Vec<Box<[f32]>>);

impl Bank {
    pub fn load(root: Option<&Path>) -> io::Result<Self> {
        let mut clips = Vec::with_capacity(UI + 3);
        for (name, bytes) in FILES {
            let clip = match root {
                Some(dir) => load_clip(&dir.join(name)),
                None => decode(bytes),
            }
            .map_err(|err| {
                io::Error::new(err.kind(), format!("failed to load sound {name} ({err})"))
            })?;
            clips.push(clip);
        }
        clips.extend([tone(640.0, 0.045), tone(910.0, 0.055), tone(145.0, 0.12)]);
        Ok(Self(clips))
    }

    pub fn samples(&self, index: usize) -> &[f32] {
        &self.0[index]
    }
}

fn load_clip(path: &Path) -> io::Result<Box<[f32]>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    decode(&bytes)
}

fn decode(bytes: &[u8]) -> io::Result<Box<[f32]>> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "expected a 22050 Hz mono PCM16 WAV",
        )
    };
    // Bundled clips require a canonical 44-byte header. Hound also accepts
    // extra chunks, padded samples and files with an inaccurate RIFF size.
    if !(46..=MAX_BYTES).contains(&bytes.len())
        || bytes[4..8] != (bytes.len() as u32 - 8).to_le_bytes()
        || &bytes[12..16] != b"fmt "
        || bytes[16..20] != 16_u32.to_le_bytes()
        || &bytes[36..40] != b"data"
        || bytes[40..44] != (bytes.len() as u32 - 44).to_le_bytes()
    {
        return Err(invalid());
    }
    let reader = hound::WavReader::new(bytes).map_err(|_| invalid())?;
    let expected = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    if reader.spec() != expected || reader.len() as usize * 2 != bytes.len() - 44 {
        return Err(invalid());
    }
    reader
        .into_samples::<i16>()
        .map(|sample| {
            sample
                .map(|v| f32::from(v) / 32768.0)
                .map_err(|_| invalid())
        })
        .collect()
}

fn tone(hz: f64, seconds: f64) -> Box<[f32]> {
    let count = (seconds * RATE as f64).round() as usize;
    (0..count)
        .map(|i| {
            let t = i as f64 / (count - 1) as f64;
            let phase = std::f64::consts::TAU * hz * i as f64 / RATE as f64;
            let envelope = (t * 20.0).min(1.0) * (1.0 - t).powi(3);
            (envelope * (22000.0 * phase.sin() + 7000.0 * (phase * 2.37).sin())).round() as f32
                / 32768.0
        })
        .collect()
}

#[derive(Clone, Copy, Default)]
pub(super) struct Voice {
    pub clip: usize,
    pub gain: f32,
    pub position: f64,
    pub pitch: f64,
    pub playing: bool,
}

impl Voice {
    pub fn start(clip: usize, gain: f32, pitch: f64) -> Self {
        Self {
            clip,
            gain,
            position: 0.0,
            pitch,
            playing: true,
        }
    }

    // Loop four ambient tracks. Release other voices at end and retain fractional sample positions across buffers.
    pub fn mix(&mut self, bank: &Bank, ratio: f64, pan: [f32; 2], out: &mut [[f32; 2]]) {
        if !self.playing {
            return;
        }
        let samples = bank.samples(self.clip);
        let step = ratio * self.pitch;
        let looping = self.clip < BIRD;
        let tail = if looping { samples[0] } else { 0.0 };
        for frame in out {
            let i = self.position as usize;
            let left = samples[i];
            let right = samples.get(i + 1).copied().unwrap_or(tail);
            let value = (left + (right - left) * self.position.fract() as f32) * self.gain;
            frame[0] += value * pan[0];
            frame[1] += value * pan[1];
            self.position += step;
            if self.position >= samples.len() as f64 {
                if !looping {
                    self.playing = false;
                    break;
                }
                self.position %= samples.len() as f64;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_bank_matches_all_original_samples() {
        let disk = Bank::load(Some(&super::super::tests::assets())).unwrap();
        let embedded = Bank::load(None).unwrap();
        assert_eq!(embedded.0.len(), 22 + 3);
        for (index, samples) in embedded.0.iter().enumerate() {
            if let Some((_, bytes)) = FILES.get(index) {
                let reference = bytes[44..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&b| f32::from(i16::from_le_bytes(b)) / 32768.0);
                assert!(
                    samples.iter().copied().eq(reference),
                    "PCM mismatch in clip {index}"
                );
            }
            assert!(samples.iter().any(|v| *v != 0.0), "silent clip {index}");
            assert!(
                samples.as_ref() == disk.samples(index),
                "sample mismatch in clip {index}"
            );
        }
    }

    #[test]
    fn rejects_truncated_oversize_and_incompatible_pcm() {
        let mut bytes = std::fs::read(super::super::tests::assets().join(FILES[0].0)).unwrap();
        for len in [0, 11, 43, 44, 45, 46, bytes.len() - 1] {
            assert!(decode(&bytes[..len]).is_err());
        }
        for offset in [0, 4, 8, 16, 20, 22, 24, 28, 32, 34, 36, 40] {
            bytes[offset] ^= 1;
            assert!(decode(&bytes).is_err());
            bytes[offset] ^= 1;
        }
        bytes.resize(MAX_BYTES + 2, 0);
        assert!(decode(&bytes).is_err());
    }
}
