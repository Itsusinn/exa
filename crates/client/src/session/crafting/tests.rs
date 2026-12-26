use super::*;
use crate::session::fixture::{self, login};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use tokio::sync::mpsc;

const PLANKS: &str = "exa:plank_from_oak_log";
const REPAIR: &str = "exa:repair_crowbar_small";

struct Wire {
    replies: Rc<RefCell<VecDeque<NetworkEvent>>>,
    outgoing: mpsc::Sender<ClientMessage>,
}
impl Transport for Wire {
    fn send(&self, message: ClientMessage) -> Result<(), String> {
        self.outgoing
            .try_send(message)
            .map_err(|error| error.to_string())
    }
    fn poll(&mut self) -> Option<NetworkEvent> {
        self.replies.borrow_mut().pop_front()
    }
}

struct Peer {
    replies: Rc<RefCell<VecDeque<NetworkEvent>>>,
    outgoing: mpsc::Receiver<ClientMessage>,
}
impl Peer {
    fn attach(session: &mut Session) -> Self {
        let (tx, outgoing) = mpsc::channel(1);
        let replies = Rc::new(RefCell::new(VecDeque::new()));
        session.attach_test_transport(Wire {
            replies: replies.clone(),
            outgoing: tx,
        });
        Self { replies, outgoing }
    }

    fn send(&self, session: &mut Session, messages: impl IntoIterator<Item = ServerMessage>) {
        self.replies
            .borrow_mut()
            .extend(messages.into_iter().map(NetworkEvent::Message));
        session.tick();
    }

    fn snapshot(&self, session: &mut Session, state: &Snapshot3d) {
        let message = fixture::message(session, state.clone());
        self.send(session, [message]);
        assert!(
            session.connected(),
            "Session check failed at ack {}",
            session.model.last_ack()
        );
    }

    fn request(&mut self) -> CraftRequest {
        let ClientMessage::Craft(r) = self.outgoing.try_recv().unwrap() else {
            panic!("expected craft")
        };
        r
    }
}

// The historical fixtures below deliberately continue after invalid
// owner updates. Keep that behavior confined to an unbound offline model.
fn legacy_login(session: &mut Session, messages: impl IntoIterator<Item = ServerMessage>) {
    assert!(session.model.online().is_none());
    for message in messages {
        if matches!(message, ServerMessage::Welcome3d { .. }) {
            session.reset_world();
        }
        session.model.apply(message);
    }
}

fn legacy_snapshot(session: &mut Session, snapshot: &Snapshot3d) {
    assert!(session.model.online().is_none());
    let previous = session.life_generation();
    session.model.apply_legacy_snapshot(snapshot.clone());
    session.observe_crafting(previous);
}

fn legacy_world() -> (Session, Peer) {
    let mut session = Session::default();
    let peer = Peer::attach(&mut session);
    legacy_login(&mut session, login());
    legacy_snapshot(&mut session, &state(1));
    assert!(session.craft_context().is_err());
    session.model.ready = true;
    assert!(session.craft_context().is_ok());
    (session, peer)
}

fn state(generation: u32) -> Snapshot3d {
    let mut inventory = PlayerInventory {
        revision: 10,
        ..Default::default()
    };
    for (i, (id, durability)) in [
        ("exa:wood", 0),
        ("exa:craft/scrap", 0),
        ("exa:craft/stone_hammer", 40),
        (CROWBAR, 20),
    ]
    .into_iter()
    .enumerate()
    {
        inventory.slots[i] = Some(InventoryEntry {
            item_id: id.into(),
            quantity: 1,
            instance: (durability > 0).then_some(ItemInstance {
                uuid: [i as u8; 16],
                durability,
            }),
        });
    }
    Snapshot3d {
        survival: Some(Box::new(SurvivalSnapshot {
            utility: None,
            craft: Some(CraftView {
                progression: Progression::new(generation).unwrap(),
                active: None,
                request_id: 0,
                result: None,
            }),
            life: CharacterLife {
                generation,
                died_at: None,
            },
            death_cause: None,
            needs: Default::default(),
            remains: vec![],
        })),
        seq: 0,
        body: Body {
            grounded: true,
            position: [20., 2., 20.],
            ..Default::default()
        },
        flying: false,
        actors: vec![],
        items: vec![],
        hp: 100,
        inventory,
        log: vec![],
        container: None,
        container_error: String::new(),
    }
}

