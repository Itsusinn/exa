//! A single ordered writer. While it runs, requests coalesce into one flag,
//! never a backlog of stale worlds. Only snapshot capture touches the authority.
use crate::voxel::VoxelWorld;
use anyhow::Result;
use tokio::task::JoinSet;
use tracing::error;

#[derive(Default)]
pub(super) struct Checkpoints {
    writer: JoinSet<Result<()>>,
    requested: bool,
}

impl Checkpoints {
    pub(super) fn request(&mut self) {
        self.requested = true;
    }

    pub(super) fn ready(&self) -> bool {
        self.requested && self.writer.is_empty()
    }

    pub(super) fn start(&mut self, world: &VoxelWorld) {
        if !self.ready() {
            return;
        }
        self.requested = false;
        match world.checkpoint_snapshot() {
            Ok(Some(snapshot)) => {
                self.writer.spawn_blocking(move || snapshot.write());
            }
            Ok(None) => {}
            Err(error) => error!(%error, "world snapshot failed; previous save preserved"),
        }
    }

    fn report(outcome: Result<Result<()>, tokio::task::JoinError>) {
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(error)) => error!(%error, "world checkpoint failed; previous save preserved"),
            Err(error) => error!(%error, "world checkpoint worker failed"),
        }
    }

    pub(super) async fn finish(&mut self) {
        if let Some(outcome) = self.writer.join_next().await {
            Self::report(outcome);
        }
    }

    pub(super) fn reap(&mut self) {
        if let Some(outcome) = self.writer.try_join_next() {
            Self::report(outcome);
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
        let mut saves = Checkpoints::default();
        let (resume, paused) = tokio::sync::oneshot::channel();
        saves.writer.spawn(async move {
            paused.await?;
            Ok(())
        });
        for _ in 0..100 {
            saves.request();
            saves.start(&world);
            world.tick();
        }
        assert_eq!(saves.writer.len(), 1);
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
