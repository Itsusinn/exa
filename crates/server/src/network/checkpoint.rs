//! A single ordered writer. Requests during a write coalesce into one
//! follow-up. Only snapshot capture touches the authority.
use crate::voxel::VoxelWorld;
use anyhow::Result;
use tokio::task::JoinSet;
use tracing::error;

mod state;
pub(super) type Checkpoints = state::State<JoinSet<Result<()>>>;

impl Checkpoints {
    /* Keep snapshot capture and Tokio task creation outside the state machine.
     * Origin Rust: pub(super) fn start(&mut self, world: &VoxelWorld) {
     *         if !self.ready() {
     *             return;
     *         }
     *         *self = Self::Idle;
     *         match world.checkpoint_snapshot() {
     *             Ok(Some(snapshot)) => {
     *                 let mut writer = JoinSet::new();
     *                 writer.spawn_blocking(move || snapshot.write());
     *                 *self = Self::Writing(writer);
     *             }
     *             Ok(None) => {}
     *             Err(error) => error!(%error, "world snapshot failed; previous save preserved"),
     *         }
     *     }
     */
    pub(super) fn start(&mut self, world: &VoxelWorld) {
        self.start_with(|| match world.checkpoint_snapshot() {
            Ok(Some(snapshot)) => {
                let mut writer = JoinSet::new();
                writer.spawn_blocking(move || snapshot.write());
                Some(writer)
            }
            Ok(None) => None,
            Err(error) => {
                error!(%error, "world snapshot failed; previous save preserved");
                None
            }
        });
    }

    fn completed(&mut self, outcome: Result<Result<()>, tokio::task::JoinError>) {
        Self::report(outcome);
        self.complete();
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

    /* Exercise the native boundary of the verified transition.
     * Origin Rust: <none; new executable code>
     */
    #[tokio::test]
    async fn failed_or_aborted_writer_keeps_one_request_and_no_path_consumes_it() {
        let world = VoxelWorld::new(12345).unwrap();
        assert!(world.checkpoint_snapshot().unwrap().is_none());
        for abort in [false, true] {
            let mut saves = Checkpoints::default();
            saves.request();
            saves.start_with(|| {
                let mut writer = JoinSet::new();
                if abort {
                    writer.spawn(std::future::pending()).abort();
                } else {
                    writer.spawn(async { Err(anyhow::anyhow!("simulated write failure")) });
                }
                Some(writer)
            });
            for _ in 0..100 {
                saves.request();
                saves.start_with(|| unreachable!("writer still owned"));
            }
            saves.finish().await;
            assert!(saves.ready());
            saves.start(&world);
            assert!(matches!(saves, Checkpoints::Idle));
            saves.start_with(|| unreachable!("request already consumed"));
        }
    }

    #[tokio::test]
    async fn delayed_disk_coalesces_requests_and_preserves_latest_snapshot() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/checkpoint");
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
