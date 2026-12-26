use super::*;
use crate::session::fixture;
use exa_model::utility::GENERATOR_CAPACITY_MILLIJOULES;
use tokio::sync::mpsc;
use EquipmentKind::{Cable, Generator, Pump, Tank, WaterIntake, WaterPurifier};
use UtilityIntent::*;
use UtilityInventory::{DrinkingWater, Fuel};

struct Wire {
    incoming: mpsc::UnboundedReceiver<NetworkEvent>,
    outgoing: mpsc::Sender<ClientMessage>,
}

impl Transport for Wire {
    fn send(&self, message: ClientMessage) -> Result<(), String> {
        self.outgoing.try_send(message).map_err(|e| e.to_string())
    }
    fn poll(&mut self) -> Option<NetworkEvent> {
        self.incoming.try_recv().ok()
    }
}

struct Peer {
    incoming: mpsc::UnboundedSender<NetworkEvent>,
    outgoing: mpsc::Receiver<ClientMessage>,
}

impl Peer {
    fn send(&self, s: &mut Session, message: ServerMessage) {
        self.incoming.send(NetworkEvent::Message(message)).unwrap();
        s.tick();
    }

    fn login(&self, s: &mut Session, kind: EquipmentKind) {
        for message in fixture::login()
            .into_iter()
            .chain(fixture::chunks([1, 2], 19))
        {
            self.incoming.send(NetworkEvent::Message(message)).unwrap();
        }
        self.send(
            s,
            ServerMessage::EquipmentState {
                revision: 3,
                devices: vec![device(1, kind, [30, 20, 30]).into()],
            },
        );
        self.world(s, snapshot(1));
        assert!(
            s.model.ready,
            "Session check failed at ack {}",
            s.model.last_ack()
        );
    }

    fn world(&self, s: &mut Session, state: Snapshot3d) {
        let message = fixture::message(s, state);
        self.send(s, message);
        assert!(
            s.connected(),
            "Session check failed at ack {}",
            s.model.last_ack()
        );
    }

    fn request(&mut self) -> UtilityRequest {
        let ClientMessage::Equipment(generation, EquipmentCommand::Utility(r)) =
            self.outgoing.try_recv().unwrap()
        else {
            panic!("missing utility request")
        };
        assert_eq!(
            (generation, r.player_id, r.generation, r.id, r.revision),
            (1, 7, 1, 1, 3)
        );
        r
    }

    fn reply(&self, s: &mut Session, request_id: u64, id: u64, success: bool) {
        let mut state = snapshot(1);
        state.survival.as_mut().unwrap().utility = Some(UtilityResult {
            request_id,
            id,
            success,
            message: if success { "成功" } else { "失败" }.into(),
        });
        self.world(s, state);
    }
}

fn snapshot(generation: u32) -> Snapshot3d {
    Snapshot3d {
        survival: Some(Box::new(SurvivalSnapshot {
            utility: None,
            craft: None,
            life: CharacterLife {
                generation,
                died_at: None,
            },
            needs: Default::default(),
            remains: vec![],
            death_cause: None,
        })),
        seq: 0,
        body: Body {
            position: [30.5, 20., 33.5],
            grounded: true,
            ..Default::default()
        },
        flying: false,
        actors: vec![],
        items: vec![],
        hp: 100,
        inventory: PlayerInventory {
            revision: 8,
            ..Default::default()
        },
        log: vec![],
        container: None,
        container_error: String::new(),
    }
}

fn device(id: u64, kind: EquipmentKind, origin: [i32; 3]) -> Equipment {
    Equipment {
        id,
        revision: 3,
        kind,
        origin,
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        contents: vec![],
        internal_energy_j: 0.,
        enabled: false,
        unit_enabled: false,
        utility: kind.initial_utility(),
        opening: 1.,
        pump_reversed: false,
        thermal: None,
        reading: None,
    }
}

