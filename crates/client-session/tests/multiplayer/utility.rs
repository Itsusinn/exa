//! Survival utility transactions through the normal TLS/QUIC server loop.
//! Only setup and inspection of completed checkpoints touch save files.
use super::*;
use exa_server::{industry_data::UtilityLedger, process};
use fixture::{stack, Fixture};
use pair::{aim, Pair};
use UtilityAction::*;
use UtilityInventory::{DrinkingWater, Fuel};

#[path = "utility/fixture.rs"]
mod fixture;
#[path = "utility/pair.rs"]
mod pair;
#[path = "utility/peer.rs"]
mod peer;

const GENERATOR: u64 = 1;
const PURIFIER: u64 = 3;
const TANK: u64 = 4;
const ON: UtilityAction = SetEnabled { enabled: true };
const OFF: UtilityAction = SetEnabled { enabled: false };

fn load(slot: u8, expected_inventory_revision: u64) -> UtilityAction {
    LoadFuel {
        slot,
        expected_inventory_revision,
    }
}

fn collect(servings: u32, expected_inventory_revision: u64) -> UtilityAction {
    CollectWater {
        servings,
        expected_inventory_revision,
    }
}

fn assert_water(tank: &Equipment, liters: f64) {
    assert!((process::water_moles(tank) * process::WATER_MOLAR_MASS_KG - liters).abs() < 1e-10);
    assert!((tank.internal_energy_j - liters * 4180. * 20.).abs() < 1e-6);
}

// No producer can run in either race. Capture both views before either submit,
// then send without polling a peer between them. Either commit order is valid.
async fn race(p: &mut Pair, id: u64, bob_number: u64) {
    p.until("static control views", Pair::synced).await;
    assert!(!p.device(GENERATOR).enabled && !p.device(PURIFIER).enabled);
    let mut bags = p.bags();
    let action = |rev| {
        if id == GENERATOR {
            load(0, rev)
        } else {
            collect(3, rev)
        }
    };
    let request = p.request(bob_number, id, action(bags[1].revision));
    assert_eq!(request.revision, p.device(id).revision);
    let alice_number = p.queue(id, action(bags[0].revision));
    assert_ne!(alice_number, bob_number);
    p.raw(1, request).await;
    p.until("two owner receipts and shared commit", |p| {
        p.alice
            .utility_result()
            .is_some_and(|v| v.request_id == alice_number)
            && p.reply().is_some_and(|v| v.request_id == bob_number)
            && p.synced()
            && p.device(id).revision > request.revision
    })
    .await;
    let alice = p.alice.utility_result().unwrap();
    let bob = p.reply().unwrap();
    println!("race id={id} rev={} {alice:?} {bob:?}", request.revision);
    assert_eq!((alice.id, bob.id), (id, id));
    assert_ne!(alice.success, bob.success);
    let loser = if alice.success { bob } else { alice };
    assert!(
        loser.message == "设备已变化，请重试。",
        "Losing request did not report stale equipment"
    );
    let winner = usize::from(bob.success);
    bags[winner].revision += 1;
    if id == GENERATOR {
        bags[winner].slots[0].as_mut().unwrap().quantity -= 1;
        assert_eq!(p.device(id).utility, Some(Fuel(240_000_000)));
    } else {
        bags[winner].slots[1] = stack(DRINK, 3);
        assert_eq!(p.device(id).utility, Some(DrinkingWater(3)));
    }
    assert!(p.device(id).revision > request.revision);
    assert_eq!(p.bags(), bags);
    p.cooldown().await;
}

fn paused(p: &Pair, reason: &str) -> bool {
    p.synced()
        && p.device(PURIFIER)
            .reading
            .as_ref()
            .is_some_and(|r| r.status.contains(reason))
}