fn view(s: &mut Snapshot3d) -> &mut CraftView {
    s.survival.as_mut().unwrap().craft.as_mut().unwrap()
}

fn event(s: &mut Snapshot3d, request_id: u64, status: CraftStatus) {
    let v = view(s);
    v.request_id = v.request_id.max(request_id);
    v.result = Some(CraftResult {
        request_id,
        status,
        message: format!("{status:?}"),
    });
}

fn started() -> Snapshot3d {
    let mut s = state(1);
    event(&mut s, 1, CraftStatus::Success);
    view(&mut s).active = Some(CraftActionView {
        action_id: 1,
        recipe_id: PLANKS.into(),
        target_slot: None,
        total_ticks: 60,
        remaining_ticks: 59,
    });
    s
}

fn world() -> (Session, Peer) {
    let mut session = Session::default();
    let peer = Peer::attach(&mut session);
    peer.send(&mut session, login());
    peer.snapshot(&mut session, &state(1));
    assert!(session.craft_context().is_err());
    peer.send(&mut session, fixture::chunks([1, 1], 1));
    peer.snapshot(&mut session, &state(1));
    assert!(session.craft_context().is_ok());
    (session, peer)
}

#[test]
fn catalog_is_joined_once_to_the_received_items_only_in_survival_login_order() {
    let [welcome, clock, items, recipes] = login();
    let ServerMessage::RecipeCatalog(mut bad) = recipes.clone() else {
        unreachable!()
    };
    bad.practice.pop();
    let damaged = ServerMessage::RecipeCatalog(bad);
    let mut m = Client3d::default();
    for messages in [
        vec![
            welcome.clone(),
            clock.clone(),
            recipes.clone(),
            items.clone(),
        ],
        vec![
            welcome.clone(),
            items.clone(),
            clock.clone(),
            recipes.clone(),
        ],
        vec![
            recipes.clone(),
            welcome.clone(),
            clock.clone(),
            items.clone(),
        ],
        vec![
            welcome.clone(),
            clock.clone(),
            items.clone(),
            damaged.clone(),
        ],
    ] {
        for message in messages {
            m.apply(message);
        }
        m.apply_legacy_snapshot(state(1));
        assert!(m.recipe_table().is_err() && m.craft_view().is_none());
    }
    for message in [welcome.clone(), clock.clone(), items.clone()] {
        m.apply(message);
    }
    m.apply_legacy_snapshot(state(1));
    m.apply(recipes.clone());
    m.apply_legacy_snapshot(state(1));
    assert!(m.recipe_table().is_err() && m.craft_view().is_none());
    let ServerMessage::ItemCatalog(full) = &items else {
        unreachable!()
    };
    let incomplete = ItemRegistry::try_from(
        full.iter()
            .filter(|d| d.id != "exa:craft/scrap")
            .cloned()
            .collect::<Vec<_>>(),
    )
    .unwrap();
    for message in [
        welcome.clone(),
        clock,
        ServerMessage::ItemCatalog(incomplete),
        recipes.clone(),
    ] {
        m.apply(message);
    }
    assert!(m.recipe_table().unwrap_err().contains("exa:craft/scrap"));
    for message in login() {
        m.apply(message);
    }
    let table = m.recipe_table().unwrap().clone();
    assert_eq!(table.iter().len(), 38);
    let mut alternate = RecipeCatalog::from(&table);
    let id = alternate.definitions.pop().unwrap().id;
    alternate.practice.retain(|row| row.recipe_id != id);
    for message in [
        damaged,
        ServerMessage::RecipeCatalog(alternate),
        items.clone(),
    ] {
        m.apply(message);
    }
    assert_eq!(m.recipe_table(), Ok(&table));
    let mut session = Session::default();
    let mut peer = Peer::attach(&mut session);
    legacy_login(
        &mut session,
        [
            welcome,
            ServerMessage::ClockSync {
                mode: GameMode::Sandbox,
                clock: Default::default(),
            },
            items,
            recipes,
        ],
    );
    legacy_snapshot(&mut session, &state(1));
    session.model.ready = true;
    assert!(session.craft_context().is_err() && session.recipe_table().is_err());
    assert!(session.model.survival.is_none() && peer.outgoing.try_recv().is_err());
    session.load_demo();
    assert!(session.craft_context().is_err());
    assert!(session.model.item_registry.is_some() && session.recipe_table().is_err());
}

