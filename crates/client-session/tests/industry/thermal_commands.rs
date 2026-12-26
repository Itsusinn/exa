//! Thermal controls and tick-based pacing for private slash commands.
use super::{equipment::item_count, peer::Peer};
use exa_client_state::voxel::Client3d;
use exa_protocol::*;
use exa_server::voxel::VoxelWorld;

fn ready_for_command(tick: u64, previous: u64) -> bool {
    // Matches VoxelWorld::execute_command, including the first eligible tick.
    tick >= previous + 15
}

fn tanks(bag: &PlayerInventory) -> u32 {
    item_count(bag, TANK_ITEM)
}

impl Peer {
    pub(super) async fn configure_thermal(&mut self, id: u64, settings: ThermalSettings) {
        let device = self.device(id).await;
        let (yaw, pitch) = self.point_at(&device).await;
        self.send(ClientMessage::Equipment(
            0,
            EquipmentCommand::ConfigureThermal {
                id,
                revision: device.revision,
                yaw,
                pitch,
                settings,
            },
        ))
        .await;
        self.wait(|m| m.terrain.equipment[&id].revision > device.revision)
            .await;
    }

    pub(super) async fn thermal_command(&mut self, text: &str, done: impl Fn(&Client3d) -> bool) {
        let previous = self.model.lock().await.log.last().map(|entry| entry.turn);
        if let Some(turn) = previous {
            self.wait_for(&format!("cooldown for {text} after turn {turn}"), |m| {
                m.online()
                    .and_then(|o| o.tick())
                    .is_some_and(|tick| ready_for_command(tick, turn))
            })
            .await;
        }
        self.chat(text).await;
        // A teleport can first report pending terrain. Require both a fresh
        // response and the requested effect, even for a repeated destination.
        self.wait_for(&format!("completion of {text} after {previous:?}"), |m| {
            let Some(reply) = m.log.last().filter(|r| Some(r.turn) > previous) else {
                return false;
            };
            assert_ne!(
                reply.text, "指令操作过快，请稍后重试。",
                "player {} throttled on {text} at {} after {previous:?}",
                m.player_id, reply.turn
            );
            done(m)
        })
        .await;
    }

    pub(super) async fn thermal_teleport(&mut self, position: [f32; 3]) {
        let [x, y, z] = position;
        self.thermal_command(&format!("/tp {x} {y} {z}"), |m| {
            exa_simulation::distance(m.body.position, position) < 0.01
                && m.terrain.nearby_known(position)
        })
        .await;
    }

    pub(super) async fn thermal_kit(&mut self, count: u32) {
        self.thermal_command("/industry kit", |m| {
            m.inventory.revision >= u64::from(count)
        })
        .await;
        let m = self.model.lock().await;
        let turn = m.log.last().unwrap().turn;
        let bag = &m.inventory;
        assert_eq!(bag.revision, u64::from(count), "kit {count} at {turn}");
        assert_eq!(tanks(bag), 2 * count, "kit {count} at {turn}");
        assert!(
            bag.iter()
                .any(|i| i.item_id == TANK_ITEM && i.quantity == 2 * count),
            "unexpected tank stack after kit {count} at {turn}: {bag:?}"
        );
        println!(
            "THERMAL_KIT turn={turn} revision={} tanks={}",
            bag.revision,
            tanks(bag)
        );
    }
}

#[test]
fn slow_kit_steps_respect_the_authority_boundary_without_duplicate_grants() {
    let mut world = VoxelWorld::new(12345).unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    world.register_player(1, tx).unwrap();
    let mut step = |world: &mut VoxelWorld| {
        world.tick();
        std::iter::from_fn(|| rx.try_recv().ok())
            .find_map(|message| match message {
                ServerMessage::World3d(frame) => Some(frame),
                _ => None,
            })
            .expect("missing authoritative frame")
    };

    // Replay the failed 81 -> 94 schedule with the authority advanced by hand.
    for _ in 0..81 {
        step(&mut world);
    }
    world.chat(1, "/industry kit".into()).unwrap();
    let first = step(&mut world).snapshot;
    let turn = first.log.last().unwrap().turn;
    assert_eq!(turn, 81);
    assert_eq!((first.inventory.revision, tanks(&first.inventory)), (1, 2));
    for tick in 83..=94 {
        let frame = step(&mut world);
        assert_eq!(frame.frontier.tick, tick);
        assert!(!ready_for_command(frame.frontier.tick, turn));
    }
    // Deliberately bypass the test gate to check the actual server rejection.
    world.chat(1, "/industry kit".into()).unwrap();
    let rejected = step(&mut world);
    let reply = rejected.snapshot.log.last().unwrap();
    assert_eq!(reply.turn, 94);
    assert_eq!(reply.text, "指令操作过快，请稍后重试。");
    assert_eq!(rejected.snapshot.inventory, first.inventory);
    assert!(!ready_for_command(rejected.frontier.tick, turn));
    let boundary = step(&mut world);
    assert_eq!(boundary.frontier.tick, 96);
    assert!(ready_for_command(boundary.frontier.tick, turn));
    world.chat(1, "/industry kit".into()).unwrap();
    let second = step(&mut world).snapshot;
    assert_eq!(second.log.last().unwrap().turn, 96);
    assert_eq!(
        (second.inventory.revision, tanks(&second.inventory)),
        (2, 4)
    );
    assert_eq!(step(&mut world).snapshot.inventory, second.inventory);
}
