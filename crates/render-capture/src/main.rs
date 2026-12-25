use anyhow::{ensure, Context, Result};
use exa_client::network_client::{connect_endpoint, read_message, write_message};
use exa_protocol::*;
use exa_render_capture::*;
use exa_render_replay::{Change, Coverage, Key, Motion, Pose};
use exa_server::{
    network::{make_server_endpoint, serve_endpoint},
    voxel::VoxelWorld,
};
use std::{
    fs,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    sync::{oneshot, Mutex},
    time::{sleep, timeout},
};
use uuid::Uuid;
mod diagnostic;
mod loopback;
use diagnostic::Live;
mod verify;

struct Capture {
    live: Option<Live>,
    world: Arc<Mutex<VoxelWorld>>,
    start: Instant,
    data: Vec<u8>,
    index: Index,
    rx: Receiver,
}
struct Link {
    source: u64,
    _endpoint: quinn::Endpoint,
    connection: quinn::Connection,
    send: quinn::SendStream,
    recv: quinn::RecvStream,
}
impl Link {
    async fn login(
        source: u64,
        address: SocketAddr,
        cert: Vec<u8>,
        id: Uuid,
        live: &mut Option<Live>,
    ) -> Result<Self> {
        let (endpoint, connection) = if let Some(trace) = live {
            let start = Instant::now();
            let pair = diagnostic::connect(address, cert).await?;
            trace.span("connect", start);
            pair
        } else {
            connect_endpoint(address, cert).await?
        };
        let start = Instant::now();
        let (mut send, recv) = connection.open_bi().await?;
        write_message(
            &mut send,
            &ClientMessage::Login {
                version: PROTOCOL_VERSION,
                player_name: "Capture".into(),
                player_uuid: *id.as_bytes(),
            },
        )
        .await?;
        if let Some(trace) = live {
            trace.span("login_write", start);
        }
        Ok(Self {
            source,
            _endpoint: endpoint,
            connection,
            send,
            recv,
        })
    }
    async fn close(&self, live: &mut Option<Live>, reason: &[u8]) -> Result<()> {
        self.connection.close(0u32.into(), reason);
        if let Some(trace) = live {
            let t = Instant::now();
            timeout(Duration::from_secs(10), self._endpoint.wait_idle()).await?;
            trace.span("client_idle", t);
        }
        Ok(())
    }
}
fn eye([x, y, z]: [f32; 3], yaw: f32, pitch: f32) -> Pose {
    Pose {
        eye: [x, y + exa_simulation::EYE_HEIGHT, z],
        yaw,
        pitch,
        fov_y_deg: 72.,
    }
}
fn forest(feet: [f32; 3], slope: f32) -> Pose {
    eye(feet, 0.35f32.atan(), slope.atan2(1.0f32.hypot(0.35)))
}

impl Capture {
    async fn command(
        &mut self,
        link: &mut Link,
        delay_ms: u64,
        message: ClientMessage,
    ) -> Result<()> {
        ensure!(
            link.source == self.rx.session && self.rx.complete(),
            "inactive command connection"
        );
        if delay_ms != 0 {
            let t = Instant::now();
            sleep(Duration::from_millis(delay_ms)).await;
            if let Some(trace) = &mut self.live {
                trace.span("pace", t);
            }
        }
        let t = Instant::now();
        write_message(&mut link.send, &message).await?;
        if let Some(trace) = &mut self.live {
            trace.span("command_write", t);
        }
        Ok(())
    }

