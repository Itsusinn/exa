//! Default system output. Keep device queries, error reporting and cleanup outside the callback.
use super::queue::{self, Reader, Writer};
use anyhow::{bail, ensure, Context, Result};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{self, RecvTimeoutError, TryRecvError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use super::Playback;

/// Use one device thread at a time. CPAL waits for callbacks on stream drop, so keep that wait off the main loop.
pub(super) struct Session {
    ready: mpsc::Receiver<Result<Playback>>,
    stop: mpsc::SyncSender<()>,
    stopped: mpsc::Receiver<()>,
    deadline: Option<Instant>,
}

impl Session {
    pub(super) fn start() -> Result<Self> {
        let (tx, ready) = mpsc::sync_channel(2);
        let (stop, quit) = mpsc::sync_channel(1);
        let (done, stopped) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("exa-audio".into())
            .spawn(move || {
                let run = || -> Result<()> {
                    let (mut output, writer, rate) = Output::open()?;
                    let playback = Playback::new(writer, None, rate)?;
                    if tx.send(Ok(playback)).is_err() {
                        return Ok(());
                    }
                    while let Err(RecvTimeoutError::Timeout) =
                        quit.recv_timeout(Duration::from_millis(200))
                    {
                        ensure!(
                            output.healthy(),
                            "Default audio output interrupted or callback stalled"
                        );
                    }
                    Ok(())
                };
                // Reopen only after the previous attempt finishes releasing its device.
                if let Err(error) = run() {
                    let _ = tx.send(Err(error));
                }
                let _ = done.send(());
            })?;
        Ok(Self {
            ready,
            stop,
            stopped,
            deadline: Some(Instant::now() + Duration::from_secs(5)),
        })
    }

    pub(super) fn poll(&mut self) -> Result<Option<Playback>> {
        match self.ready.try_recv() {
            Ok(result) => {
                self.deadline = None;
                result.map(Some)
            }
            Err(TryRecvError::Disconnected) => bail!("Audio thread stopped"),
            Err(TryRecvError::Empty) => {
                if self.deadline.is_some_and(|t| Instant::now() >= t) {
                    self.deadline = None;
                    eprintln!("Still waiting for default audio output, continuing silently");
                }
                Ok(None)
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop.try_send(());
        // Bound normal shutdown so a stuck driver cannot stall saves or exit.
        if let Err(RecvTimeoutError::Timeout) =
            self.stopped.recv_timeout(Duration::from_millis(200))
        {
            eprintln!("Audio device still shutting down in background, stopped waiting");
        }
    }
}

#[derive(Default)]
struct Health {
    failed: AtomicBool,
    frames: AtomicU64,
}

struct Output {
    _stream: Stream,
    health: Arc<Health>,
    last: u64,
    changed: Instant,
}

impl Output {
    fn open() -> Result<(Self, Writer, u32)> {
        let device = cpal::default_host()
            .default_output_device()
            .context("No default output device found")?;
        let format = device.default_output_config()?;
        let config = format.config();
        #[cfg(test)]
        println!(
            "CPAL default output {config:?}, sample format {}",
            format.sample_format()
        );
        let rate = config.sample_rate;
        ensure!(
            (8_000..=384_000).contains(&rate) && (1..=32).contains(&config.channels),
            "Unsupported default output configuration {config:?}"
        );
        let (writer, reader) = queue::channel(super::ahead(rate));
        let health = Arc::new(Health::default());
        let stream = match format.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, reader, &health),
            SampleFormat::I16 => build::<i16>(&device, &config, reader, &health),
            SampleFormat::I32 => build::<i32>(&device, &config, reader, &health),
            SampleFormat::I64 => build::<i64>(&device, &config, reader, &health),
            SampleFormat::U8 => build::<u8>(&device, &config, reader, &health),
            other => bail!("Unsupported default output format {other}"),
        }?;
        stream.play()?;
        Ok((
            Self {
                _stream: stream,
                health,
                last: 0,
                changed: Instant::now(),
            },
            writer,
            rate,
        ))
    }

    fn healthy(&mut self) -> bool {
        let n = self.health.frames.load(Relaxed);
        if n != self.last {
            self.last = n;
            self.changed = Instant::now();
        }
        !self.health.failed.load(Relaxed) && self.changed.elapsed() < Duration::from_secs(3)
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: &StreamConfig,
    mut reader: Reader,
    health: &Arc<Health>,
) -> Result<Stream> {
    let channels = usize::from(config.channels);
    let progress = health.clone();
    let error = health.clone();
    Ok(device.build_output_stream(
        config,
        move |out: &mut [T], _| {
            if progress.failed.load(Relaxed) {
                out.fill(T::EQUILIBRIUM);
                return;
            }
            reader.render(out, channels, T::from_sample);
            progress
                .frames
                .fetch_add((out.len() / channels) as u64, Relaxed);
        },
        move |_| error.failed.store(true, Relaxed),
        None,
    )?)
}

#[cfg(test)]
#[test]
fn failed_device_retries_only_after_backoff_and_drops_its_queue() {
    use super::{Mode, Output as State, Sound};
    let (tx, ready) = mpsc::sync_channel(2);
    let (stop, quit) = mpsc::sync_channel(1);
    let (done, stopped) = mpsc::sync_channel(1);
    let mut sound = Sound::new(Mode::Virtual);
    sound.output = State::Opening(Session {
        ready,
        stop,
        stopped,
        deadline: None,
    });
    sound.recover();
    assert!(matches!(sound.output, State::Opening(_)));
    let (writer, mut reader) = queue::channel(8);
    let mut playback = Playback::new(writer, None, 48_000).unwrap();
    playback.writer.push(&[[0.5; 2]; 8]);
    tx.send(Ok(playback)).unwrap();
    sound.recover();
    assert!(matches!(sound.output, State::Streaming(..)));
    tx.send(Err(anyhow::anyhow!("Simulated device failure")))
        .unwrap();
    done.send(()).unwrap();
    sound.recover();
    quit.try_recv().unwrap();
    let mut pcm = [1.; 16];
    reader.render(&mut pcm, 2, |v| v);
    assert_eq!(pcm, [0.; 16]);
    let State::Waiting(retry) = sound.output else {
        panic!("Expected audio device backoff");
    };
    for _ in 0..120 {
        sound.recover();
        assert!(matches!(sound.output, State::Waiting(at) if at == retry));
    }
    sound.output = State::Waiting(Instant::now());
    sound.recover();
    assert!(matches!(sound.output, State::Virtual(_)));
}

#[cfg(test)]
#[test]
#[ignore = "Requires explicit permission for silent output on the default device to check callback progress and shutdown"]
fn silent_default_output() {
    assert_eq!(std::env::var("EXA_TEST_SILENT_OUTPUT").as_deref(), Ok("1"));
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        // This check never creates a mixer or writes to the queue. The callback outputs only digital silence.
        let result = (|| -> Result<_> {
            let (output, _writer, rate) = Output::open()?;
            let health = output.health.clone();
            let start = Instant::now();
            let first = health.frames.load(Relaxed);
            while health.frames.load(Relaxed) < first + u64::from(rate / 10) {
                ensure!(!health.failed.load(Relaxed), "Default output device error");
                ensure!(
                    start.elapsed() < Duration::from_secs(3),
                    "Default output did not advance"
                );
                thread::sleep(Duration::from_millis(10));
            }
            drop(output);
            let frames = health.frames.load(Relaxed);
            ensure!(
                Arc::strong_count(&health) == 1,
                "Default output callback not released"
            );
            ensure!(
                !health.failed.load(Relaxed),
                "Default output failure during shutdown"
            );
            Ok((rate, frames))
        })();
        let _ = tx.send(result);
    });
    let (rate, frames) = rx
        .recv_timeout(Duration::from_secs(8))
        .expect("Default output startup or release timeout")
        .expect("Default output not verified");
    println!("Silent default output check at {rate} Hz consumed {frames} frames and released the callback");
}