#[tokio::test]
async fn powered_water_and_same_revision_races_survive_restart() {
    tokio::time::timeout(Duration::from_secs(45), async {
        let (fixture, id) = peer::prepare().unwrap();
        {
            let _lock = exa_server::voxel::lock_world(&fixture.root.join("world.bin")).unwrap();
            let error = peer::inspect(&id, false).unwrap_err();
            assert!(error
                .to_string()
                .contains("stop the standalone server first"));
        }
        let mut p = fixture.start().await;
        let initial = p.device(TANK).clone();
        race(&mut p, GENERATOR, 101).await;
        let loader = peer::NAMES[usize::from(p.reply().unwrap().success)];

        p.perform(PURIFIER, ON).await;
        p.until("unpowered dispatch", |p| paused(p, "供电不足"))
            .await;
        assert!(p.device(PURIFIER).enabled && !p.device(GENERATOR).enabled);
        assert_eq!(p.device(GENERATOR).utility, Some(Fuel(240_000_000)));
        assert_eq!(p.device(PURIFIER).utility, Some(DrinkingWater(0)));
        assert_water(p.device(TANK), 3.25);
        println!("unpowered: 3.25 L, 240000000 mJ, 0 servings");

        let control = p.device(PURIFIER).revision;
        p.perform(GENERATOR, ON).await;
        p.until("six paid doses", |p| paused(p, "原水不足")).await;
        assert!(p.device(GENERATOR).enabled);
        assert_eq!(p.device(PURIFIER).revision, control);
        assert_eq!(p.device(PURIFIER).utility, Some(DrinkingWater(6)));
        let remaining = 238_200_000;
        assert_eq!(p.device(GENERATOR).utility, Some(Fuel(remaining)));
        assert_water(p.device(TANK), 0.25);
        assert_eq!(p.device(TANK).revision, initial.revision);
        println!("powered: 0.25 L, {remaining} mJ, 6 servings, purifier revision {control}");

        let discard = DiscardFuel {
            expected_millijoules: remaining,
        };
        p.reject(p.request(102, GENERATOR, discard), "请先关闭发电机")
            .await;
        p.perform(GENERATOR, OFF).await;
        p.perform(PURIFIER, OFF).await;
        p.reject(
            p.request(103, PURIFIER, collect(7, p.bob.inventory.revision)),
            "饮用水不足",
        )
        .await;
        race(&mut p, PURIFIER, 104).await;
        let collector = peer::NAMES[usize::from(p.reply().unwrap().success)];
        peer::verify_paid(&fixture, &id, p, loader, collector)
            .await
            .unwrap();
        let mut p = Pair::connect(&fixture).await;

        let bags = p.bags();
        p.reject(
            p.request(
                105,
                GENERATOR,
                DiscardFuel {
                    expected_millijoules: remaining - 1,
                },
            ),
            "余量已变化",
        )
        .await;
        p.perform(GENERATOR, discard).await;
        assert_eq!(p.device(GENERATOR).utility, Some(Fuel(0)));

        // Automatic withdrawal changed both confirmation values without
        // changing the control revision. A single ULP must also be rejected.
        let moles = p.device(TANK).contents[0].moles;
        let energy = p.device(TANK).internal_energy_j;
        println!("drain confirmation: {moles:?} mol, {energy:?} J internal");
        let drain = |expected_moles, expected_internal_energy_j| DrainWater {
            expected_moles,
            expected_internal_energy_j,
        };
        for (n, action) in [
            (
                106,
                drain(initial.contents[0].moles, initial.internal_energy_j),
            ),
            (107, drain(moles.next_up(), energy)),
            (108, drain(moles, energy.next_up())),
        ] {
            p.reject(p.request(n, TANK, action), "水量或内能已变化")
                .await;
        }
        p.perform(TANK, drain(moles, energy)).await;
        p.until("empty tank on both peers", |p| {
            p.synced() && p.device(TANK).contents.is_empty()
        })
        .await;
        assert_eq!(p.device(TANK).internal_energy_j, 0.);
        assert_eq!(p.bags(), bags);

        let ledger = fixture.reopen(p).await;
        assert_eq!(
            ledger.utility,
            UtilityLedger {
                fuel_loaded_mj: 240_000_000,
                fuel_discarded_mj: remaining,
                purifier_mj: 1_800_000,
                produced: 6,
                collected: 3,
                ..Default::default()
            }
        );
        assert_eq!(ledger.pump_work_j, 0.);
        assert_eq!(ledger.injected_moles, initial.contents[0].moles);
        assert_eq!(ledger.injected_energy_j, process::stored_energy_j(&initial));
        assert!((ledger.drained_moles - ledger.injected_moles).abs() < 1e-9);
        assert!((ledger.drained_energy_j - ledger.injected_energy_j).abs() < 1e-6);
    })
    .await
    .expect("water QUIC timeout");
}