    async fn wait(
        &mut self,
        link: &mut Link,
        label: &'static str,
        limit: u64,
        done: impl Fn(&Receiver) -> bool,
    ) -> Result<()> {
        let mut report = Instant::now();
        let wait_start = report;
        timeout(Duration::from_secs(limit), async {
            while self.rx.session != link.source || !self.rx.complete() || !done(&self.rx) {
                let start = self.live.as_ref().map(|_| Instant::now());
                let msg = read_message(&mut link.recv).await?;
                if let ServerMessage::Error { text, .. } = &msg {
                    anyhow::bail!("{text}");
                }
                let kind = diagnostic::kind(&msg);
                let before = self.data.len();
                let record = start.map(|_| Instant::now());
                rmp_serde::encode::write(&mut self.data, &msg)?;
                ensure!(self.data.len() <= MAX_BYTES, "capture too large");
                let apply = start.map(|_| Instant::now());
                self.rx.apply_from(link.source, msg)?;
                if let (Some(trace), Some(start), Some(record), Some(apply)) =
                    (&mut self.live, start, record, apply)
                {
                    trace.message(
                        label,
                        kind,
                        self.data.len() - before,
                        [start, record, apply],
                    );
                }
                if report.elapsed().as_secs() >= 15 {
                    eprintln!(
                        "{label} {:.2}s {:?} {:?}",
                        self.start.elapsed().as_secs_f32(),
                        self.rx.state(),
                        self.rx.model.log.last()
                    );
                    report = Instant::now();
                }
            }
            Ok::<_, anyhow::Error>(())
        })
        .await
        .with_context(|| {
            format!(
                "timeout: {label} {:?} {:?}",
                self.rx.state(),
                self.rx.model.log
            )
        })??;
        if let Some(trace) = &mut self.live {
            trace.span(label, wait_start);
        }
        Ok(())
    }

    async fn teleport(&mut self, link: &mut Link, p: [f32; 3]) -> Result<()> {
        self.command(
            link,
            650,
            ClientMessage::Chat3d {
                text: format!("/tp {} {} {}", p[0], p[1], p[2]),
            },
        )
        .await?;
        eprintln!("tp {p:?} {:.3}s", self.start.elapsed().as_secs_f32());
        self.wait(link, "teleport", 60, |r| {
            exa_simulation::distance(r.model.body.position, p) < 0.01 && near_ready(&r.model)
        })
        .await
    }