fn setup(kind: EquipmentKind) -> (Session, Peer) {
    let mut s = Session::default();
    let peer = attach(&mut s, kind);
    (s, peer)
}

fn attach(s: &mut Session, kind: EquipmentKind) -> Peer {
    let (tx, outgoing) = mpsc::channel(1);
    let (incoming, rx) = mpsc::unbounded_channel();
    s.attach_test_transport(Wire {
        incoming: rx,
        outgoing: tx,
    });
    let peer = Peer { incoming, outgoing };
    peer.login(s, kind);
    peer
}

fn pitch() -> f32 {
    (0.5 - exa_simulation::EYE_HEIGHT).atan2(3.)
}

fn prepare(s: &Session, intent: UtilityIntent) -> Result<UtilityPlan, String> {
    let target = s.utility_target(0., pitch()).unwrap();
    s.preflight_utility(&target, intent, 0., pitch())
}

fn machine(s: &mut Session) -> &mut Equipment {
    s.model.terrain.equipment.get_mut(&1).unwrap()
}

fn stack(item_id: &str) -> Option<InventoryEntry> {
    Some(InventoryEntry {
        item_id: item_id.into(),
        quantity: 2,
        instance: None,
    })
}

#[test]
fn queued_switch_waits_through_panel_reopen_and_rejects_duplicate_and_wrong_receipts() {
    let (mut s, mut peer) = setup(WaterIntake);
    peer.reply(&mut s, 5, 1, true);
    assert_eq!(s.utility_status(), &UtilityStatus::Idle);
    let target = s.utility_target(0., pitch()).unwrap();
    let plan = prepare(&s, SetEnabled(true)).unwrap();
    let duplicate = prepare(&s, SetEnabled(true)).unwrap();
    assert!(
        !plan.requires_confirmation() && plan.summary().contains("取决于"),
        "Unexpected confirmation or missing conditional outcome"
    );
    assert_eq!(s.submit_utility(plan, 0., pitch()), Ok(6));
    assert!(!machine(&mut s).enabled);
    let r = peer.request();
    assert_eq!(
        (r.request_id, r.action),
        (6, UtilityAction::SetEnabled { enabled: true })
    );
    assert!(s.send_utility(&target, r.action, 0., pitch()).is_err());
    drop(target);
    assert!(prepare(&s, SetEnabled(true)).is_err());
    for (number, id) in [(5, 1), (6, 2)] {
        peer.reply(&mut s, number, id, true);
        assert_eq!(
            s.utility_status(),
            &UtilityStatus::Pending {
                request_id: 6,
                id: 1
            }
        );
    }
    peer.reply(&mut s, 6, 1, false);
    assert!(
        matches!(s.utility_status(), UtilityStatus::Finished(v) if !v.success && v.message == "失败"),
        "Failed receipt lost its error"
    );
    assert!(s.submit_utility(duplicate, 0., pitch()).is_err());
    assert!(peer.outgoing.try_recv().is_err());
    let next = prepare(&s, SetEnabled(true)).unwrap();
    assert_eq!(s.submit_utility(next, 0., pitch()), Ok(7));
    peer.reply(&mut s, 6, 1, false);
    assert!(matches!(
        s.utility_status(),
        UtilityStatus::Pending { request_id: 7, .. }
    ));
    peer.reply(&mut s, 7, 1, true);
    peer.reply(&mut s, 6, 1, false);
    assert!(
        matches!(s.utility_status(), UtilityStatus::Finished(v) if v.success && v.request_id == 7)
    );
}