#[test]
fn full_queue_needs_and_craft_have_independent_commits_and_bounded_numbers() {
    let (mut session, mut peer) = world();
    let ctx = session.craft_context().unwrap();
    assert!(session.needs(NeedsAction::Claim));
    assert!(matches!(
        session.select_profession(&ctx, Profession::Medic),
        Err(CraftFailure::Transport(_))
    ));
    assert_eq!(session.craft_pending(), None);
    assert!(matches!(
        peer.outgoing.try_recv().unwrap(),
        ClientMessage::Needs(NeedsRequest { request_id: 1, .. })
    ));
    assert_eq!(session.select_profession(&ctx, Profession::Medic), Ok(1));
    assert_eq!(session.craft_pending(), Some(1));
    assert_eq!(session.craft_view().unwrap().progression.profession(), None);
    assert_eq!(
        session.select_profession(&ctx, Profession::Medic),
        Err(CraftFailure::Pending)
    );
    let r = peer.request();
    assert_eq!(
        (r.player_id, r.generation, r.revision, r.request_id),
        (7, 1, 10, 1)
    );
    assert_eq!(
        r.action,
        CraftAction::SelectProfession {
            profession: Profession::Medic
        }
    );
    let mut s = state(1);
    peer.snapshot(&mut session, &s);
    assert_eq!(session.craft_pending(), Some(1));
    view(&mut s)
        .progression
        .select_profession(Profession::Medic);
    event(&mut s, 1, CraftStatus::Success);
    peer.snapshot(&mut session, &s);
    assert_eq!(session.craft_pending(), None);
    assert_eq!(
        session
            .craft_view()
            .unwrap()
            .progression
            .experience(Skill::FirstAid),
        10
    );
    assert_eq!(session.connection.request_ids().unwrap().needs.last(), 1);
    event(&mut s, i64::MAX as u64, CraftStatus::Rejected);
    peer.snapshot(&mut session, &s);
    let plan = session
        .preflight_craft(&session.craft_context().unwrap(), PLANKS, None)
        .unwrap();
    assert!(session.start_craft(&plan).is_err());
    assert!(peer.outgoing.try_recv().is_err());
}

#[test]
fn succession_resets_only_crafting_after_independent_authoritative_watermarks() {
    let (mut session, mut peer) = world();
    let mut owner = state(1);
    event(&mut owner, 8, CraftStatus::Rejected);
    owner.survival.as_mut().unwrap().utility = Some(UtilityResult {
        request_id: 13,
        id: 1,
        success: false,
        message: "rejected".into(),
    });
    peer.snapshot(&mut session, &owner);
    let context = session.craft_context().unwrap();
    assert_eq!(
        session.select_profession(&context, Profession::Medic),
        Ok(9)
    );
    assert_eq!(peer.request().request_id, 9);
    assert!(session.needs(NeedsAction::Claim));
    assert!(matches!(
        peer.outgoing.try_recv(),
        Ok(ClientMessage::Needs(NeedsRequest { request_id: 1, .. }))
    ));
    peer.snapshot(&mut session, &fixture::dead(owner));
    assert_eq!(session.craft_pending(), None);
    let ids = session.connection.request_ids().unwrap();
    assert_eq!((ids.craft.last(), ids.utility.last()), (9, 13));

    peer.snapshot(&mut session, &state(2));
    let context = session.craft_context().unwrap();
    assert_eq!(
        session.select_profession(&context, Profession::Medic),
        Ok(1)
    );
    let request = peer.request();
    assert_eq!((request.generation, request.request_id), (2, 1));
    let ids = session.connection.request_ids().unwrap();
    assert_eq!((ids.utility.last(), ids.needs.last()), (13, 1));
}

