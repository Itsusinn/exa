//! One bounded worker. A cancelled job still sends one acknowledgement.
use super::{geometry, Key, ReadyMesh};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, SyncSender},
    Arc,
};

pub(super) struct Job {
    pub key: Key,
    pub serial: u64,
    pub blocks: Arc<[u8]>,
}

pub(super) struct Channels {
    pub tx: SyncSender<Job>,
    pub rx: Receiver<Option<ReadyMesh>>,
}

impl Channels {
    pub(super) fn start(cancellation: Arc<AtomicU64>) -> std::io::Result<Self> {
        let (tx, input) = mpsc::sync_channel::<Job>(1);
        let (output, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("distant-mesh".into())
            .spawn(move || {
                while let Ok(job) = input.recv() {
                    let result = build(&job, &cancellation);
                    if output.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { tx, rx })
    }
}

pub(super) fn build(job: &Job, cancellation: &AtomicU64) -> Option<ReadyMesh> {
    let (effective_stride, mesh) = geometry::generate(job.key.tile, &job.blocks, || {
        cancellation.load(Ordering::Relaxed) != job.serial
    })?;
    Some(ReadyMesh {
        key: job.key,
        effective_stride,
        mesh,
    })
}
