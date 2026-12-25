//! Paced authority and real preview service, with two bounded in-memory sinks.
use super::*;
use anyhow::Result;
use exa_protocol::{
    column_at, distant_plan, valid_distant_tile, DistantTileKey as Key, GameMode,
    ServerMessage as Msg, AIR, PLANK, STONE,
};
use exa_simulation::grid::Grid;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use tokio::sync::mpsc;
mod stats;

const FEET: [f32; 3] = [-191.5, 53., 0.5];
const FOREST: [i32; 2] = [-12, 0];

fn ns(d: Duration) -> u64 {
    d.as_nanos() as u64
}

pub(super) fn stamp(mut inputs: Vec<distant::Input>, enabled: bool) -> Vec<distant::Input> {
    if enabled {
        let now = Instant::now();
        for i in &mut inputs {
            i.queued = Some(now);
        }
    }
    inputs
}

pub(super) struct Trace {
    start: Instant,
    // End time, reservation + selection time, requests and remaining patch allowance.
    picks: Vec<(u64, u64, usize, usize)>,
    pub(super) stream_ns: u64,
    pub(super) apply_ns: u64,
}
impl Trace {
    pub(super) fn selected(&mut self, start: Instant, n: usize, patches: usize) {
        let end = Instant::now();
        self.picks
            .push((ns(end - self.start), ns(end - start), n, patches));
    }
}

#[derive(Serialize, Deserialize)]
struct Column {
    key: [i32; 2],
    known: bool,
    source_ns: u64,
    reduce_ns: u64,
}
#[derive(Serialize, Deserialize)]
struct Batch {
    queued: u64,
    begin: u64,
    end: u64,
    reaped: u64,
    apply_ns: u64,
    complete_ns: u64,
    columns: Vec<Column>,
}

#[derive(Default, Serialize, Deserialize)]
struct Delivery {
    live: usize,
    far: usize,
    chunks: usize,
    unloads: usize,
    tiles: usize,
    bytes: usize,
}
#[derive(Serialize, Deserialize)]
struct Tick<'a> {
    phase: &'a str,
    begin: u64,
    world_ns: u64,
    service_ns: u64,
    stream_ns: u64,
    received: u64,
    costs: distant::Costs,
    delivery: Delivery,
    cache: [usize; 4],
    jobs: usize,
    epoch: u64,
    center: [i32; 2],
    sections: usize,
    roots: usize,
    targets: usize,
}

#[derive(Default)]
struct View {
    epoch: u64,
    center: [i32; 2],
    keys: BTreeSet<Key>,
    roots: BTreeSet<Key>,
    tiles: BTreeMap<Key, (u64, Vec<u8>)>,
}
impl View {
    fn change(&mut self, epoch: u64, center: [i32; 2]) {
        assert_eq!(epoch, self.epoch + 1);
        let plan = distant_plan(center);
        self.keys = plan.nodes.into_iter().collect();
        self.roots = plan.roots.into_iter().collect();
        if center == FOREST {
            assert_eq!((self.keys.len(), self.roots.len()), (581, 81));
        }
        self.tiles.retain(|k, _| self.keys.contains(k));
        self.epoch = epoch;
        self.center = center;
    }
    fn accept(&mut self, epoch: u64, key: Key, rev: u64, blocks: Vec<u8>) {
        assert_eq!(epoch, self.epoch);
        assert!(self.keys.contains(&key) && valid_distant_tile(key, &blocks));
        if let Some((old, _)) = self.tiles.insert(key, (rev, blocks)) {
            assert!(rev > old, "duplicate or stale {key:?}: {rev} <= {old}");
        }
    }
    fn coverage(&self, world: &VoxelWorld) -> (usize, usize) {
        let mut roots = 0;
        let mut targets = 0;
        for (k, (r, _)) in &self.tiles {
            if *r == world.current_revision(*k) {
                targets += 1;
                roots += usize::from(self.roots.contains(k));
            }
        }
        (roots, targets)
    }
}

struct Sink {
    id: u32,
    live: mpsc::Receiver<Msg>,
    far: mpsc::Receiver<Msg>,
    grid: Grid,
    view: View,
    feet: Option<[f32; 3]>,
    flying: bool,
}

