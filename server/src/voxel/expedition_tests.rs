//! Opt-in Windows graphics test. Set GODOT_BIN to the absolute Godot executable path.
//! From the repository root, run in order:
//! ```text
//! just build
//! just godot-smoke
//! cargo test -p exa-server --lib --jobs 2 voxel::expedition_tests::expedition_graphics -- --ignored --exact --nocapture
//! ```
//! Require one test, EXPEDITION_AUDIT=PASS and four passing peer logs under
//! EXPEDITION_EVIDENCE. The screenshots are for separate visual inspection.
//! Only the initial checkpoint is staged. Both rounds use the standalone server.
use super::*;
use serde_json::{json, Value};
use std::{
    fs,
    net::UdpSocket,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

mod native;

const TOOLBOX: [i32; 3] = [-256, 29, -77];
const FEET: [[f32; 3]; 2] = [[-253.5, 29., -76.5], [-254.5, 29., -75.5]];
const ROLES: [u8; 2] = [1, 2];
const WAREHOUSE_GUARD: u32 = 0x817f07fb;

fn hex(instance: ItemInstance) -> String {
    uuid::Uuid::from_bytes(instance.uuid).simple().to_string()
}

fn starter(p: &Player) -> ItemInstance {
    let item = p.inventory.slots[0].as_ref().unwrap();
    assert_eq!(item.item_id, CROWBAR);
    assert_eq!(item.quantity, 1);
    let tool = item.instance.unwrap();
    assert_eq!(tool.durability, 60);
    tool
}

// Same sparse representation as expedition_peer.gd. Include the slot number
// so swapping two equal-durability tools also fails the disk comparison.
pub(super) fn rows(bag: &PlayerInventory) -> Value {
    let mut result = Vec::new();
    for (slot, entry) in bag.slots.iter().enumerate() {
        if let Some(item) = entry {
            result.push(json!([
                slot,
                item.item_id,
                item.quantity,
                item.instance.map(hex).unwrap_or_default(),
                item.instance.map_or(0, |i| i.durability)
            ]));
        }
    }
    Value::Array(result)
}

// This R3 race deliberately starts both survivors at 2 HP. An earlier
// visitor must now fight the actual warehouse guard before that checkpoint.
// Leave stock, all other NPCs and both entrants' starter kits intact.
fn clear_warehouse(world: &mut VoxelWorld) -> Result<()> {
    let visitor = 3;
    let (tx, mut rx) = mpsc::channel(128);
    world.register_at(visitor, tx, FEET[0])?;
    let before = world.npcs.len();
    let stock = world.containers.clone();
    let mut hits = vec![];
    for seq in 1..=90 {
        let Some(actor) = world
            .npcs
            .nearby(FEET[0], 4.)
            .find(|(_, n)| n.actor.id == WAREHOUSE_GUARD)
            .map(|(_, n)| n.actor.clone())
        else {
            break;
        };
        if hits.last() != Some(&actor.hp) {
            hits.push(actor.hp);
        }
        let [x, _, z] = world.players[&visitor].body.position;
        world.input_for_life(
            visitor,
            1,
            seq,
            PlayerInput {
                attack: true,
                yaw: (actor.position[0] - x).atan2(z - actor.position[2]),
                pitch: -0.35,
                ..Default::default()
            },
        )?;
        // Offline, unarmed visitor, deliberately absent from the two saved profiles.
        // Settle the real combat loop and require publication to reject the guest.
        assert!(world.rejected_step(visitor).survival.is_some());
        while let Ok(message) = rx.try_recv() {
            assert!(!matches!(message, ServerMessage::World3d(_)));
        }
    }
    assert_eq!(hits, [30, 20, 10]);
    assert!(world.players[&visitor].hp > 0);
    world.unregister_player(visitor);
    assert_eq!(world.npcs.len() + 1, before);
    assert!(!world
        .npcs
        .all()
        .iter()
        .any(|n| n.actor.id == WAREHOUSE_GUARD));
    assert_eq!(world.containers, stock);
    Ok(())
}

#[test]
fn warehouse_fight_precedes_dehydration_fixture() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/r4-e2");
    fs::create_dir_all(&root)?;
    let dir = tempfile::tempdir_in(root)?;
    let (mut world, mut receivers) = checkpoint(dir.path())?;
    assert_eq!(world.saved_players.len(), 2);
    let stock = world.containers.clone();
    let kits = ROLES.map(|id| world.players[&u32::from(id)].inventory.clone());
    let start = world.tick;
    let grace = u64::from(world.needs_view(&world.players[&1]).damage_in) * TICKS_PER_SECOND;
    assert_eq!(grace, 60 * TICKS_PER_SECOND);
    for elapsed in 1..=grace {
        world.tick();
        assert_eq!(world.tick, start + elapsed);
        assert_eq!(
            world.player_count(),
            ROLES.len(),
            "online at tick {elapsed}"
        );
        assert!(!world
            .npcs
            .all()
            .iter()
            .any(|n| n.actor.id == WAREHOUSE_GUARD));
        for ((role, rx), kit) in ROLES.into_iter().zip(&mut receivers).zip(&kits) {
            let id = u32::from(role);
            let p = &world.players[&id];
            assert_eq!(p.uuid, Some([role; 16]));
            let mut snapshots = 0;
            while let Ok(message) = rx.try_recv() {
                if let ServerMessage::World3d(world_frame) = message {
                    let snapshot = world_frame.snapshot;
                    snapshots += 1;
                    assert_eq!(snapshot.hp, p.hp);
                    assert_eq!(snapshot.inventory, p.inventory);
                    assert_eq!(snapshot.survival, world.survival_view(p));
                }
            }
            assert_eq!(snapshots, 1, "id={id} tick={elapsed}");
            let needs = world.needs_view(p);
            assert_eq!(needs.water, 0);
            assert!(needs.food > 0);
            assert_eq!(p.life.generation, 1);
            if elapsed < grace {
                assert_eq!(p.life_phase(), LifePhase::Alive);
                assert_eq!(p.death_cause, None);
                assert_eq!(p.hp, 2, "id={id} tick={elapsed}");
                assert_eq!(&p.inventory, kit);
                assert_eq!(
                    u64::from(needs.damage_in),
                    (grace - elapsed).div_ceil(TICKS_PER_SECOND)
                );
            } else {
                assert!(world.awaiting_successor(id));
                assert_eq!(p.life.died_at, Some(world.clock));
                assert_eq!(p.death_cause, Some(DeathCause::Dehydration));
                assert_eq!(p.hp, 0);
                assert!(p.inventory.slots.iter().all(Option::is_none));
                let drops = world.survival_view(p).unwrap().remains;
                assert_eq!(drops.len(), ROLES.len());
                let own = drops
                    .iter()
                    .find(|bag| bag.position == p.body.position)
                    .unwrap();
                assert_eq!(usize::from(own.stacks), kit.slots.iter().flatten().count());
            }
            if elapsed >= grace - 1 {
                println!("elapsed={elapsed} tick={} online={} id={id} hp={} phase={:?} cause={:?} damage_in={}s",world.tick,world.player_count(),p.hp,p.life_phase(),p.death_cause,needs.damage_in);
            }
        }
    }
    assert_eq!(world.containers, stock);
    Ok(())
}