#[test]
fn preflight_pins_slot_instance_revision_and_life_without_mutating_the_bag() {
    let (mut session, mut peer) = world();
    let ctx = session.craft_context().unwrap();
    assert_eq!(
        session.preflight_craft(&ctx, REPAIR, None).unwrap_err(),
        CraftFailure::Practice(PracticeError::Craft(CraftError::InvalidTarget))
    );
    assert!(session.preflight_craft(&ctx, REPAIR, Some(0)).is_err());
    assert!(session.preflight_craft(&ctx, PLANKS, Some(3)).is_err());
    let plan = session.preflight_craft(&ctx, REPAIR, Some(3)).unwrap();
    assert_eq!(
        (plan.preview.duration_ticks, plan.preview.skill),
        (60, Skill::Mechanics)
    );
    let mut s = state(1);
    s.inventory.slots[3]
        .as_mut()
        .unwrap()
        .instance
        .as_mut()
        .unwrap()
        .uuid = [9; 16];
    peer.snapshot(&mut session, &s);
    assert_eq!(session.start_craft(&plan), Err(CraftFailure::Stale));
    s.inventory.revision += 1;
    peer.snapshot(&mut session, &s);
    assert_eq!(session.start_craft(&plan), Err(CraftFailure::Stale));
    assert!(session.preflight_craft(&ctx, REPAIR, Some(3)).is_err());
    assert!(peer.outgoing.try_recv().is_err());
    let plan = session
        .preflight_craft(&session.craft_context().unwrap(), REPAIR, Some(3))
        .unwrap();
    assert_eq!(session.start_craft(&plan), Ok(1));
    assert_eq!(session.model.inventory, s.inventory);
    let r = peer.request();
    assert_eq!(r.revision, 11);
    assert_eq!(
        r.action,
        CraftAction::Start {
            recipe_id: REPAIR.into(),
            target_slot: Some(3)
        }
    );
    session.edit_block(0., 0., false);
    assert_eq!(peer.request().action, CraftAction::Cancel { action_id: 1 });
    assert_eq!(session.craft_pending(), Some(2));
}

#[test]
fn unchanged_input_ack_allows_progress_rejection_and_earlier_completion() {
    let (mut session, mut peer) = legacy_world();
    let plan = session
        .preflight_craft(&session.craft_context().unwrap(), PLANKS, None)
        .unwrap();
    assert_eq!(session.start_craft(&plan), Ok(1));
    peer.request();
    let mut s = started();
    legacy_snapshot(&mut session, &s);
    assert_eq!(session.craft_pending(), None);
    let ctx = session.craft_context().unwrap();
    assert_eq!(session.cancel_craft(&ctx, 2), Err(CraftFailure::Stale));
    session.edit_block(0., 0., true);
    assert_eq!(peer.request().action, CraftAction::Cancel { action_id: 1 });
    assert_eq!(session.craft_pending(), Some(2));
    event(&mut s, 2, CraftStatus::Rejected);
    for remaining in [32, 1] {
        view(&mut s).active.as_mut().unwrap().remaining_ticks = remaining;
        legacy_snapshot(&mut session, &s);
        assert_eq!(session.craft_pending(), None);
        assert_eq!(
            session
                .craft_view()
                .unwrap()
                .active
                .as_ref()
                .unwrap()
                .remaining_ticks,
            remaining
        );
    }
    view(&mut s).active = None;
    view(&mut s).progression.practice(Skill::Carpentry, 2);
    event(&mut s, 1, CraftStatus::Success);
    s.inventory.revision += 1;
    legacy_snapshot(&mut session, &s);
    let done = session.craft_view().unwrap();
    assert_eq!(
        (done.request_id, done.result.as_ref().unwrap().request_id),
        (2, 1)
    );
    assert!(done.active.is_none());
    let finished = done.clone();
    event(&mut s, 2, CraftStatus::Rejected);
    legacy_snapshot(&mut session, &s);
    assert_eq!(session.craft_view(), Some(&finished));
    assert_eq!(
        session.select_profession(&session.craft_context().unwrap(), Profession::Mechanic),
        Ok(3)
    );
}

fn malformed(bad: usize) -> Snapshot3d {
    let mut s = started();
    s.seq = 1;
    s.hp = 41;
    let v = view(&mut s);
    let a = v.active.as_mut().unwrap();
    match bad {
        0 => a.action_id = 2,
        1 => a.remaining_ticks = 0,
        2 => a.remaining_ticks = 61,
        3 => a.recipe_id = "exa:missing".into(),
        4 => a.target_slot = Some(36),
        5 => v.progression = Progression::new(2).unwrap(),
        6 => v.result.as_mut().unwrap().request_id = 2,
        7 => v.request_id = 0,
        8 => a.total_ticks = 99,
        _ => s.survival = None,
    }

    s
}

