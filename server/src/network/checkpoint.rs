//! A single ordered writer. Requests during a write coalesce into one
//! follow-up. Only snapshot capture touches the authority.
use crate::voxel::VoxelWorld;
use anyhow::Result;
use tokio::task::JoinSet;
use tracing::error;

#[derive(Default)]
pub(super) enum Checkpoints {
    #[default]
    Idle,
    Requested,
    Writing(JoinSet<Result<()>>),
    WritingWithQueuedRequest(JoinSet<Result<()>>),
}

impl Checkpoints {
    pub(super) fn request(&mut self) {
        *self = match std::mem::take(self) {
            Self::Idle | Self::Requested => Self::Requested,
            Self::Writing(writer) | Self::WritingWithQueuedRequest(writer) => {
                Self::WritingWithQueuedRequest(writer)
            }
        };
    }

    pub(super) fn ready(&self) -> bool {
        matches!(self, Self::Requested)
    }

    pub(super) fn start(&mut self, world: &VoxelWorld) {
        if !self.ready() {
            return;
        }
        *self = Self::Idle;
        match world.checkpoint_snapshot() {
            Ok(Some(snapshot)) => {
                let mut writer = JoinSet::new();
                writer.spawn_blocking(move || snapshot.write());
                *self = Self::Writing(writer);
            }
            Ok(None) => {}
            Err(error) => error!(%error, "world snapshot failed; previous save preserved"),
        }
    }

    fn writer(&mut self) -> Option<&mut JoinSet<Result<()>>> {
        match self {
            Self::Writing(writer) | Self::WritingWithQueuedRequest(writer) => Some(writer),
            _ => None,
        }
    }

    fn completed(&mut self, outcome: Result<Result<()>, tokio::task::JoinError>) {
        Self::report(outcome);
        *self = if matches!(self, Self::WritingWithQueuedRequest(_)) {
            Self::Requested
        } else {
            Self::Idle
        };
    }

    fn report(outcome: Result<Result<()>, tokio::task::JoinError>) {
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(error)) => error!(%error, "world checkpoint failed; previous save preserved"),
            Err(error) => error!(%error, "world checkpoint worker failed"),
        }
    }

    pub(super) async fn finish(&mut self) {
        if let Some(writer) = self.writer() {
            if let Some(outcome) = writer.join_next().await {
                self.completed(outcome);
            }
        }
    }

    pub(super) fn reap(&mut self) {
        if let Some(outcome) = self.writer().and_then(JoinSet::try_join_next) {
            self.completed(outcome);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn delayed_disk_coalesces_requests_and_preserves_latest_snapshot() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/checkpoint");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let path = dir.path().join("world3d.bin");
        let mut world = VoxelWorld::new(12345).unwrap();
        world.set_save_path(path.clone());
        let mut saves = Checkpoints::Writing(JoinSet::new());
        let (resume, paused) = tokio::sync::oneshot::channel();
        saves.writer().unwrap().spawn(async move {
            paused.await?;
            Ok(())
        });
        for _ in 0..100 {
            saves.request();
            saves.start(&world);
            world.tick();
        }
        assert_eq!(saves.writer().unwrap().len(), 1);
        assert!(!path.exists());
        resume.send(()).unwrap();
        saves.finish().await;
        assert!(saves.ready());
        saves.start(&world);
        let p = *world.terrain.blocks.keys().next().unwrap();
        let original = world.terrain.get(p);
        let changed = if original == exa_protocol::STONE {
            exa_protocol::AIR
        } else {
            exa_protocol::STONE
        };
        world.terrain.set(p, changed);
        saves.finish().await;
        assert_eq!(VoxelWorld::load(&path).unwrap().terrain.get(p), original);
        saves.request();
        saves.start(&world);
        saves.finish().await;
        assert_eq!(VoxelWorld::load(&path).unwrap().terrain.get(p), changed);
    }
}