#[test]
fn full_queue_never_arms_waiting_or_auto_retries() {
    let (mut s, mut peer) = setup(Generator);
    s.connection
        .transport()
        .unwrap()
        .send(ClientMessage::Logout)
        .unwrap();
    let plan = prepare(&s, SetEnabled(true)).unwrap();
    assert!(s.submit_utility(plan, 0., pitch()).is_err());
    assert_eq!(
        (
            s.connection.request_ids().unwrap().utility.last(),
            s.utility_status()
        ),
        (0, &UtilityStatus::Idle)
    );
    assert!(matches!(
        peer.outgoing.try_recv(),
        Ok(ClientMessage::Logout)
    ));
    s.tick();
    assert!(peer.outgoing.try_recv().is_err());
    let plan = prepare(&s, SetEnabled(true)).unwrap();
    assert_eq!(s.submit_utility(plan, 0., pitch()), Ok(1));
    peer.reply(&mut s, 2, 2, true);
    assert!(matches!(
        s.utility_status(),
        UtilityStatus::Superseded {
            request_id: 1,
            id: 1
        }
    ));
    assert!(prepare(&s, SetEnabled(true)).is_ok());
}

#[test]
fn fuel_choices_use_live_items_capacity_and_exact_slot_while_running() {
    let (mut s, mut peer) = setup(Generator);
    s.model.inventory.slots[0] = stack("exa:wood");
    s.model.inventory.slots[1] = stack("exa:iron_ore");
    s.model.inventory.slots[35] = stack("exa:coal_ore");
    machine(&mut s).enabled = true;
    let target = s.utility_target(0., pitch()).unwrap();
    let bag = s.model.inventory.clone();
    assert!(
        prepare(&s, LoadFuel(1)).unwrap_err().contains("不能作燃料"),
        "Missing unsupported fuel error"
    );
    assert!(
        prepare(&s, LoadFuel(2)).unwrap_err().contains("为空"),
        "Missing empty slot error"
    );
    assert!(
        prepare(&s, LoadFuel(36)).unwrap_err().contains("槽位"),
        "Missing invalid slot error"
    );
    assert!(prepare(&s, CollectWater(1)).is_err());
    let registry = s.model.item_registry.take();
    assert!(prepare(&s, LoadFuel(0)).is_err());
    s.model.item_registry = registry;
    machine(&mut s).utility = Some(Fuel(GENERATOR_CAPACITY_MILLIJOULES));
    assert!(s
        .utility_fuel_choices(&target, 0., pitch())
        .unwrap()
        .is_empty());
    assert!(
        prepare(&s, LoadFuel(35)).unwrap_err().contains("装不下"),
        "Missing fuel capacity error"
    );
    machine(&mut s).utility = Some(Fuel(2_000_000));
    let mut choices = s.utility_fuel_choices(&target, 0., pitch()).unwrap();
    assert_eq!(choices.len(), 2);
    let coal = choices.pop().unwrap();
    assert!(coal.summary().contains("36") && coal.summary().contains("960000000"));
    assert!(coal.summary().contains(s.model.item_label("exa:coal_ore")));
    machine(&mut s).utility = Some(Fuel(1_200_000));
    let before = machine(&mut s).clone();
    assert_eq!(s.submit_utility(coal, 0., pitch()), Ok(1));
    assert_eq!(
        peer.request().action,
        UtilityAction::LoadFuel {
            slot: 35,
            expected_inventory_revision: 8
        }
    );
    assert_eq!(s.model.inventory, bag);
    assert_eq!(*machine(&mut s), before);
}