#[test]
fn malformed_owner_state_cannot_retire_input_or_replace_an_active_snapshot() {
    let (mut session, mut peer) = legacy_world();
    let mut invalid = started();
    invalid.inventory.slots[0] = None;
    legacy_snapshot(&mut session, &invalid);
    assert_eq!(session.craft_view().unwrap().request_id, 0);
    assert_eq!(session.model.inventory, state(1).inventory);
    legacy_snapshot(&mut session, &started());
    session.input(PlayerInput::default());
    assert!(matches!(
        peer.outgoing.try_recv(),
        Ok(ClientMessage::Input3d { seq: 1, .. })
    ));
    let before = session.craft_view().unwrap().clone();
    for bad in 0..10 {
        let s = malformed(bad);
        legacy_snapshot(&mut session, &s);
        assert_eq!(session.craft_view(), Some(&before));
        assert_eq!(session.model.pending.len(), 1);
        assert_eq!(session.model.hp, 100);
    }
    let mut ok = started();
    ok.seq = 1;
    legacy_snapshot(&mut session, &ok);
    assert!(session.model.pending.is_empty());
}

#[test]
fn death_successor_repeated_welcome_and_disconnect_expire_ui_handles() {
    let (mut session, mut peer) = legacy_world();
    let ctx = session.craft_context().unwrap();
    let plan = session.preflight_craft(&ctx, PLANKS, None).unwrap();
    assert_eq!(session.start_craft(&plan), Ok(1));
    peer.request();
    let mut dead = started();
    dead.hp = 0;
    dead.survival.as_mut().unwrap().life.died_at = Some(Default::default());
    legacy_snapshot(&mut session, &dead);
    let v = session.craft_view().unwrap();
    assert!(v.active.is_none() && v.result.is_none());
    assert!(session.craft_context().is_err() && session.start_craft(&plan).is_err());
    assert_eq!(session.craft_pending(), None);
    legacy_snapshot(&mut session, &state(1));
    assert!(session.model.dead());
    legacy_snapshot(&mut session, &state(2));
    legacy_snapshot(&mut session, &started());
    assert_eq!(session.life_generation(), 2);
    assert!(session.craft_view().unwrap().result.is_none());
    assert_eq!(session.start_craft(&plan), Err(CraftFailure::Stale));
    assert_eq!(
        session.select_profession(&ctx, Profession::Medic),
        Err(CraftFailure::Stale)
    );
    let next = session.craft_context().unwrap();
    assert_eq!(session.select_profession(&next, Profession::Medic), Ok(1));
    peer.request();
    legacy_login(&mut session, [login()[0].clone()]);
    assert!(
        session.recipe_table().is_err()
            && session.craft_view().is_none()
            && session.craft_pending().is_none()
    );
    legacy_snapshot(&mut session, &started());
    assert!(session.model.survival.is_none());
    legacy_login(&mut session, login().into_iter().skip(1));
    legacy_snapshot(&mut session, &state(2));
    session.model.ready = true;
    assert_eq!(
        session.select_profession(&next, Profession::Medic),
        Err(CraftFailure::Stale)
    );
    let fresh = session.craft_context().unwrap();
    assert_eq!(session.select_profession(&fresh, Profession::Medic), Ok(2));
    peer.request();
    peer.replies
        .borrow_mut()
        .push_back(NetworkEvent::Disconnected("closed".into()));
    session.tick();
    assert!(
        !session.connected()
            && session.recipe_table().is_err()
            && session.craft_view().is_none()
            && session.craft_pending().is_none()
    );
    let peer = Peer::attach(&mut session);
    peer.send(
        &mut session,
        login().into_iter().chain(fixture::chunks([1, 1], 1)),
    );
    peer.snapshot(&mut session, &state(2));
    assert!(session.model.ready);
    assert_eq!(
        session.select_profession(&fresh, Profession::Medic),
        Err(CraftFailure::Stale)
    );
    assert_eq!(
        session.select_profession(&session.craft_context().unwrap(), Profession::Medic),
        Ok(1)
    );
}

fn disconnect_on(session: &mut Session, peer: &Peer, bad: ServerMessage, reason: &str) {
    peer.send(session, [bad, login()[0].clone()]);
    assert!(!session.connected() && !session.model.ready);
    assert!(
        session.status.contains(reason),
        "Unexpected disconnect reason"
    );
    assert!(session.craft_view().is_none() && session.craft_pending().is_none());
    assert_eq!(session.model.last_ack(), 0);
    assert_eq!(session.model.player_id, 0);
    assert_eq!(peer.replies.borrow().len(), 1);
}