    async fn mark(
        &mut self,
        name: &str,
        pose: Pose,
        require: Option<Coverage>,
        edit: Option<Change>,
    ) -> Result<()> {
        let check = Instant::now();
        let m = &self.rx.model;
        let state = self.rx.state()?;
        state.check(m, require)?;
        let tick = self.index.samples.len() as u32;
        ensure!(self.index.samples.len() < MAX_SAMPLES);
        let motion = if name == "flight" {
            Motion::Fly
        } else {
            Motion::Cut
        };
        let world = self.world.lock().await;
        let authority_tick = world.clock().elapsed_ticks();
        if require.is_some() {
            ensure!(
                m.terrain.blocks.iter().all(|(o, b)| world
                    .terrain
                    .blocks
                    .get(o)
                    .is_some_and(|actual| b.iter().eq(actual.iter()))),
                "near data disagrees with authority"
            );
            eprintln!(
                "{name} {:.3}s {state:?}",
                self.start.elapsed().as_secs_f32()
            );
        }
        self.index.samples.push(Sample {
            name: name.into(),
            key: Key { tick, motion, pose },
            require,
            edit,
            end: self.data.len(),
            elapsed_ms: self.start.elapsed().as_millis() as u64,
            authority_tick,
            explored: world.terrain.columns().into_iter().collect(),
            state,
        });
        if let Some(trace) = &mut self.live {
            trace.span("checkpoint", check);
        }
        Ok(())
    }
    async fn tour(&mut self, l: &mut Link, full: bool) -> Result<()> {
        self.wait(l, "welcome", 60, |r| r.model.ready).await?;
        self.command(
            l,
            650,
            ClientMessage::Chat3d {
                text: "/fly on".into(),
            },
        )
        .await?;
        self.wait(l, "fly", 20, |r| r.model.flying).await?;
        self.teleport(l, [-191.5, 53., 0.5]).await?;
        let feet = self.rx.model.body.position;
        let near = Some(Coverage::Near);
        self.mark("forest-near", forest(feet, -0.28), near, None)
            .await?;
        let gate = if full {
            self.wait(l, "forest horizon", 1500, |r| {
                let d = &r.model.distant;
                d.tiles.len() >= d.desired.len()
                    && d.desired.iter().all(|k| d.tiles.contains_key(k))
            })
            .await?;
            Some(Coverage::Full)
        } else {
            near
        };
        self.mark("forest", forest(feet, -0.28), gate, None).await?;
        let mut aerial = forest(feet, -0.035);
        aerial.eye[1] = 163.;
        self.mark("aerial", aerial, gate, None).await?;
        self.mark("takeoff", eye(feet, 0., -0.55), None, None)
            .await?;
        for seq in 1..=120 {
            self.command(
                l,
                0,
                ClientMessage::Input3d {
                    generation: 0,
                    seq,
                    input: PlayerInput {
                        strafe: -1.,
                        sprint: true,
                        pitch: -0.55,
                        ..Default::default()
                    },
                },
            )
            .await?;
            self.wait(l, "input", 10, |r| {
                r.ack == seq && column_at(r.model.body.position) == r.model.distant.center
            })
            .await?;
            self.mark(
                "flight",
                eye(self.rx.model.body.position, 0., -0.55),
                None,
                None,
            )
            .await?;
        }
        ensure!(
            self.rx.model.body.position[0] < -240.,
            "flight stopped at {:?}",
            self.rx.model.body.position
        );
        self.wait(l, "after flight", 60, |r| near_ready(&r.model))
            .await?;
        self.mark(
            "landing",
            eye(self.rx.model.body.position, 0., -0.55),
            near,
            None,
        )
        .await?;
        for (name, p, yaw, pitch) in [
            ("mountain", [192.5, 91., 0.5], 0., -0.65),
            ("cave", [328.5, 14., 327.5], 0., 0.),
            (
                "castle",
                [-370.5, 34., 201.5],
                -std::f32::consts::FRAC_PI_2,
                -0.08,
            ),
            ("gallery", [64.5, 110., 32.5], 0., -0.3),
            ("targets", [16., 108., 11.5], 0., -0.34),
        ] {
            self.teleport(l, p).await?;
            if name == "targets" {
                self.wait(l, "fine targets", 60, |r| {
                    [15, 16]
                        .iter()
                        .all(|&x| r.model.distant.fine_block([x, 108, 8]) == PLANK)
                })
                .await?;
            }
            self.mark(
                name,
                eye(self.rx.model.body.position, yaw, pitch),
                near,
                None,
            )
            .await?;
        }
        for x in [15, 16] {
            let target = [x, 108, 8];
            let feet = self.rx.model.body.position;
            let yaw = (x as f32 - 15.5).atan2(3.);
            let pitch = (-1.08f32).atan2(3.0f32.hypot(0.5));
            let m = &self.rx.model;
            ensure!(
                m.terrain.get(target) == PLANK
                    && exa_simulation::targeting::target_block(&m.terrain, feet, yaw, pitch)
                        .is_some_and(|hit| hit.position == target),
                "target {target:?}"
            );
            let self_revision = m.inventory.revision;
            self.command(
                l,
                350,
                ClientMessage::EditBlock(
                    0,
                    BlockEdit {
                        target,
                        expected: PLANK,
                        yaw,
                        pitch,
                        place: false,
                        slot: 0,
                        inventory_revision: m.inventory.revision,
                    },
                ),
            )
            .await?;
            self.wait(l, "edit", 15, |r| {
                r.model.terrain.get(target) == AIR
                    && r.model.inventory.revision > self_revision
                    && r.model.distant.fine_block(target) == AIR
            })
            .await?;
            self.mark(
                "mine",
                eye(feet, yaw, pitch),
                near,
                Some(Change::Edit {
                    voxel: target,
                    before: PLANK,
                    after: AIR,
                }),
            )
            .await?;
        }
        Ok(())
    }
}