fn checkpoint(dir: &Path) -> Result<(VoxelWorld, [mpsc::Receiver<ServerMessage>; 2])> {
    checkpoint_for(dir, ROLES.map(|role| [role; 16]))
}

fn checkpoint_for(
    dir: &Path,
    ids: [[u8; 16]; 2],
) -> Result<(VoxelWorld, [mpsc::Receiver<ServerMessage>; 2])> {
    let path = dir.join("world3d.bin");
    let mut world = VoxelWorld::new(12345)?;
    world.mode = GameMode::Survival;
    let [cx, cz] = column_at(FEET[0]);
    for z in cz - VIEW_RADIUS..=cz + VIEW_RADIUS {
        for x in cx - VIEW_RADIUS..=cx + VIEW_RADIUS {
            world.ensure_column([x, z])?;
        }
    }
    clear_warehouse(&mut world)?;
    let peers = ROLES.map(|_| mpsc::channel(128));
    for ((role, feet), (tx, _)) in ROLES.into_iter().zip(FEET).zip(&peers) {
        let uuid = ids[usize::from(role - 1)];
        fs::write(
            dir.join(format!("{role}.uuid")),
            uuid::Uuid::from_bytes(uuid).to_string(),
        )?;
        let id = u32::from(role);
        world.register_profile(id, uuid, format!("Expedition{role}"), tx.clone())?;
        let player = world.players.get_mut(&id).unwrap();
        player.body.position = feet;
        // Both have a full starter kit, zero water and the whole grace period.
        // Whichever client loses the race drinks once. No timed server hooks.
        player.hp = 2;
        for _ in 0..90_000 {
            assert_eq!(player.needs.tick(true), 0);
        }
    }
    world.save(&path)?;
    drop(world);
    let mut world = VoxelWorld::load(&path)?;
    let chest = &world.containers[&TOOLBOX];
    assert_eq!((chest.revision, chest.items.len()), (0, 1));
    let entry = &chest.items[0];
    assert_eq!(entry.item_id, CROWBAR);
    assert_eq!(entry.quantity, 1);
    let loot = entry.instance.unwrap();
    assert!((12..=48).contains(&loot.durability));
    let mut starters = Vec::new();
    for ((role, feet), (tx, _)) in ROLES.into_iter().zip(FEET).zip(&peers) {
        let id = u32::from(role);
        world.register_profile(
            id,
            ids[usize::from(role - 1)],
            format!("Expedition{role}"),
            tx.clone(),
        )?;
        let p = &world.players[&id];
        assert_eq!(p.body.position, feet);
        assert_eq!(world.needs_view(p).damage_in, 60);
        assert_eq!(p.hp, 2);
        starters.push(hex(starter(p)));
        let dx = TOOLBOX[0] as f32 + 0.5 - feet[0];
        let dz = TOOLBOX[2] as f32 + 0.5 - feet[2];
        let dy = TOOLBOX[1] as f32 + 0.25 - feet[1] - exa_simulation::EYE_HEIGHT;
        assert_eq!(
            exa_simulation::targeted_container(
                &world.terrain,
                feet,
                dx.atan2(-dz),
                dy.atan2(dx.hypot(dz))
            ),
            Some(TOOLBOX)
        );
    }
    let separation = distance(FEET[0], FEET[1]);
    assert!(separation > 1.0 && separation < 2.0);
    for [a, b] in [FEET, [FEET[1], FEET[0]]] {
        assert!(clear_line_grid(
            [a[0], a[1] + 0.5, a[2]],
            [b[0], b[1] + 0.2, b[2]],
            &world.terrain
        ));
    }
    fs::write(
        dir.join("fixture.json"),
        serde_json::to_vec_pretty(&json!({
            "tool": hex(loot), "wear": loot.durability, "starters": starters,
            "feet": FEET, "box": TOOLBOX
        }))?,
    )?;
    Ok((world, peers.map(|(_, rx)| rx)))
}