#[test]
fn empty_payload_content_counts_only_at_current_revision() {
    let world = VoxelWorld::new(12345).unwrap();
    let mut view = View::default();
    view.change(1, FOREST);
    let key = *view
        .roots
        .iter()
        .find(|k| world.current_revision(**k) > 0)
        .unwrap();
    let revision = world.current_revision(key);
    let air = vec![AIR; exa_protocol::distant_tile_block_count(key).unwrap()];
    view.accept(1, key, revision - 1, air.clone());
    assert_eq!(view.coverage(&world), (0, 0));
    view.accept(1, key, revision, air);
    assert_eq!(view.coverage(&world), (1, 1));
}

#[test]
#[should_panic(expected = "duplicate or stale")]
fn duplicate_delivery_cannot_complete_a_view() {
    let mut view = View::default();
    view.change(1, FOREST);
    let key = *view.roots.first().unwrap();
    for _ in 0..2 {
        view.accept(
            1,
            key,
            0,
            vec![AIR; exa_protocol::distant_tile_block_count(key).unwrap()],
        );
    }
}

impl Sink {
    fn login(world: &mut VoxelWorld) -> Result<Self> {
        let id = world.allocate_player_id();
        let (tx, live) = mpsc::channel(64);
        let (ftx, far) = mpsc::channel(distant::FAR_QUEUE_CAPACITY);
        world.register_profile(id, [10; 16], "Capture".into(), tx)?;
        world.attach_distant_sender(id, ftx)?;
        Ok(Self {
            id,
            live,
            far,
            grid: Grid::unknown(),
            view: View::default(),
            feet: None,
            flying: false,
        })
    }
    fn logout(&mut self, world: &mut VoxelWorld) {
        world.unregister_player(self.id);
        assert!(self.live.is_closed() && self.far.is_closed());
        assert!(self.live.is_empty() && self.far.is_empty());
        assert_eq!(world.player_count(), 0);
    }
    fn drain(&mut self, world: &VoxelWorld) -> Delivery {
        let mut d = Delivery {
            live: self.live.len(),
            far: self.far.len(),
            ..Default::default()
        };
        while let Ok(m) = self.live.try_recv() {
            match m {
                Msg::Chunk3d { origin, blocks } => {
                    assert!(self.grid.apply_chunk(origin, &blocks));
                    assert_eq!(blocks, world.terrain.chunk(origin));
                    d.chunks += 1;
                }
                Msg::UnloadColumn { column } => {
                    assert!(self.grid.has_column(column));
                    self.grid.unload_column(column);
                    d.unloads += 1;
                }
                Msg::World3d(frame) => {
                    assert!(frame.frontier.private.is_none());
                    self.feet = Some(frame.snapshot.body.position);
                    self.flying = frame.snapshot.flying;
                }
                Msg::ClockSync {
                    mode: GameMode::Sandbox,
                    ..
                }
                | Msg::EquipmentState { .. } => {}
                _ => panic!("unexpected live message {m:?}"),
            }
        }
        while let Ok(m) = self.far.try_recv() {
            match m {
                Msg::DistantView { epoch, center } => self.view.change(epoch, center),
                Msg::DistantTile {
                    epoch,
                    key,
                    revision,
                    blocks,
                } => {
                    d.tiles += 1;
                    d.bytes += blocks.len();
                    assert_eq!(revision, world.current_revision(key));
                    self.view.accept(epoch, key, revision, blocks);
                }
                _ => panic!("unexpected preview message {m:?}"),
            }
        }
        assert!(d.chunks <= 8 && d.unloads <= 8 && d.far <= 2 && d.bytes <= 65536);
        assert!(self.grid.blocks.len() <= 392);
        d
    }

    fn near(&self) -> bool {
        self.feet == Some(FEET)
            && self.view.center == FOREST
            && self.grid.blocks.len() == 392
            && (-3..=3).all(|x| (-3..=3).all(|z| self.grid.has_column([x - 12, z])))
    }
}