#[test]
fn water_batch_must_fit_in_full_and_keep_the_original_bag_revision() {
    let (mut s, mut peer) = setup(WaterPurifier);
    assert!(
        prepare(&s, CollectWater(1)).unwrap_err().contains("不足"),
        "Missing drinking water shortage"
    );
    machine(&mut s).utility = Some(DrinkingWater(64));
    for n in [0, 65, u32::MAX] {
        assert!(
            prepare(&s, CollectWater(n))
                .unwrap_err()
                .contains("1 至 64"),
            "Missing claim bounds"
        );
    }
    s.model.inventory.slots.fill(stack("exa:wood"));
    assert!(
        prepare(&s, CollectWater(1)).unwrap_err().contains("装不下"),
        "Missing inventory capacity error"
    );
    s.model.inventory.slots.fill(None);
    let max = prepare(&s, CollectWater(64)).unwrap();
    assert!(max.summary().contains("64"));
    machine(&mut s).utility = Some(DrinkingWater(63));
    assert!(s.check_utility_plan(max, 0., pitch()).is_err());
    let stale = prepare(&s, CollectWater(1)).unwrap();
    s.model.inventory.revision += 1;
    assert!(s.submit_utility(stale, 0., pitch()).is_err());
    machine(&mut s).enabled = true;
    let plan = prepare(&s, CollectWater(63)).unwrap();
    let mut produced = machine(&mut s).clone();
    produced.utility = Some(DrinkingWater(64));
    peer.send(
        &mut s,
        ServerMessage::EquipmentState {
            revision: 4,
            devices: vec![produced.into()],
        },
    );
    assert_eq!(machine(&mut s).revision, 3);
    let plan = s.check_utility_plan(plan, 0., pitch()).unwrap();
    assert_eq!(s.submit_utility(plan, 0., pitch()), Ok(1));
    assert_eq!(
        peer.request().action,
        UtilityAction::CollectWater {
            servings: 63,
            expected_inventory_revision: 9
        }
    );
    assert!(s.model.inventory.slots.iter().all(Option::is_none));
    assert_eq!(machine(&mut s).utility, Some(DrinkingWater(64)));
}

#[test]
fn discard_is_stopped_only_and_never_refreshes_a_confirmed_balance() {
    let (mut s, mut peer) = setup(Generator);
    assert!(prepare(&s, DiscardFuel).is_err());
    machine(&mut s).utility = Some(Fuel(19));
    machine(&mut s).enabled = true;
    assert!(
        prepare(&s, DiscardFuel).unwrap_err().contains("关闭"),
        "Missing shutdown requirement"
    );
    machine(&mut s).enabled = false;
    let stale = prepare(&s, DiscardFuel).unwrap();
    assert!(stale.requires_confirmation() && stale.summary().contains("19 mJ"));
    machine(&mut s).utility = Some(Fuel(18));
    assert!(s.submit_utility(stale, 0., pitch()).is_err());
    assert!(peer.outgoing.try_recv().is_err());
    let plan = prepare(&s, DiscardFuel).unwrap();
    assert_eq!(s.submit_utility(plan, 0., pitch()), Ok(1));
    assert_eq!(
        peer.request().action,
        UtilityAction::DiscardFuel {
            expected_millijoules: 18
        }
    );
    assert_eq!(machine(&mut s).utility, Some(Fuel(18)));
}

#[test]
fn drain_summary_shows_liters_first_and_keeps_small_residues_visible() {
    for (liters, shown, mol, joules) in [
        (0.25, "0.25", "13.877", "20900"),
        (3.25, "3.25", "180.402", "271700"),
        (1200.0, "1200", "66610.122", "1.00e8"),
        (1e-10, "1.00e-10", "5.55e-9", "8.36e-6"),
    ] {
        let (mut s, _peer) = setup(Tank);
        exa_process::process::fill_water(machine(&mut s), liters, 293.15).unwrap();
        let plan = prepare(&s, DrainWater).unwrap();
        assert!(
            plan.summary()
                == format!(
                    "排空常压罐 #1 将损失全部原水（约 {shown} L），不会获得饮用水。\n\
                 物质的量约 {mol} mol，内能约 {joules} J。"
                ),
            "Wrong drain loss or thermodynamic summary"
        );
    }
}

#[test]
fn drain_rejects_one_ulp_changes_even_when_the_summary_is_identical() {
    let (mut s, mut peer) = setup(Tank);
    exa_process::process::fill_water(machine(&mut s), 0.25, 293.15).unwrap();
    let original = machine(&mut s).clone();
    let old = prepare(&s, DrainWater).unwrap();
    machine(&mut s).contents[0].moles = original.contents[0].moles.next_up();
    assert_eq!(old.summary(), prepare(&s, DrainWater).unwrap().summary());
    assert!(s.submit_utility(old, 0., pitch()).is_err());

    *machine(&mut s) = original;
    let old = prepare(&s, DrainWater).unwrap();
    let tank = machine(&mut s);
    tank.internal_energy_j = tank.internal_energy_j.next_down();
    assert_eq!(old.summary(), prepare(&s, DrainWater).unwrap().summary());
    assert!(s.submit_utility(old, 0., pitch()).is_err());
    assert!(peer.outgoing.try_recv().is_err());
}

