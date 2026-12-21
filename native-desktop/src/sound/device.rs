//! Windows 默认共享输出。设备查询、错误报告和释放都在回调外。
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

/// 同时最多一个设备线程。CPAL 在销毁流时会等待其回调线程，主循环不执行这项等待。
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
                        ensure!(output.healthy(), "默认音频输出中断或回调停滞");
                    }
                    Ok(())
                };
                // 包括设备释放在内的上一次尝试结束后，才允许重新打开。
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
            Err(TryRecvError::Disconnected) => bail!("音频线程已停止"),
            Err(TryRecvError::Empty) => {
                if self.deadline.is_some_and(|t| Instant::now() >= t) {
                    self.deadline = None;
                    eprintln!("仍在等待默认音频输出，游戏继续静音");
                }
                Ok(None)
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop.try_send(());
        // 只给正常关停留出有限时间，驱动卡住也不会拖住保存或退出。
        if let Err(RecvTimeoutError::Timeout) =
            self.stopped.recv_timeout(Duration::from_millis(200))
        {
            eprintln!("音频设备仍在后台释放，停止等待");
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
            .context("未找到默认输出设备")?;
        let format = device.default_output_config()?;
        let config = format.config();
        #[cfg(test)]
        println!(
            "WASAPI 默认共享输出 {config:?}，采样格式 {}",
            format.sample_format()
        );
        let rate = config.sample_rate;
        ensure!(
            (8_000..=384_000).contains(&rate) && (1..=32).contains(&config.channels),
            "不支持的默认输出配置 {config:?}"
        );
        let (writer, reader) = queue::channel(super::ahead(rate));
        let health = Arc::new(Health::default());
        let stream = match format.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, reader, &health),
            SampleFormat::I16 => build::<i16>(&device, &config, reader, &health),
            SampleFormat::I32 => build::<i32>(&device, &config, reader, &health),
            SampleFormat::I64 => build::<i64>(&device, &config, reader, &health),
            SampleFormat::U8 => build::<u8>(&device, &config, reader, &health),
            other => bail!("不支持的默认输出格式 {other}"),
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
    use super::{Mode, Sound};
    let (tx, ready) = mpsc::sync_channel(2);
    let (stop, quit) = mpsc::sync_channel(1);
    let (done, stopped) = mpsc::sync_channel(1);
    let mut sound = Sound::new(Mode::Virtual);
    sound.device = Some(Session {
        ready,
        stop,
        stopped,
        deadline: None,
    });
    let (writer, mut reader) = queue::channel(8);
    let mut playback = Playback::new(writer, None, 48_000).unwrap();
    playback.writer.push(&[[0.5; 2]; 8]);
    tx.send(Ok(playback)).unwrap();
    sound.recover();
    assert!(sound.playback.is_some());
    tx.send(Err(anyhow::anyhow!("模拟设备失效"))).unwrap();
    done.send(()).unwrap();
    sound.recover();
    quit.try_recv().unwrap();
    assert!(sound.device.is_none());
    let mut pcm = [1.; 16];
    reader.render(&mut pcm, 2, |v| v);
    assert_eq!(pcm, [0.; 16]);
    let retry = sound.retry;
    for _ in 0..120 {
        sound.recover();
        assert_eq!(sound.retry, retry);
        assert!(sound.playback.is_none());
    }
    sound.retry = Instant::now();
    sound.recover();
    assert!(sound.playback.unwrap().memory.is_some());
}

#[cfg(test)]
#[test]
#[ignore = "需显式允许默认设备全零输出，仅检验回调推进和关停"]
fn silent_default_output() {
    assert_eq!(std::env::var("EXA_TEST_SILENT_OUTPUT").as_deref(), Ok("1"));
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        // 整个专项不创建混音器，不写队列。回调只可能输出数字静音。
        let result = (|| -> Result<_> {
            let (output, _writer, rate) = Output::open()?;
            let health = output.health.clone();
            let start = Instant::now();
            let first = health.frames.load(Relaxed);
            while health.frames.load(Relaxed) < first + u64::from(rate / 10) {
                ensure!(!health.failed.load(Relaxed), "默认输出设备故障");
                ensure!(start.elapsed() < Duration::from_secs(3), "默认输出未推进");
                thread::sleep(Duration::from_millis(10));
            }
            drop(output);
            let frames = health.frames.load(Relaxed);
            ensure!(Arc::strong_count(&health) == 1, "默认输出回调尚未释放");
            ensure!(!health.failed.load(Relaxed), "默认输出停止时故障");
            Ok((rate, frames))
        })();
        let _ = tx.send(result);
    });
    let (rate, frames) = rx
        .recv_timeout(Duration::from_secs(8))
        .expect("默认输出启动或释放超时")
        .expect("默认输出未验证");
    println!("默认输出全零专项 {rate} Hz，已消费 {frames} 帧并释放回调");
}