struct Run {
    start: Instant,
    clock: tokio::time::Interval,
    world: VoxelWorld,
    service: Service,
    ticks: Vec<Tick<'static>>,
    batches: Vec<Batch>,
}
impl Run {
    async fn step(&mut self, sink: &mut Sink, phase: &'static str) {
        loop {
            assert!(self.service.jobs.len() <= WORKERS);
            assert_eq!(self.service.jobs.len(), self.service.columns.len());
            tokio::select! {
                _ = self.clock.tick() => {
                    let begin = Instant::now();
                    self.world.tick();
                    let middle = Instant::now();
                    self.service.tick(&mut self.world);
                    let sent = Instant::now();
                    let delivery = sink.drain(&self.world);
                    let received = ns(self.start.elapsed());
                    let (roots, targets) = sink.view.coverage(&self.world);
                    self.ticks.push(Tick {
                        phase,
                        begin: ns(begin - self.start),
                        world_ns: ns(middle - begin),
                        service_ns: ns(sent - middle),
                        stream_ns: self.service.trace.as_ref().unwrap().stream_ns,
                        received,
                        costs: self.world.take_costs(),
                        delivery,
                        cache: self.world.distant_occupancy(),
                        jobs: self.service.jobs.len(),
                        epoch: sink.view.epoch,
                        center: sink.view.center,
                        sections: sink.grid.blocks.len(),
                        roots,
                        targets,
                    });
                    tokio::task::yield_now().await;
                    return;
                }
                Some(outputs) = self.service.next(), if self.service.running() => {
                    let reaped = ns(self.start.elapsed());
                    assert!(!outputs.is_empty() && outputs.len() <= distant::BATCH_COLUMNS);
                    let first = outputs[0].sample.as_ref().unwrap();
                    let queued = ns(first.queued - self.start);
                    let begin = ns(first.start - self.start);
                    let end = ns(outputs.last().unwrap().sample.as_ref().unwrap().end - self.start);
                    let columns = outputs.iter().map(|o| {
                        let s = o.sample.as_ref().unwrap();
                        assert_eq!(first.queued, s.queued);
                        Column {
                            key: s.column,
                            known: s.known,
                            source_ns: ns(s.reduced - s.start),
                            reduce_ns: ns(s.end - s.reduced),
                        }
                    }).collect();
                    let t = Instant::now();
                    self.service.complete(&mut self.world, outputs);
                    let complete_ns = ns(t.elapsed());
                    self.batches.push(Batch {
                        queued, begin, end, reaped, columns, complete_ns,
                        apply_ns: self.service.trace.as_ref().unwrap().apply_ns,
                    });
                    tokio::task::yield_now().await;
                }
            }
        }
    }
}

#[path = "../../../../../tests/support/r10_input.rs"]
mod r10_input;

fn read_forest(mut bytes: &[u8], mut reader: r10_input::Reader) -> Result<(Grid, View)> {
    let mut grid = Grid::unknown();
    let mut view = View::default();
    while !bytes.is_empty() {
        let r10_input::Record::Common(msg) = reader.take(&mut bytes)? else {
            continue;
        };
        match *msg {
            Msg::Chunk3d { origin, blocks } => assert!(grid.apply_chunk(origin, &blocks)),
            Msg::UnloadColumn { column } => grid.unload_column(column),
            Msg::DistantView { center, epoch } => view.change(epoch, center),
            Msg::DistantTile {
                epoch,
                key,
                revision,
                blocks,
            } => view.accept(epoch, key, revision, blocks),
            _ => {}
        }
    }
    reader.finish_sample()?;
    anyhow::ensure!(reader.session == 1, "unexpected reconnect before forest");
    Ok((grid, view))
}

#[test]
fn forest_prefix_reads_r6_login() -> Result<()> {
    let mut bytes = r10_input::login(1);
    bytes.extend_from_slice(r10_input::WORLD35);
    rmp_serde::encode::write(
        &mut bytes,
        &Msg::Chunk3d {
            origin: [0; 3],
            blocks: vec![STONE; 4096],
        },
    )?;
    rmp_serde::encode::write(
        &mut bytes,
        &Msg::DistantView {
            epoch: 1,
            center: FOREST,
        },
    )?;
    let key = *distant_plan(FOREST).roots.first().unwrap();
    let blocks = vec![AIR; exa_protocol::distant_tile_block_count(key).unwrap()];
    rmp_serde::encode::write(
        &mut bytes,
        &Msg::DistantTile {
            epoch: 1,
            key,
            revision: 3,
            blocks: blocks.clone(),
        },
    )?;
    let end = bytes.len();
    bytes.extend_from_slice(&r10_input::login(2));
    let (grid, view) = read_forest(&bytes[..end], r10_input::Reader::fixture())?;
    assert_eq!(grid.get([0; 3]), STONE);
    assert_eq!(view.tiles.get(&key), Some(&(3, blocks)));
    assert_eq!((view.epoch, view.center), (1, FOREST));
    assert!(read_forest(&bytes[..end - 1], r10_input::Reader::fixture()).is_err());
    assert!(read_forest(&bytes, r10_input::Reader::fixture()).is_err());
    Ok(())
}