#[test]
fn drain_rejects_bad_material_and_single_bit_changes_without_mutating_the_tank() {
    let (mut s, mut peer) = setup(Tank);
    assert!(prepare(&s, DrainWater).is_err());
    exa_process::process::fill_water(machine(&mut s), 1.2345, 301.234).unwrap();
    let tank = machine(&mut s).clone();
    machine(&mut s).contents[0].material = "unknown".into();
    assert!(prepare(&s, DrainWater).is_err());
    *machine(&mut s) = tank.clone();
    let old = prepare(&s, DrainWater).unwrap();
    assert!(old.requires_confirmation());
    let expected_moles = tank.contents[0].moles;
    let expected_internal_energy_j = tank.internal_energy_j;
    machine(&mut s).contents[0].moles = expected_moles.next_up();
    assert!(s.check_utility_plan(old, 0., pitch()).is_err());
    *machine(&mut s) = tank.clone();
    let old = prepare(&s, DrainWater).unwrap();
    machine(&mut s).internal_energy_j = expected_internal_energy_j.next_down();
    assert!(s.submit_utility(old, 0., pitch()).is_err());
    *machine(&mut s) = tank.clone();
    let plan = prepare(&s, DrainWater).unwrap();
    assert_eq!(s.submit_utility(plan, 0., pitch()), Ok(1));
    assert_eq!(
        peer.request().action,
        UtilityAction::DrainWater {
            expected_moles,
            expected_internal_energy_j
        }
    );
    assert_eq!(*machine(&mut s), tank);
}

#[test]
fn plans_bind_control_object_aim_and_action_state_and_expire() {
    let (mut s, mut peer) = setup(Generator);
    s.model.inventory.slots[0] = stack("exa:wood");
    let make = |s: &Session| prepare(s, LoadFuel(0)).unwrap();
    let check = |s: &Session, plan| s.check_utility_plan(plan, 0., pitch());
    let plan = check(&s, make(&s)).unwrap();
    s.model.inventory.slots[0] = stack("exa:plank");
    assert!(check(&s, plan).is_err());
    s.model.inventory.slots[0] = stack("exa:wood");
    assert!(s.check_utility_plan(make(&s), f32::NAN, pitch()).is_err());
    let plan = make(&s);
    s.model.terrain.set([30, 21, 32], STONE);
    assert!(check(&s, plan).is_err());
    s.model.terrain.set([30, 21, 32], AIR);
    let plan = make(&s);
    machine(&mut s).revision += 1;
    assert!(check(&s, plan).is_err());
    machine(&mut s).revision -= 1;
    let plan = make(&s);
    s.model.survival.as_mut().unwrap().needs.rest = Some(RestView {
        action_id: 1,
        remaining_seconds: 10,
        healing_blocked: false,
        heal_in: 2,
    });
    assert!(check(&s, plan).is_err());
    s.model.survival.as_mut().unwrap().needs.rest = None;
    let plan = make(&s);
    let wrong_id = make(&s);
    let d = s.model.terrain.equipment.remove(&1).unwrap();
    assert!(check(&s, plan).is_err());
    s.model
        .terrain
        .equipment
        .insert(2, device(2, Generator, d.origin));
    assert!(check(&s, wrong_id).is_err());
    s.model.terrain.equipment.remove(&2);
    s.model.terrain.equipment.insert(1, d);
    let mut plan = make(&s);
    plan.created -= Duration::from_secs(61);
    assert!(
        s.submit_utility(plan, 0., pitch())
            .unwrap_err()
            .contains("过期"),
        "Missing expired utility plan error"
    );
    assert!(peer.outgoing.try_recv().is_err());
}

