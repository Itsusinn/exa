//! Two independent multiplayer controllers share an ephemeral loopback authority.
use super::*;
use exa_client::local_server::{LocalEvent, LocalServer};
use exa_protocol::{InventoryEntry, PlayerInput, PlayerInventory};
use std::io::Write;

const MIXED: Scenario = Scenario { mixed: true };
const NAMES: [&str; 2] = ["alice", "bob"];
const LIMIT: usize = ITEM_STACK_LIMIT as usize;

struct Client {
    game: Controller,
    ground: Ground,
    source: Option<u64>,
    identity: PathBuf,
    original: Vec<u8>,
    bag: PlayerInventory,
    patches: usize,
    combined: usize,
    times: Vec<Duration>,
}

fn award(bag: &mut PlayerInventory, key: &str) -> Result<()> {
    let stack = bag
        .slots
        .iter_mut()
        .find(|s| s.as_ref().is_none_or(|i| i.item_id == key))
        .context("No space")?;
    let item = stack.get_or_insert_with(|| InventoryEntry {
        item_id: key.into(),
        quantity: 0,
        instance: None,
    });
    item.quantity += 1;
    bag.revision += 1;
    Ok(())
}

impl Client {
    fn open(dir: &Path, name: &str) -> Result<Self> {
        let root = dir.join(name);
        fs::create_dir(&root)?;
        let start = Startup::resolve(["--name", name], &root, Some(&root), |_| None)?;
        let (mut game, _) = Controller::open(&start, Mode::Virtual)?;
        let identity = root.join("client.uuid");
        ensure!(game.set_identity_path(identity.clone()));
        quiet(game.focus(true))?;
        quiet(game.menu_presented())?;
        quiet(game.menu_presented())?;
        Ok(Self {
            game,
            ground: Ground::default(),
            source: None,
            identity,
            original: Vec::new(),
            bag: PlayerInventory::default(),
            patches: 0,
            combined: 0,
            times: vec![],
        })
    }