// Run after shutdown so decoding the optional local reference cannot warm the world.
fn compare_a2(sink: &Sink, explored: &BTreeSet<[i32; 2]>) -> Result<serde_json::Value> {
    let Some(dir) = std::env::var_os("EXA_R10_A2") else {
        return Ok(serde_json::Value::Null);
    };
    let dir = Path::new(&dir);
    let read = |name: &str, expected: &str| -> Result<serde_json::Value> {
        let bytes = fs::read(dir.join(name))?;
        r10_input::verify(&bytes, expected)?;
        Ok(serde_json::from_slice(&bytes)?)
    };
    assert_eq!(
        read(
            "capture.json",
            "8300b438abd9e705a42efd3dbd22c0b92a9356cd00d28fa1f54404c8752dc54a"
        )?["snapshot"]["id"],
        "sha256-257151665aa5d3076c70516f3b1a0d3074a8d52c2e56748961676517e8d9c0a8"
    );
    let sample = &read(
        "index.json",
        "b9747cd227a99c1d5160e76d0d2f8600ad2a0d221d9871ebb9d3dfe6fd3cbd05",
    )?["samples"][1];
    assert_eq!(sample["name"], "forest");
    let original: BTreeSet<[i32; 2]> = serde_json::from_value(sample["explored"].clone())?;
    let end = sample["end"].as_u64().unwrap();
    let data = fs::read(dir.join("messages.rmp"))?;
    let reader = r10_input::Reader::open(&data, None, None)?;
    let prefix = data
        .get(..usize::try_from(end)?)
        .ok_or_else(|| anyhow::anyhow!("invalid forest boundary"))?;
    let (grid, view) = read_forest(prefix, reader)?;
    assert_eq!(
        (view.center, view.epoch, view.tiles.len()),
        (FOREST, 2, 581)
    );
    assert!(grid == sink.grid);
    let mut different = Vec::new();
    for (k, (rev, blocks)) in &view.tiles {
        let (r, b) = &sink.view.tiles[k];
        assert!(b == blocks, "A2 data mismatch {k:?}");
        if rev != r {
            different.push((k, *rev, *r));
        }
    }
    Ok(
        serde_json::json!({"sections":grid.blocks.len(),"tiles":view.tiles.len(),
        "a2_only":original.difference(explored).collect::<Vec<_>>(),
        "run_only":explored.difference(&original).collect::<Vec<_>>(),
        "revision_differences":different}),
    )
}

fn write(path: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let file = fs::File::create_new(path.join(name))?;
    let mut out = std::io::BufWriter::new(file);
    serde_json::to_writer(&mut out, value)?;
    std::io::Write::flush(&mut out)?;
    Ok(())
}

#[tokio::test]
#[ignore = "paced R6 server CPU sample, up to 25 min"]
async fn forest() -> Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("r10-d2c1-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&path)?;
    println!("R10_CPU={}", path.display());
    tokio::time::timeout(Duration::from_secs(1500), measure(&path))
        .await
        .expect("R10 forest timed out after 1500s")
}