#[test]
fn death_successor_welcome_and_disconnect_retire_requests_and_plans() {
    let (mut s, mut peer) = setup(Generator);
    let stale = prepare(&s, SetEnabled(true)).unwrap();
    let plan = prepare(&s, SetEnabled(true)).unwrap();
    s.submit_utility(plan, 0., pitch()).unwrap();
    assert_eq!(peer.request().request_id, 1);
    let mut dead = snapshot(1);
    dead.hp = 0;
    dead.survival.as_mut().unwrap().life.died_at = Some(Default::default());
    dead.survival.as_mut().unwrap().death_cause = Some(DeathCause::Combat);
    peer.world(&mut s, dead);
    assert_eq!(s.utility_status(), &UtilityStatus::Idle);
    assert!(s.utility_target(0., pitch()).is_none());
    peer.world(&mut s, snapshot(2));
    assert_eq!(s.life_generation(), 2);
    assert!(s.submit_utility(stale, 0., pitch()).is_err());
    let next = prepare(&s, SetEnabled(true)).unwrap();
    assert_eq!(s.submit_utility(next, 0., pitch()), Ok(2));
    assert!(matches!(
        peer.outgoing.try_recv(),
        Ok(ClientMessage::Equipment(2, _))
    ));
    peer.login(&mut s, Generator);
    assert_eq!(s.utility_status(), &UtilityStatus::Idle);
    let stale = prepare(&s, SetEnabled(true)).unwrap();
    peer.login(&mut s, Generator);
    assert!(s.submit_utility(stale, 0., pitch()).is_err());
    let plan = prepare(&s, SetEnabled(true)).unwrap();
    assert_eq!(s.submit_utility(plan, 0., pitch()), Ok(3));
    peer.incoming
        .send(NetworkEvent::Disconnected("offline".into()))
        .unwrap();
    s.tick();
    assert_eq!(s.utility_status(), &UtilityStatus::Idle);
    assert!(s.utility_target(0., pitch()).is_none());
    assert!(s.connection.request_ids().is_none());
}

#[test]
fn reconnect_with_identical_owner_and_device_rejects_old_confirmation() {
    let (mut s, mut original) = setup(Generator);
    machine(&mut s).utility = Some(Fuel(21));
    let stale = prepare(&s, DiscardFuel).unwrap();
    let first = prepare(&s, SetEnabled(true)).unwrap();
    assert_eq!(s.submit_utility(first, 0., pitch()), Ok(1));
    assert_eq!(original.request().request_id, 1);
    s.disconnect();
    let mut peer = attach(&mut s, Generator);
    machine(&mut s).utility = Some(Fuel(21));
    assert!(s.submit_utility(stale, 0., pitch()).is_err());
    assert_eq!(s.utility_status(), &UtilityStatus::Idle);
    assert!(peer.outgoing.try_recv().is_err());
    let fresh = prepare(&s, DiscardFuel).unwrap();
    assert_eq!(s.submit_utility(fresh, 0., pitch()), Ok(1));
    assert_eq!(peer.request().request_id, 1);
    peer.reply(&mut s, 1, 1, true);
    assert!(matches!(s.utility_status(), UtilityStatus::Finished(v) if v.success));
}

