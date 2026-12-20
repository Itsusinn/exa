use anyhow::{ensure, Context, Result};
use exa_client::network_client::{connect_endpoint, read_message, write_message};
use exa_protocol::*;
use exa_render_capture::*;
use exa_render_replay::{Change, Coverage, Key, Motion, Pose, R6_SEED};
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
mod verify;

struct Capture {
    world: Arc<Mutex<VoxelWorld>>,
    start: Instant,
    data: Vec<u8>,
    index: Index,
    rx: Receiver,
}
struct Link {
    _endpoint: quinn::Endpoint,
    connection: quinn::Connection,
    send: quinn::SendStream,
    recv: quinn::RecvStream,
}
impl Link {
    async fn login(address: SocketAddr, cert: Vec<u8>, id: Uuid) -> Result<Self> {
        let (endpoint, connection) = connect_endpoint(address, cert).await?;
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
        Ok(Self {
            _endpoint: endpoint,
            connection,
            send,
            recv,
        })
    }
    async fn chat(&mut self, text: String) -> Result<()> {
        sleep(Duration::from_millis(650)).await;
        write_message(&mut self.send, &ClientMessage::Chat3d { text }).await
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
    async fn wait(
        &mut self,
        link: &mut Link,
        label: &str,
        limit: u64,
        done: impl Fn(&Receiver) -> bool,
    ) -> Result<()> {
        let mut report = Instant::now();
        timeout(Duration::from_secs(limit), async {
            while !done(&self.rx) {
                let msg = read_message(&mut link.recv).await?;
                if let ServerMessage::Error { text, .. } = &msg {
                    anyhow::bail!("{text}");
                }
                rmp_serde::encode::write(&mut self.data, &msg)?;
                ensure!(self.data.len() <= MAX_BYTES, "capture too large");
                self.rx.apply(msg)?;
                if report.elapsed().as_secs() >= 15 {
                    eprintln!(
                        "{label} {:.2}s {:?} {:?}",
                        self.start.elapsed().as_secs_f32(),
                        State::read(&self.rx.model, self.rx.session),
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
                State::read(&self.rx.model, self.rx.session),
                self.rx.model.log
            )
        })?
    }

    async fn teleport(&mut self, link: &mut Link, p: [f32; 3]) -> Result<()> {
        link.chat(format!("/tp {} {} {}", p[0], p[1], p[2])).await?;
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
        let m = &self.rx.model;
        let state = State::read(m, self.rx.session)?;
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
        Ok(())
    }
    async fn tour(&mut self, l: &mut Link, full: bool) -> Result<()> {
        self.wait(l, "welcome", 60, |r| r.model.ready).await?;
        l.chat("/fly on".into()).await?;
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
            write_message(
                &mut l.send,
                &ClientMessage::Input3d {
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
            sleep(Duration::from_millis(350)).await;
            write_message(
                &mut l.send,
                &ClientMessage::EditBlock(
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

async fn capture(full: bool) -> Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target")
        .join(format!("r10-a2-{}", Uuid::new_v4()));
    fs::create_dir(&root)?;
    println!("{}", root.display());
    let start = Instant::now();
    let mut world = VoxelWorld::new(R6_SEED)?;
    ensure!(world.mode() == GameMode::Sandbox && world.clock().elapsed_ticks() == 0);
    for x in [15, 16] {
        for (y, b) in [(107, STONE), (108, PLANK)] {
            ensure!(world.terrain.get([x, y, 8]) == AIR);
            world.terrain.set([x, y, 8], b);
        }
    }
    let world_created_ms = start.elapsed().as_millis() as u64;
    let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    let address = endpoint.local_addr()?;
    let world = Arc::new(Mutex::new(world));
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(serve_endpoint(endpoint, world.clone(), async {
        let _ = stopped.await;
    }));
    let id = Uuid::new_v4();
    let mut c = Capture {
        world,
        start,
        data: Vec::new(),
        rx: Receiver::default(),
        index: Index {
            version: 1,
            seed: R6_SEED,
            address: address.to_string(),
            world_created_ms,
            samples: Vec::new(),
        },
    };
    let result = async {
        let mut l = Link::login(address, cert.clone(), id).await?;
        c.tour(&mut l, full).await?;
        l.connection.close(0u32.into(), b"reconnect");
        timeout(Duration::from_secs(15), async {
            while c.world.lock().await.player_count() != 0 {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await?;
        let mut l = Link::login(address, cert, id).await?;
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
        l.connection.close(0u32.into(), b"done");
        Ok::<_, anyhow::Error>(())
    }
    .await;
    let _ = stop.send(());
    server.await??;
    result?;
    fs::write(root.join("messages.rmp"), &c.data)?;
    let metadata = serde_json::to_vec(&c.index)?;
    fs::write(root.join("index.json"), &metadata)?;
    finish(&root, metadata, c.data)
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
    println!("{}", dataset.replay().recording().snapshot.id);
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("capture") => capture(true).await,
        Some("pilot") => capture(false).await,
        Some("verify") => verify::verify(std::path::Path::new(
            &std::env::args().nth(2).context("missing path")?,
        )),
        _ => anyhow::bail!("capture | pilot | verify <directory>"),
    }
}