async fn measure(path: &Path) -> Result<()> {
    let start = Instant::now();
    let mut world = VoxelWorld::new(12345)?;
    let created = ns(start.elapsed());
    assert_eq!(world.mode(), GameMode::Sandbox);
    assert_eq!(world.clock().elapsed_ticks(), 0);
    for x in [15, 16] {
        for (y, b) in [(107, STONE), (108, PLANK)] {
            assert_eq!(world.terrain.get([x, y, 8]), AIR);
            world.terrain.set([x, y, 8], b);
        }
    }
    let initial = world.terrain.columns();
    assert_eq!(world.distant_occupancy(), [0; 4]);
    world.take_costs();
    let login = ns(start.elapsed());
    let mut cold = Sink::login(&mut world)?;
    let registered = ns(start.elapsed());
    let mut service = Service::default();
    service.trace.replace(Trace {
        start,
        picks: Vec::new(),
        stream_ns: 0,
        apply_ns: 0,
    });
    let mut clock = tokio::time::interval(Duration::from_secs_f32(exa_simulation::DT));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut run = Run {
        start,
        clock,
        world,
        service,
        ticks: Vec::new(),
        batches: Vec::new(),
    };
    for i in 0..38 {
        if i == 20 {
            run.world.chat(cold.id, "/fly on".into())?;
        }
        run.step(&mut cold, "spawn").await;
    }
    assert!(cold.flying && cold.view.epoch == 1 && cold.grid.blocks.len() >= 8);
    let spawn = cold.view.center;
    assert_eq!(column_at(cold.feet.unwrap()), spawn);
    let tp = ns(start.elapsed());
    run.world.chat(cold.id, "/tp -191.5 53 0.5".into())?;
    let mut near = None;
    let mut frozen = None;
    loop {
        run.step(&mut cold, "cold").await;
        let t = run.ticks.last().unwrap();
        assert!(cold.flying);
        if cold.view.center == FOREST {
            assert_eq!(cold.view.epoch, 2);
        }
        if near.is_none() && cold.near() {
            near = Some(t.received);
            frozen = Some(run.world.terrain.clone());
        }
        if t.center == FOREST && t.targets == 581 && t.roots == 81 && cold.near() {
            break;
        }
        assert!(
            t.received - tp < 1_400_000_000_000,
            "stalled cold view {:?} epoch {} sections {} roots {} targets {}",
            t.center,
            t.epoch,
            t.sections,
            t.roots,
            t.targets
        );
    }
    let full = run.ticks.last().unwrap().received;
    let batches = run.batches.len();
    assert!(!run.service.running() && run.world.cold_preview_count() > 0);
    for _ in 0..360 {
        run.step(&mut cold, "hold").await;
        let t = run.ticks.last().unwrap();
        assert_eq!(
            (t.delivery.far, t.delivery.chunks, t.roots, t.targets),
            (0, 0, 81, 581)
        );
        assert!(cold.near());
    }
    let hold_end = run.ticks.last().unwrap().received;
    cold.logout(&mut run.world);
    let relogin = ns(start.elapsed());
    let mut hot = Sink::login(&mut run.world)?;
    let restored = ns(start.elapsed());
    run.world.chat(hot.id, "/fly on".into())?;
    loop {
        run.step(&mut hot, "hot").await;
        let t = run.ticks.last().unwrap();
        assert_eq!((t.center, t.epoch), (FOREST, 1));
        if t.targets == 581 && t.roots == 81 && hot.near() {
            break;
        }
        assert!(
            t.received - relogin < 30_000_000_000,
            "hot view stalled at {} targets, feet {:?}",
            t.targets,
            hot.feet
        );
    }
    let hot_full = run.ticks.last().unwrap().received;
    assert!(hot.flying && hot.grid == cold.grid && hot.view.tiles == cold.view.tiles);
    assert_eq!(run.batches.len(), batches);
    assert!(run.world.terrain == frozen.unwrap());
    let explored = run.world.terrain.columns();
    let mut allowed = initial.clone();
    for [x, z] in [spawn, FOREST] {
        for dx in -3..=3 {
            for dz in -3..=3 {
                allowed.insert([x + dx, z + dz]);
            }
        }
    }
    assert!(explored.is_subset(&allowed));
    let shutdown = ns(start.elapsed());
    hot.logout(&mut run.world);
    run.service.shutdown().await;
    assert!(!run.service.running() && run.service.columns.is_empty());
    drop(run.world);
    let stopped = ns(start.elapsed());
    let picks = &run.service.trace.as_ref().unwrap().picks;
    write(path, "ticks.json", &run.ticks)?;
    write(path, "batches.json", &run.batches)?;
    write(path, "picks.json", picks)?;
    assert_eq!(
        picks.iter().map(|p| p.2).sum::<usize>(),
        run.batches.iter().map(|b| b.columns.len()).sum::<usize>()
    );
    let a2 = compare_a2(&cold, &explored)?;
    let summary = serde_json::json!({"pid":std::process::id(),"debug_assertions":cfg!(debug_assertions),
        "created":created,"login":login,"registered":registered,"spawn":spawn,"tp":tp,"near":near,
        "full":full,"hold_end":hold_end,"relogin":relogin,"restored":restored,"hot_full":hot_full,
        "shutdown":shutdown,"stopped":stopped,"initial":initial,"explored":explored,"a2":a2,
        "batches":batches,"ticks":run.ticks.len(),
        "empty_tiles":hot.view.tiles.values().filter(|(_,b)|b.iter().all(|&v|v==AIR)).count()});
    write(path, "summary.json", &summary)?;
    println!("R10_CPU_PASS {summary}");
    Ok(())
}