#[test]
fn online_invalid_owner_and_missing_ingredients_disconnect_before_next_welcome() {
    let (mut session, peer) = world();
    let mut invalid = started();
    invalid.inventory.slots[0] = None;
    let bad = fixture::message(&session, invalid);
    disconnect_on(&mut session, &peer, bad, "Survival");
    for case in 0..10 {
        let (mut session, mut peer) = world();
        peer.snapshot(&mut session, &started());
        session.input(PlayerInput::default());
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Input3d { seq: 1, .. })
        ));
        assert_eq!(session.model.pending.len(), 1);
        let bad = fixture::message(&session, malformed(case));
        disconnect_on(&mut session, &peer, bad, "Survival");
    }
}

#[test]
fn online_same_ack_can_finish_earlier_work_but_cannot_rewrite_an_idle_event() {
    let (mut session, mut peer) = world();
    let plan = session
        .preflight_craft(&session.craft_context().unwrap(), PLANKS, None)
        .unwrap();
    assert_eq!(session.start_craft(&plan), Ok(1));
    peer.request();
    let mut s = started();
    peer.snapshot(&mut session, &s);
    assert_eq!(session.craft_pending(), None);
    session.edit_block(0., 0., true);
    assert_eq!(peer.request().request_id, 2);
    event(&mut s, 2, CraftStatus::Rejected);
    view(&mut s).active.as_mut().unwrap().remaining_ticks = 1;
    peer.snapshot(&mut session, &s);
    assert_eq!(session.craft_pending(), None);
    view(&mut s).active = None;
    event(&mut s, 1, CraftStatus::Success);
    s.inventory.revision += 1;
    peer.snapshot(&mut session, &s);
    assert_eq!(session.model.last_ack(), 0);
    assert_eq!(
        session.craft_view(),
        s.survival.as_ref().unwrap().craft.as_ref()
    );
    event(&mut s, 2, CraftStatus::Rejected);
    let bad = fixture::message(&session, s);
    disconnect_on(&mut session, &peer, bad, "Survival");
}

#[test]
fn online_relogin_keeps_sent_watermark_but_invalidates_the_original_context() {
    let (mut session, mut peer) = world();
    let original = session.craft_context().unwrap();
    assert_eq!(
        session.select_profession(&original, Profession::Medic),
        Ok(1)
    );
    peer.request();
    peer.send(
        &mut session,
        login().into_iter().chain(fixture::chunks([1, 1], 1)),
    );
    assert!(session.craft_pending().is_none());
    peer.snapshot(&mut session, &state(1));
    assert_eq!(
        session.select_profession(&original, Profession::Medic),
        Err(CraftFailure::Stale)
    );
    assert_eq!(
        session.select_profession(&session.craft_context().unwrap(), Profession::Medic),
        Ok(2)
    );
    assert_eq!(peer.request().request_id, 2);
}

#[test]
fn online_wrong_life_and_out_of_order_catalogs_are_fatal() {
    for successor in [false, true] {
        let (mut session, peer) = world();
        peer.snapshot(&mut session, &fixture::dead(started()));
        assert!(session.model.dead());
        if successor {
            peer.snapshot(&mut session, &state(2));
        }
        let bad = fixture::message(&session, state(1));
        disconnect_on(&mut session, &peer, bad, "Survival");
    }
    let (mut session, peer) = world();
    peer.send(&mut session, [login()[0].clone()]);
    let early = fixture::message(&session, started());
    disconnect_on(&mut session, &peer, early, "Login");
    let [welcome, clock, items, recipes] = login();
    let ServerMessage::RecipeCatalog(mut bad) = recipes.clone() else {
        unreachable!()
    };
    bad.practice.pop();
    for (valid, invalid) in [
        (vec![welcome.clone(), clock.clone()], recipes.clone()),
        (vec![welcome.clone()], items.clone()),
        (
            vec![welcome.clone(), clock.clone(), items.clone()],
            ServerMessage::RecipeCatalog(bad),
        ),
        (
            vec![
                welcome.clone(),
                ServerMessage::ClockSync {
                    mode: GameMode::Sandbox,
                    clock: Default::default(),
                },
                items.clone(),
            ],
            recipes.clone(),
        ),
    ] {
        let mut session = Session::default();
        let peer = Peer::attach(&mut session);
        peer.send(&mut session, valid);
        disconnect_on(&mut session, &peer, invalid, "Login");
    }
}