// Reopen only after the server has drained its queues and released the lock.
// Check every original container, including the untouched warehouse stock.
fn audit(dir: &Path, stages: &[&str], initial: &VoxelWorld) -> Result<()> {
    audit_saved(
        dir,
        stages,
        initial,
        &dir.join("world3d.bin"),
        ROLES.map(|role| [role; 16]),
    )
}

fn audit_saved(
    dir: &Path,
    stages: &[&str],
    initial: &VoxelWorld,
    path: &Path,
    ids: [[u8; 16]; 2],
) -> Result<()> {
    let mut saved = VoxelWorld::load(path)?;
    assert_eq!(saved.mode(), GameMode::Survival);
    assert_eq!(saved.saved_players.len(), 2);
    for (pos, original) in &initial.containers {
        let current = &saved.containers[pos];
        if *pos == TOOLBOX {
            assert_eq!(current.revision, 1);
            assert!(current.items.is_empty());
        } else {
            assert_eq!(current, original);
        }
    }
    let loot = &initial.containers[&TOOLBOX].items[0];
    let mut successors = 0;
    let (tx, _rx) = mpsc::channel(128);
    for role in ROLES {
        let id = u32::from(role);
        saved.register_profile(
            id,
            ids[usize::from(role - 1)],
            format!("Expedition{role}"),
            tx.clone(),
        )?;
        let player = &saved.players[&id];
        let view = saved.survival_view(player).unwrap();
        assert!(view.remains.is_empty() && view.life.died_at.is_none());
        let mut expected = initial.players[&id].inventory.clone();
        if view.life.generation == 2 {
            successors += 1;
            let fresh = starter(player);
            assert_ne!(Some(fresh.uuid), loot.instance.map(|i| i.uuid));
            for p in initial.players.values() {
                assert_ne!(starter(p).uuid, fresh.uuid);
            }
            expected.slots[0].as_mut().unwrap().instance = Some(fresh);
        } else {
            assert_eq!(view.life.generation, 1);
            assert!(distance(player.body.position, FEET[usize::from(role - 1)]) < 0.1);
            // One water consumed, then the other player's five stacks recovered.
            for (slot, count) in [(1, 4), (2, 3), (8, 4)] {
                expected.slots[slot].as_mut().unwrap().quantity = count;
            }
            expected.slots[3] = initial.players[&(3 - id)].inventory.slots[0].clone();
            expected.slots[4] = Some(loot.clone());
        }
        assert!(
            player.inventory.slots == expected.slots,
            "Inventory mismatch for role {role}"
        );
        let actual = json!({"generation": view.life.generation, "slots": rows(&player.inventory)});
        for stage in stages {
            let report = dir.join(format!("{stage}-{role}.json"));
            let client: Value = serde_json::from_slice(&fs::read(&report)?)?;
            assert!(client == actual, "Report mismatch for {stage} role {role}");
        }
    }
    assert_eq!(successors, 1);
    Ok(())
}