    fn login(&mut self, address: &str, cert: &Path, name: &str, count: usize) -> Result<()> {
        let root = self.identity.parent().unwrap();
        let start = Startup::resolve(
            [
                "--connect",
                "--server",
                address,
                "--name",
                name,
                "--cert",
                cert.to_str().context("Invalid certificate path")?,
            ],
            root,
            Some(root),
            |_| None,
        )?;
        quiet(self.game.start(&start, Launch::Multiplayer)?)?;
        self.bag.revision = 0;
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            quiet(self.game.tick(0.))?;
            let f = self.game.frame();
            ensure!(
                Instant::now() < deadline
                    && !f.local_running
                    && !f.local_error
                    && matches!(f.flow, Flow::Entering | Flow::World),
                "Multiplayer login failed"
            );
            let work = self.ground.update(&f);
            let published = f.world.ground_items().len();
            ensure!(published == 0 || published == MAX_ITEMS - count);
            if self.ground.published() {
                ensure!(
                    work.built == MAX_ITEMS - count
                        && f.world.inventory == self.bag
                        && f.connected
                        && f.flow == Flow::World
                );
                ensure!(f.frontier_source.is_some() && f.frontier_source != self.source);
                self.source = f.frontier_source;
                MIXED.rows(&f, &self.ground, count)?;
                let id = fs::read(&self.identity)?;
                if self.original.is_empty() {
                    self.original = id;
                } else {
                    ensure!(id == self.original);
                }
                ensure!(self.game.capture() == Capture::Free);
                break;
            }
            ensure!(self.ground.is_empty());
            thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    fn sync(&mut self, count: usize) -> Result<bool> {
        quiet(self.game.tick(0.))?;
        let f = self.game.frame();
        ensure!(
            f.flow == Flow::World
                && f.connected
                && f.frontier_source == self.source
                && !f.local_running
                && f.world.inventory == self.bag
                && self.ground.update(&f) == Work::default()
        );
        let w = f.world;
        if w.actors.iter().filter(|a| a.kind == 0).count() != 2
            || !w.authoritative_body().grounded
            || w.terrain.blocks.len() != 392
            || !w.online().is_some_and(|o| o.allows_input())
        {
            return Ok(false);
        }
        let [x, y, z] = w.authoritative_body().position;
        ensure!(
            (x - 28.5).hypot(y - 7.).hypot(z - 32.5) < 2.,
            "Outside pickup range"
        );
        if count == 0 {
            ensure!(self.ground.candidates(&f).is_none());
        } else {
            ensure!(self.ground.candidates(&f).is_some_and(|v| v.is_empty()));
        }
        Ok(true)
    }

    fn press(&mut self) -> Result<u32> {
        for edge in [Edge::Press, Edge::Release] {
            quiet(self.game.event(
                Event::Key {
                    physical: Key::G,
                    logical: Key::G,
                    edge,
                    modifiers: Default::default(),
                },
                false,
            ))?;
        }
        quiet(self.game.tick(1. / 30.))?;
        ensure!(self.game.take_gesture() == Some(Gesture::Pickup));
        let f = self.game.frame();
        let &(seq, ref input) = f.world.pending.back().context("Missing submitted input")?;
        ensure!(f.world.pending.len() == 1 && seq == f.world.last_ack() + 1);
        ensure!(
            *input
                == PlayerInput {
                    pickup: true,
                    yaw: input.yaw,
                    pitch: input.pitch,
                    ..Default::default()
                }
        );
        Ok(seq)
    }

    fn poll(&mut self, goal: usize, seq: u32) -> Result<bool> {
        quiet(self.game.tick(0.))?;
        let f = self.game.frame();
        let w = f.world;
        ensure!(
            f.flow == Flow::World
                && f.connected
                && !f.local_running
                && f.frontier_source == self.source
                && self.game.capture() == Capture::Captured
                && w.actors.iter().filter(|a| a.kind == 0).count() == 2
        );
        let before = MAX_ITEMS - self.ground.len();
        let after = MAX_ITEMS - w.ground_items().len();
        ensure!((before..=goal).contains(&after) && after - before <= 2);
        let mut expected = Vec::new();
        for i in before..after {
            let id = MIXED.target(i) as u32;
            let kind = MIXED.keys()[i % 4];
            let batch = self
                .ground
                .batches()
                .find(|b| b.kind == kind)
                .context("Missing batch")?;
            let index = batch
                .instances
                .iter()
                .position(|r| r.id == id)
                .context("Missing item")?;
            let len = batch.instances.len() - 1;
            let moved = (index != len).then_some(batch.instances[len]);
            expected.push((id, kind, index, len, moved));
        }
        let rev = self.ground.revision();
        let now = Instant::now();
        let work = self.ground.update(&f);
        let changes = self.ground.changes_since(Some(rev));
        let elapsed = now.elapsed();
        ensure!(!changes.replace_remains && self.ground.len() == MAX_ITEMS - after);
        if before == after {
            ensure!(work == Work::default() && changes.drops == Drops::Keep);
        } else {
            let Drops::Patch(list) = changes.drops else {
                anyhow::bail!("Expected incremental removal")
            };
            ensure!(
                list.len() == expected.len()
                    && work.removed == list.len()
                    && work.built == 0
                    && work.compared <= 18 * list.len()
            );
            for (patch, (id, kind, index, len, moved)) in list.iter().zip(expected) {
                ensure!(
                    patch.kind == kind
                        && patch.index == index
                        && patch.len == len
                        && patch.write == moved
                        && self.ground.get(id).is_none()
                );
            }
            self.patches += list.len();
            self.combined += usize::from(list.len() == 2);
            self.times.push(elapsed);
        }
        ensure!(w.last_ack() <= seq);
        Ok(after == goal && w.last_ack() == seq && w.pending.is_empty())
    }
}

fn settle(clients: &mut [Client; 2], taken: usize) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ensure!(Instant::now() < deadline, "Peer did not become visible");
        if clients[0].sync(taken)? & clients[1].sync(taken)? {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    let ids = clients.each_ref().map(|c| c.game.frame().world.player_id);
    ensure!(ids[0] != ids[1] && clients[0].original != clients[1].original);
    for c in clients {
        let f = c.game.frame();
        ensure!(ids
            .iter()
            .all(|id| f.world.actors.iter().any(|a| a.kind == 0 && a.id == *id)));
    }
    Ok(())
}

fn ownership(clients: &mut [Client; 2], start: usize, end: usize) -> Result<Vec<u8>> {
    let mut owners = Vec::new();
    for i in start..end {
        let mut matches = Vec::new();
        for (j, c) in clients.iter().enumerate() {
            let mut expected = c.bag.clone();
            award(&mut expected, MIXED.keys()[i % 4])?;
            if expected == c.game.frame().world.inventory {
                matches.push(j);
            }
        }
        let [owner] = matches.as_slice() else {
            anyhow::bail!("Expected one owner at row {i}")
        };
        ensure!(!owners.contains(&(*owner as u8)));
        owners.push(*owner as u8);
    }
    for (i, owner) in (start..end).zip(&owners) {
        award(&mut clients[*owner as usize].bag, MIXED.keys()[i % 4])?;
    }
    ensure!(clients
        .iter()
        .all(|c| c.bag == c.game.frame().world.inventory));
    Ok(owners)
}

fn play(clients: &mut [Client; 2], dir: &Path) -> Result<()> {
    for c in &mut *clients {
        for edge in [Edge::Press, Edge::Release] {
            quiet(c.game.event(Event::Button(Button::Left, edge), false))?;
        }
        ensure!(c.game.capture() == Capture::Captured);
    }
    let mut taken = 0;
    let mut owners = Vec::new();
    let mut latencies = Vec::new();
    for round in 0..=32 {
        let goal = if round == 0 {
            1
        } else {
            (taken + 2).min(LIMIT)
        };
        if taken == LIMIT - 1 {
            for c in clients.iter() {
                let candidates = c
                    .ground
                    .candidates(&c.game.frame())
                    .context("Missing final candidates")?;
                let [last] = candidates.as_slice() else {
                    anyhow::bail!("Expected exactly one nearby item")
                };
                ensure!(
                    last.instance.id == MIXED.target(taken) as u32
                        && last.item_id == MIXED.keys()[taken % 4]
                );
            }
        }
        let mut seq = [0; 2];
        let now = Instant::now();
        for i in [round % 2, 1 - round % 2] {
            if round != 0 || i == 0 {
                seq[i] = clients[i].press()?;
            }
        }
        loop {
            let mut ready = true;
            for (c, n) in clients.iter_mut().zip(seq) {
                ready &= c.poll(goal, n)?;
            }
            ensure!(
                now.elapsed() < Duration::from_secs(5),
                "Round {round} stalled"
            );
            if ready {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        let elapsed = now.elapsed();
        let winners = ownership(clients, taken, goal)?;
        if round == 0 {
            ensure!(winners == [0]);
        }
        owners.extend(&winners);
        latencies.push(elapsed);
        eprintln!(
            "Round {round}: removed {} owners {winners:?} elapsed {elapsed:?}",
            goal - taken
        );
        taken = goal;
    }
    ensure!(taken == LIMIT && owners.len() == LIMIT);
    for c in clients {
        ensure!(c.patches == LIMIT && c.sync(taken)?);
        MIXED.rows(&c.game.frame(), &c.ground, taken)?;
        c.times.sort_unstable();
        let n = c.times.len();
        eprintln!(
            "Patches {} double {} projection n={n} p50={:?} p95={:?} max={:?}",
            c.patches,
            c.combined,
            c.times[n.div_ceil(2) - 1],
            c.times[(n * 95).div_ceil(100) - 1],
            c.times[n - 1]
        );
    }
    latencies.sort_unstable();
    eprintln!(
        "Both clients acknowledged: n=33 p50={:?} p95={:?} max={:?}",
        latencies[16], latencies[31], latencies[32]
    );
    fs::File::create_new(dir.join("owners.bin"))?.write_all(&owners)?;
    Ok(())
}

fn event(server: &mut LocalServer) -> Result<LocalEvent> {
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        if let Some(e) = server.poll() {
            return Ok(e);
        }
        ensure!(Instant::now() < deadline, "Authority timeout");
        thread::sleep(Duration::from_millis(5));
    }
}

fn session(dir: &Path, clients: &mut [Client; 2], reopen: bool) -> Result<()> {
    let mut server = LocalServer::start(dir.join("world.bin"))?;
    let result = (|| -> Result<()> {
        let LocalEvent::Ready(address, bytes) = event(&mut server)? else {
            anyhow::bail!("Server startup failed")
        };
        ensure!(address.ip().is_loopback());
        let cert = dir.join(if reopen { "restart.der" } else { "first.der" });
        fs::File::create_new(&cert)?.write_all(&bytes)?;
        let count = if reopen { LIMIT } else { 0 };
        for i in if reopen { [1, 0] } else { [0, 1] } {
            clients[i].login(&address.to_string(), &cert, NAMES[i], count)?;
        }
        settle(clients, count)?;
        if !reopen {
            play(clients, dir)?;
        }
        Ok(())
    })();
    let closed = clients
        .each_mut()
        .map(|c| stop(&mut c.game, &mut c.ground, reopen || result.is_err()));
    server.stop();
    let done = event(&mut server)?;
    ensure!(
        matches!(done, LocalEvent::Finished(Ok(()))),
        "Authority shutdown failed"
    );
    for exit in closed {
        exit?;
    }
    result?;
    let mut locks = Vec::new();
    for file in [
        "world.bin.lock",
        "alice/client.uuid.lock",
        "bob/client.uuid.lock",
    ] {
        let lock = fs::File::open(dir.join(file))?;
        ensure!(lock.metadata()?.len() == 0);
        lock.try_lock()?;
        locks.push(lock);
    }
    for client in clients {
        ensure!(fs::read(&client.identity)? == client.original);
    }
    let saved = fs::read(dir.join("world.bin"))?;
    ensure!(saved.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    eprintln!(
        "Shutdown verified: restart={reopen}, manifest={} bytes, two identities, three locks",
        saved.len()
    );
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_PICKUP_RUN from seed_mixed"]
fn two_clients() -> Result<()> {
    let dir = directory()?;
    let mut clients = [Client::open(&dir, NAMES[0])?, Client::open(&dir, NAMES[1])?];
    session(&dir, &mut clients, false)?;
    session(&dir, &mut clients, true)?;
    ensure!(fs::read(dir.join("first.der"))? != fs::read(dir.join("restart.der"))?);
    fs::File::create_new(dir.join("reopened"))?;
    Ok(())
}