#[tokio::test]
async fn owner_watermarks_replays_and_same_uuid_reconnect() {
    tokio::time::timeout(Duration::from_secs(45), async {
        let fixture = Fixture::new();
        let mut p = fixture.start().await;
        let mut bags = p.bags();
        let stale = p.request(11, GENERATOR, ON);
        let old_player = p.alice.model.player_id;
        assert_eq!(p.perform(GENERATOR, load(11, 0)).await, 1);
        bags[0].slots[11] = stack("exa:coal_ore", 1);
        bags[0].revision = 1;
        assert_eq!(p.bags(), bags);
        assert_eq!(p.device(GENERATOR).utility, Some(Fuel(960_000_000)));
        assert!(p.reply().is_none());

        let (yaw, pitch) = aim(&p.alice.model, GENERATOR);
        let old_target = p.alice.utility_target(yaw, pitch).unwrap();
        p.reconnect().await;
        bags[0].revision = 0;
        assert_eq!(p.bags(), bags);
        assert_eq!(p.device(GENERATOR).revision, old_target.revision());
        assert!(p.alice.send_utility(&old_target, ON, yaw, pitch).is_err());

        let valid = p.request(10, GENERATOR, load(11, 0));
        p.raw(
            1,
            UtilityRequest {
                player_id: old_player,
                ..valid
            },
        )
        .await;
        p.raw(
            1,
            UtilityRequest {
                generation: 2,
                ..valid
            },
        )
        .await;
        p.raw(2, valid).await;
        p.barrier().await;
        assert!(p.reply().is_none() && p.alice.utility_result().is_none());
        assert_eq!(p.bags(), bags);
        p.raw(1, valid).await;
        p.until("Bob loaded exactly one coal", |p| {
            p.reply().is_some()
                && p.synced()
                && p.device(GENERATOR).utility == Some(Fuel(1_920_000_000))
        })
        .await;
        let success = p.reply().unwrap().clone();
        assert!(success.success && success.request_id == 10 && success.id == GENERATOR);
        bags[1].slots[11] = stack("exa:coal_ore", 1);
        bags[1].revision = 1;
        assert_eq!(p.bags(), bags);
        p.cooldown().await;

        // Even an otherwise valid command with updated revisions cannot
        // replace the original result under a duplicate or lower number.
        p.raw(1, valid).await;
        p.raw(1, p.request(10, GENERATOR, ON)).await;
        p.raw(1, p.request(9, GENERATOR, load(11, 1))).await;
        p.barrier().await;
        assert_eq!(p.reply(), Some(&success));
        assert_eq!(p.bags(), bags);
        assert!(!p.bob.terrain.equipment[&GENERATOR].enabled);
        p.reject(stale, "设备已变化").await;
        p.reject(p.request(12, GENERATOR, load(11, 0)), "背包已变化")
            .await;
        let bad_aim = UtilityRequest {
            yaw: std::f32::consts::PI,
            ..p.request(13, GENERATOR, ON)
        };
        p.reject(bad_aim, "太远或被遮挡").await;
        let failure = p.reply().unwrap().clone();
        p.raw(1, bad_aim).await;
        p.raw(1, p.request(13, GENERATOR, load(11, 1))).await;
        p.barrier().await;
        assert_eq!(p.reply(), Some(&failure));
        assert_eq!(p.bags(), bags);
        assert!(p.alice.utility_result().is_none());

        // New login, unchanged device and a fresh number stream.
        assert_eq!(p.perform(GENERATOR, ON).await, 1);
        assert!(p.device(GENERATOR).enabled);
        assert_eq!(p.reply(), Some(&failure));
        assert_eq!(p.device(GENERATOR).utility, Some(Fuel(1_920_000_000)));
        assert_eq!(p.bags(), bags);
        let ledger = fixture.reopen(p).await;
        assert_eq!(
            ledger.utility,
            UtilityLedger {
                fuel_loaded_mj: 1_920_000_000,
                ..Default::default()
            }
        );
        assert_eq!((ledger.drained_moles, ledger.drained_energy_j), (0., 0.));
    })
    .await
    .expect("replay QUIC timeout");
}

#[test]
#[ignore = "creates a fresh isolated world and identity for native utility tests"]
fn utility_bridge_fixture() {
    Fixture::new().export_bridge();
}
