use super::*;
use anyhow::Context;
use exa_client::distant::{Mesher, ReadyMesh};
use exa_render_replay::{
    Checkpoint, Event, Recording, Replay, Snapshot, Source, R6_COMMIT, R6_HZ, R6_PROTOCOL, R6_VIEW,
    V2_PROTOCOL, V3_PROTOCOL,
};
use ring::digest;
use std::{collections::BTreeSet, fs::File, io::Read, path::Path, sync::OnceLock};

pub(super) fn hex(hash: digest::Digest) -> String {
    hash.as_ref().iter().map(|x| format!("{x:02x}")).collect()
}

fn executable_digest() -> Result<String> {
    let mut file = File::open(std::env::current_exe()?)?;
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut buf = [0; 16384];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(hex(hash.finish()));
        }
        hash.update(&buf[..n]);
    }
}

impl Producer {
    /// Capture and authority run in this same executable. Never infer its
    /// identity from the checkout in which an old binary happens to run.
    pub fn current() -> Result<Self> {
        let protocol = exa_protocol::PROTOCOL_VERSION;
        ensure!(
            protocol == V3_PROTOCOL,
            "unreviewed capture layout for protocol {protocol}"
        );
        static HASH: OnceLock<String> = OnceLock::new();
        if HASH.get().is_none() {
            let _ = HASH.set(executable_digest().context("hash collector executable")?);
        }
        Ok(Self {
            protocol,
            collector_sha256: HASH.get().context("missing collector digest")?.clone(),
        })
    }
}

impl Index {
    pub fn new(address: String, world_created_ms: u64) -> Result<Self> {
        Ok(Self {
            version: 3,
            producer: Some(Producer::current()?),
            seed: R6_SEED,
            address,
            world_created_ms,
            samples: Vec::new(),
        })
    }
}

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
        let dataset = Self::reconstruct(metadata, messages, None)?;
        ensure!(
            serde_json::to_vec(declared.recording())?
                == serde_json::to_vec(dataset.replay.recording())?,
            "capture digest or replay mismatch"
        );
        Ok(dataset)
    }
    /// Collector side only. Use load() to check an existing recording and digest.
    pub fn from_parts(metadata: Vec<u8>, messages: Vec<u8>) -> Result<Self> {
        Self::reconstruct(metadata, messages, Some(Producer::current()?))
    }

    // Offline reads bind to a checked capture.json instead of the local executable.
    fn reconstruct(metadata: Vec<u8>, messages: Vec<u8>, writer: Option<Producer>) -> Result<Self> {
        ensure!(
            metadata.len() <= MAX_METADATA && !messages.is_empty() && messages.len() <= MAX_BYTES
        );
        let index: Index = serde_json::from_slice(&metadata)?;
        ensure!(
            index.seed == R6_SEED && (1..=MAX_SAMPLES).contains(&index.samples.len()),
            "unsupported capture"
        );
        if let Some(expected) = writer {
            ensure!(
                index.version == 3 && index.producer.as_ref() == Some(&expected),
                "wrong collector identity"
            );
        }
        let (protocol, commit, collector_sha256) = match (index.version, &index.producer) {
            (1, None) => (R6_PROTOCOL, Some(R6_COMMIT.into()), None),
            (version, Some(p))
                if matches!((version, p.protocol), (2, V2_PROTOCOL) | (3, V3_PROTOCOL)) =>
            {
                (p.protocol, None, Some(p.collector_sha256.clone()))
            }
            _ => anyhow::bail!("unsupported capture index or producer"),
        };
        let mut digest = digest::Context::new(&digest::SHA256);
        digest.update(&metadata);
        digest.update(&messages);
        let id = hex(digest.finish());
        let first = &index.samples[0];
        let mut recording = Recording {
            version: index.version,
            commit,
            collector_sha256,
            protocol,
            hz: R6_HZ,
            view: R6_VIEW,
            snapshot: Snapshot {
                source: Source::Capture,
                id: format!("sha256-{id}"),
                mode: GameMode::Sandbox,
                seed: index.seed,
                // Legacy tracks used the server calendar at sample time for both.
                sim_tick: first.state.frame.map_or(first.authority_tick, |f| f.tick),
                clock_tick: if index.version == 3 {
                    first.state.clock_sync
                } else {
                    first.authority_tick
                },
                center: first.state.center,
            },
            camera: Vec::new(),
            events: Vec::new(),
            checkpoints: Vec::new(),
        };
        let mut previous = first;
        for (i, s) in index.samples.iter().enumerate() {
            let tick = i as u32;
            match (index.version, s.state.frame) {
                (1 | 2, None) => {}
                (3, Some(frame)) if frame.tick > 0 && frame.tick >= s.state.clock_sync => {}
                _ => anyhow::bail!("bad sample frame at {tick}"),
            }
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
                ensure!(previous.state.session == 1 && s.state.session == 2);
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
    /// Exact v1 login table for the current session. v2 and v3 use the
    /// production registry on Client3d, which requires vehicle definitions.
    pub fn r6_items(&self) -> Option<&[exa_protocol::ItemDefinition]> {
        self.rx.r6_items.as_deref()
    }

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
            let msg = RecordedMessage::take(self.dataset.index.version, &mut rest)
                .with_context(|| format!("decode at {tick}"))?;
            msg.apply_at(s.state.session, &mut self.rx)
                .with_context(|| format!("invalid message at {tick}"))?;
            ensure!(
                self.rx.session == s.state.session,
                "session boundary at {tick}"
            );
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
        ensure!(self.rx.state()? == s.state, "state mismatch at {tick}");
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