// A failed launch, bad status or timeout must not leave a peer or server behind.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

impl Process {
    fn finished(&mut self) -> Result<bool> {
        let Some(status) = self.0.try_wait()? else {
            return Ok(false);
        };
        anyhow::ensure!(status.success(), "process {} exited {status}", self.0.id());
        Ok(true)
    }
}

fn until(seconds: u64, label: &str, mut done: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !done()? {
        anyhow::ensure!(Instant::now() < deadline, "timeout waiting for {label}");
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

pub(super) enum Encounter {
    Warehouse,
    Keep,
}

pub(super) fn round(
    root: &Path,
    dir: &Path,
    godot: &Path,
    server: &Path,
    phase: &str,
    encounter: Encounter,
) -> Result<()> {
    let (mode, script, result) = match encounter {
        Encounter::Warehouse => (
            "survival",
            "res://tests/expedition_peer.gd",
            "EXPEDITION_RESULT=PASS",
        ),
        Encounter::Keep => (
            "sandbox",
            "res://tests/zombie_peer.gd",
            "ZOMBIE_PEER_RESULT=PASS",
        ),
    };
    let address = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.to_string();
    let cert = dir.join(format!("{phase}.der"));
    let save = dir.join("world3d.bin");
    let log = fs::File::create(dir.join(format!("{phase}-server.log")))?;
    let mut host = Process(
        Command::new(server)
            .current_dir(dir)
            .env("EXA_BIND", &address)
            .env("EXA_GAME_MODE", mode)
            .env("EXA_CERT_PATH", &cert)
            .env("EXA_SAVE_PATH", &save)
            .env("EXA_SHUTDOWN_ON_STDIN_CLOSE", "1")
            .env("EXA_RUN_SECONDS", "360")
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    until(45, "server certificate", || {
        anyhow::ensure!(!host.finished()?, "server stopped during startup");
        Ok(cert.is_file() && cert.metadata()?.len() > 0)
    })?;

    let mut peers = Vec::new();
    for role in ROLES {
        let log = dir.join(format!("{phase}-{role}.log"));
        let output = fs::File::create(dir.join(format!("{phase}-{role}.console")))?;
        // Simultaneous cold starts otherwise race to create user://shader_cache.
        let home = dir.join(format!("user{role}"));
        if phase == "live" {
            fs::create_dir(&home)?;
        }
        let mut command = Command::new(godot);
        for key in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "TMP",
            "TEMP",
            "DOTNET_CLI_HOME",
        ] {
            command.env(key, &home);
        }
        command
            .current_dir(dir)
            .arg("--path")
            .arg(root.join("godot"))
            .arg("--log-file")
            .arg(log)
            .args([
                "--rendering-method",
                "forward_plus",
                "--audio-driver",
                "Dummy",
                "--max-fps",
                "60",
                "--resolution",
                "960x600",
                "--script",
                script,
            ]);
        if matches!(encounter, Encounter::Keep) {
            command
                .env("EXA_V7", "1")
                .args([
                    "--",
                    "--connect",
                    "--server",
                    &address,
                    "--name",
                    &format!("Court{role}"),
                    "--cert",
                ])
                .arg(&cert);
        }
        let child = command
            .env("EXA_EXPEDITION_ROLE", role.to_string())
            .env("EXA_EXPEDITION_PHASE", phase)
            .env("EXA_TEST_ADDRESS", &address)
            .env("EXA_CERT_PATH", &cert)
            .env("EXA_SAVE_PATH", &save)
            .env("EXA_SETTINGS_PATH", dir.join(format!("{role}.cfg")))
            .env("EXA_IDENTITY_PATH", dir.join(format!("{role}.uuid")))
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()?;
        println!(
            "phase={phase} role={role} pid={} server={} address={address}",
            child.id(),
            host.0.id()
        );
        peers.push(Process(child));
    }
    until(270, "two graphics clients", || {
        anyhow::ensure!(!host.finished()?, "server stopped before peers");
        let mut complete = true;
        for peer in &mut peers {
            complete &= peer.finished()?;
        }
        Ok(complete)
    })?;
    drop(host.0.stdin.take());
    until(40, "server checkpoint and shutdown", || host.finished())?;
    for role in ROLES {
        let log = fs::read_to_string(dir.join(format!("{phase}-{role}.log")))?;
        anyhow::ensure!(
            log.contains(result) && !log.contains("ERROR:"),
            "inspect {phase}-{role}.log"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires built exa-server, Godot graphics session and installed extension"]
fn expedition_graphics() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    // Cargo may place the test in deps/ or build/<id>/out/.
    let server = std::env::current_exe()?
        .ancestors()
        .find(|p| p.ends_with("debug") || p.ends_with("release"))
        .context("expected a debug or release Cargo profile")?
        .join(format!("exa-server{}", std::env::consts::EXE_SUFFIX));
    let godot = PathBuf::from(std::env::var_os("GODOT_BIN").context("set GODOT_BIN")?);
    anyhow::ensure!(
        server.is_file() && godot.is_file(),
        "build exa-server and set GODOT_BIN to an executable"
    );
    let dir = root
        .join("target/r3f")
        .join(uuid::Uuid::new_v4().to_string());
    fs::create_dir_all(dir.parent().unwrap())?;
    fs::create_dir(&dir)?;
    println!("EXPEDITION_EVIDENCE={}", dir.display());
    println!(
        "project={} server={} godot={}",
        root.display(),
        server.display(),
        godot.display()
    );
    let (initial, _receivers) = checkpoint(&dir)?;
    round(root, &dir, &godot, &server, "live", Encounter::Warehouse)?;
    audit(&dir, &["live", "reconnect"], &initial)?;
    round(root, &dir, &godot, &server, "reopen", Encounter::Warehouse)?;
    audit(&dir, &["live", "reconnect", "reopen"], &initial)?;
    println!("EXPEDITION_AUDIT=PASS");
    Ok(())
}