#[test]
fn water_hints_share_real_tank_and_source_checks_including_unknown_columns() {
    let (mut s, _peer) = setup(WaterIntake);
    let water = |s: &Session| s.utility_hints(1).unwrap().water.unwrap();
    assert!(
        water(&s).contains("未接罐"),
        "Missing tank connection warning"
    );
    s.model
        .terrain
        .equipment
        .insert(2, device(2, Tank, [28, 20, 30]));
    assert!(
        water(&s).contains("未找到可用水源"),
        "Missing water source warning"
    );
    s.model.terrain.set([30, 19, 30], WATER);
    assert!(water(&s).contains("#2") && water(&s).contains("(30, 19, 30)"));
    let preview = device(1, WaterPurifier, [30, 20, 31]);
    assert!(
        s.utility_preview_hints(&preview)
            .unwrap()
            .water
            .unwrap()
            .contains("罐内原水"),
        "Missing tank water reading"
    );
    s.model
        .terrain
        .equipment
        .insert(3, device(3, Tank, [31, 20, 30]));
    assert!(water(&s).contains("多台"), "Missing ambiguous tank warning");
    s.model.terrain.equipment.remove(&3);
    s.model.terrain.unload_column([1, 2]);
    assert!(
        s.utility_preview_hints(&preview)
            .unwrap()
            .water
            .unwrap()
            .contains("未知"),
        "Missing unknown water status"
    );
}

#[test]
fn partial_wiring_distinguishes_multiple_networks_and_preserves_server_status() {
    let (mut s, _peer) = setup(Pump);
    machine(&mut s).reading = Some(EquipmentReading {
        temperature_k: None,
        pressure_pa: None,
        volume_m3: 0.,
        capacity_m3: 0.,
        flow_m3_s: 0.,
        status: "服务端已供电".into(),
        thermal: None,
    });
    let first = s.utility_hints(1).unwrap();
    assert!(
        first.server_status.as_deref() == Some("服务端已供电"),
        "Server power status changed"
    );
    assert!(
        first.power.contains("未见接线") && first.power.contains("范围外接线未知"),
        "Missing wiring or visibility warning"
    );
    let install = |s: &mut Session, id, kind, at| {
        s.model.terrain.equipment.insert(id, device(id, kind, at));
    };
    install(&mut s, 2, Cable, [29, 20, 30]);
    assert!(
        s.utility_hints(1).unwrap().power.contains("未见发电机"),
        "Unexpected visible generator"
    );
    install(&mut s, 3, Generator, [28, 20, 30]);
    assert!(
        s.utility_hints(1).unwrap().power.contains("#3 关闭 0 mJ"),
        "Wrong stopped generator reading"
    );
    let generator = s.model.terrain.equipment.get_mut(&3).unwrap();
    generator.enabled = true;
    generator.utility = Some(Fuel(123));
    assert!(
        s.utility_hints(1).unwrap().power.contains("#3 开启 123 mJ"),
        "Wrong running generator reading"
    );
    install(&mut s, 4, Cable, [31, 20, 30]);
    let ambiguous = s.utility_hints(1).unwrap();
    assert!(
        ambiguous.power.contains("相邻电缆 2 段") && ambiguous.power.contains("不同电网"),
        "Missing split network warning or wrong cable count"
    );
    install(&mut s, 5, Cable, [29, 21, 30]);
    install(&mut s, 6, Cable, [31, 21, 30]);
    let before = s.model.terrain.equipment.clone();
    let preview = s
        .utility_preview_hints(&device(1, Cable, [30, 21, 30]))
        .unwrap();
    assert!(
        preview.power.contains("#3 开启 123 mJ"),
        "Preview lost the active generator"
    );
    assert_eq!(s.model.terrain.equipment, before);
    assert_eq!(s.utility_hints(1).unwrap(), ambiguous);
    install(&mut s, 7, Cable, [30, 21, 30]);
    let connected = s.utility_hints(1).unwrap();
    assert!(
        connected.power.contains("#3 开启 123 mJ") && connected.power.contains("相邻电缆 3 段"),
        "Wrong generator reading or cable count"
    );
    assert_eq!(connected.server_status, first.server_status);
    s.model.calendar = Some((GameMode::Sandbox, Default::default()));
    assert!(
        s.utility_hints(1).unwrap().power.contains("测试动力"),
        "Missing test power hint"
    );
    *machine(&mut s) = device(1, Generator, [30, 20, 30]);
    assert!(s.utility_target(0., pitch()).is_none());
}
