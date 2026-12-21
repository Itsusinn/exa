use super::*;
use anyhow::Context;
use exa_client::distant::{Mesher, ReadyMesh};
use exa_render_replay::{
    Checkpoint, Event, Recording, Replay, Snapshot, Source, R6_COMMIT, R6_HZ, R6_PROTOCOL, R6_VIEW,
};
use ring::digest;
use std::{
    collections::BTreeSet,
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

const MAX_METADATA: usize = 2 << 20;
pub(super) fn bounded(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take((max + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= max,
        "invalid length: {}",
        path.display()
    );
    Ok(bytes)
}

/// One immutable capture, shared between independent host cursors.
pub struct Dataset {
    replay: Replay,
    index: Index,
    messages: Vec<u8>,
}

impl Dataset {
    pub fn load(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        Self::decode(
            &bounded(&dir.join("capture.json"), MAX_METADATA)?,
            bounded(&dir.join("index.json"), MAX_METADATA)?,
            bounded(&dir.join("messages.rmp"), MAX_BYTES)?,
        )
    }
    pub(crate) fn decode(track: &[u8], metadata: Vec<u8>, messages: Vec<u8>) -> Result<Self> {
        let declared = Replay::from_json(track).map_err(anyhow::Error::msg)?;
        let dataset = Self::from_parts(metadata, messages)?;
        ensure!(
            serde_json::to_vec(declared.recording())?
                == serde_json::to_vec(dataset.replay.recording())?,
            "capture digest or replay mismatch"
        );
        Ok(dataset)
    }
    /// Collector side only. Use load() to check an existing recording and digest.
    pub fn from_parts(metadata: Vec<u8>, messages: Vec<u8>) -> Result<Self> {
        ensure!(
            metadata.len() <= MAX_METADATA && !messages.is_empty() && messages.len() <= MAX_BYTES
        );
        let index: Index = serde_json::from_slice(&metadata)?;
        ensure!(
            index.version == 1
                && index.seed == R6_SEED
                && (1..=MAX_SAMPLES).contains(&index.samples.len()),
            "unsupported capture"
        );
        let mut digest = digest::Context::new(&digest::SHA256);
        digest.update(&metadata);
        digest.update(&messages);
        let id: String = digest
            .finish()
            .as_ref()
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect();
        let first = &index.samples[0];
        let mut recording = Recording {
            version: 1,
            commit: R6_COMMIT.into(),
            protocol: R6_PROTOCOL,
            hz: R6_HZ,
            view: R6_VIEW,
            snapshot: Snapshot {
                source: Source::Capture,
                id: format!("sha256-{id}"),
                mode: GameMode::Sandbox,
                seed: index.seed,
                sim_tick: first.authority_tick,
                clock_tick: first.authority_tick,
                center: first.state.center,
            },
            camera: Vec::new(),
            events: Vec::new(),
            checkpoints: Vec::new(),
        };
        let mut previous = first;
        for (i, s) in index.samples.iter().enumerate() {
            let tick = i as u32;
            ensure!(
                s.key.tick == tick
                    && s.end >= previous.end
                    && s.end <= messages.len()
                    && s.elapsed_ms >= previous.elapsed_ms
                    && s.elapsed_ms >= index.world_created_ms
                    && s.authority_tick >= previous.authority_tick
                    && s.authority_tick >= s.state.clock_sync,
                "bad range or time at {tick}"
            );
            ensure!(
                s.explored.len() <= 4096
                    && s.explored.windows(2).all(|w| w[0] < w[1])
                    && s.explored.iter().all(|c| exa_protocol::valid_column(*c))
            );
            recording.camera.push(s.key);
            if let Some(require) = s.require {
                recording.checkpoints.push(Checkpoint { tick, require });
            }
            if s.state.session != previous.state.session {
                ensure!(s.state.session == previous.state.session + 1);
                recording.events.push(Event {
                    tick,
                    change: Change::Reconnect(s.state.center),
                });
            } else if s.state.center != previous.state.center {
                recording.events.push(Event {
                    tick,
                    change: Change::Center(s.state.center),
                });
            }
            if let Some(change) = s.edit {
                ensure!(matches!(change, Change::Edit { .. }));
                recording.events.push(Event { tick, change });
            }
            previous = s;
        }
        ensure!(
            first.state.session == 1 && previous.end == messages.len(),
            "session or trailing bytes"
        );
        let replay = Replay::new(recording).map_err(anyhow::Error::msg)?;
        Ok(Self {
            replay,
            index,
            messages,
        })
    }
    pub fn replay(&self) -> &Replay {
        &self.replay
    }
    pub fn index(&self) -> &Index {
        &self.index
    }
    /// Original MessagePack bytes for one step, including empty deltas.
    pub fn delta(&self, i: usize) -> Result<&[u8]> {
        let end = self.index.samples.get(i).context("past end")?.end;
        let start = if i == 0 {
            0
        } else {
            self.index.samples[i - 1].end
        };
        Ok(&self.messages[start..end])
    }
    pub fn cursor(&self) -> Scene<'_> {
        Scene {
            dataset: self,
            next: Some(0),
            rx: Receiver::default(),
        }
    }
}

/// Owns one Client3d. A malformed delta poisons this cursor.
pub struct Scene<'a> {
    dataset: &'a Dataset,
    next: Option<usize>,
    rx: Receiver,
}
impl Scene<'_> {
    pub fn model(&self) -> &Client3d {
        &self.rx.model
    }
    pub fn take_dirty_chunks(&mut self) -> BTreeSet<[i32; 3]> {
        std::mem::take(&mut self.rx.model.dirty_chunks)
    }
    pub fn take_distant(&mut self, mesher: &mut Mesher) -> Option<ReadyMesh> {
        mesher.take(&mut self.rx.model, self.rx.session)
    }
    /// Call once for every Frame, never for Waiting. This checks CPU inputs only.
    pub fn advance(&mut self, tick: u32) -> Result<()> {
        let i = tick as usize;
        ensure!(
            self.next == Some(i),
            "out of order or poisoned cursor at {tick}"
        );
        self.next = None;
        let s = self.dataset.index.samples.get(i).context("past end")?;
        let prior = self.model().inventory.revision;
        if let Some(Change::Edit { voxel, before, .. }) = s.edit {
            ensure!(
                self.model().terrain.get(voxel) == before
                    && self.model().distant.fine_block(voxel) == before,
                "bad before at {tick} {voxel:?}"
            );
        }
        let mut rest = self.dataset.delta(i)?;
        while !rest.is_empty() {
            let mut stream = Cursor::new(&rest[..rest.len().min(1 << 20)]);
            let msg: ServerMessage =
                rmp_serde::from_read(&mut stream).with_context(|| format!("decode at {tick}"))?;
            rest = &rest[stream.position() as usize..];
            self.rx
                .apply(msg)
                .with_context(|| format!("invalid message at {tick}"))?;
        }
        let m = self.model();
        if let Some(Change::Edit { voxel, after, .. }) = s.edit {
            ensure!(
                m.terrain.get(voxel) == after
                    && m.distant.fine_block(voxel) == after
                    && m.inventory.revision > prior,
                "bad after at {tick} {voxel:?}"
            );
        }
        ensure!(
            State::read(m, self.rx.session)? == s.state,
            "state mismatch at {tick}"
        );
        ensure!(
            m.terrain
                .columns()
                .iter()
                .all(|c| s.explored.binary_search(c).is_ok()),
            "unexplored near column at {tick}"
        );
        s.state.check(m, s.require)?;
        self.next = Some(i + 1);
        Ok(())
    }
}