async fn capture(full: bool, diagnose: bool) -> Result<()> {
    // Fail before creating output or starting the authority. Exclude executable
    // hashing from the measured world and transport intervals.
    Producer::current()?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target")
        .join(format!("r10-a2-{}", Uuid::new_v4()));
    fs::create_dir(&root)?;
    println!("{}", root.display());
    let start = Instant::now();
    let mut live = diagnose.then(|| Live::new(start));
    let world = target_world()?;
    let world_created_ms = start.elapsed().as_millis() as u64;
    if let Some(trace) = &mut live {
        trace.span("world", start);
    }
    let setup = Instant::now();
    let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    let monitor = diagnose.then(|| endpoint.clone());
    let address = endpoint.local_addr()?;
    let world = Arc::new(Mutex::new(world));
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve_endpoint(endpoint, world.clone(), async {
        let _ = stopped.await;
    }));
    let id = Uuid::new_v4();
    if let Some(trace) = &mut live {
        trace.span("server_setup", setup);
    }
    let mut c = Capture {
        live,
        world,
        start,
        data: Vec::new(),
        rx: Receiver::default(),
        index: Index::new(address.to_string(), world_created_ms)?,
    };
    let tour = async {
        let mut l = Link::login(1, address, cert.clone(), id, &mut c.live).await?;
        c.tour(&mut l, full).await?;
        l.close(&mut c.live, b"reconnect").await?;
        let logout = Instant::now();
        timeout(Duration::from_secs(15), async {
            while c.world.lock().await.player_count() != 0 {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await?;
        if let Some(trace) = &mut c.live {
            trace.span("logout", logout);
        }
        let mut l = Link::login(2, address, cert, id, &mut c.live).await?;
        c.wait(&mut l, "reconnect", 60, |r| {
            r.session == 2 && near_ready(&r.model)
        })
        .await?;
        ensure!([15, 16]
            .iter()
            .all(|&x| c.rx.model.terrain.get([x, 108, 8]) == AIR));
        c.mark(
            "reconnected",
            eye(c.rx.model.body.position, 0., -0.34),
            Some(Coverage::Near),
            None,
        )
        .await?;
        l.close(&mut c.live, b"done").await?;
        Ok::<_, anyhow::Error>(())
    };
    let result = if diagnose {
        timeout(Duration::from_secs(2400), tour)
            .await
            .context("tour timeout")
            .and_then(|r| r)
    } else {
        tour.await
    };
    let shutdown = Instant::now();
    let _ = stop.send(());
    if let (Some(monitor), Some(trace)) = (monitor, &mut c.live) {
        timeout(Duration::from_secs(60), server).await???;
        timeout(Duration::from_secs(10), monitor.wait_idle()).await?;
        trace.span("shutdown", shutdown);
    } else {
        server.await??;
    }
    result?;
    let write = Instant::now();
    fs::write(root.join("messages.rmp"), &c.data)?;
    let metadata = serde_json::to_vec(&c.index)?;
    fs::write(root.join("index.json"), &metadata)?;
    if let Some(trace) = &mut c.live {
        trace.span("write_messages_index", write);
    }
    let finish_start = Instant::now();
    finish(&root, metadata, c.data)?;
    if let Some(mut trace) = c.live {
        trace.span("verify_write_capture", finish_start);
        trace.save(&root)?;
    }
    Ok(())
}

fn finish(root: &std::path::Path, metadata: Vec<u8>, data: Vec<u8>) -> Result<()> {
    let dataset = Dataset::from_parts(metadata, data)?;
    let mut scene = dataset.cursor();
    for s in &dataset.index().samples {
        scene.advance(s.key.tick)?;
    }
    fs::write(
        root.join("capture.json"),
        serde_json::to_vec_pretty(dataset.replay().recording())?,
    )?;
    let id = dataset.replay().recording().snapshot.id.clone();
    drop(dataset);
    let stored = Dataset::load(root)?;
    ensure!(
        stored.replay().recording().snapshot.id == id,
        "written capture changed"
    );
    println!("{id}");
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("capture") => capture(true, false).await,
        Some("pilot") => capture(false, false).await,
        Some("diagnose") => capture(true, true).await,
        Some("loopback") => {
            loopback::run(
                PathBuf::from(std::env::args().nth(2).context("missing path")?),
                std::env::args().nth(3).context("missing snapshot.id")?,
            )
            .await
        }
        Some("verify") => verify::verify(std::path::Path::new(
            &std::env::args().nth(2).context("missing path")?,
        )),
        _ => anyhow::bail!(
            "capture | pilot | diagnose | verify <directory> | loopback <directory> <snapshot.id>"
        ),
    }
}
