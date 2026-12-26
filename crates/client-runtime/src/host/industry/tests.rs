use super::*;
use crate::input::{Button, Context, Edge, Event, Input, Mode, World};
use exa_protocol::{InventoryEntry, PipeAnchor, AIR, GRASS};
use exa_simulation::pipe_route;

mod online;

fn stack(kind: Kind, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: kind.item_id().into(),
        quantity,
        instance: None,
    }
}

const AIM: View = View {
    yaw: 0.,
    pitch: -0.55,
};

fn scene(kind: Kind) -> Host {
    let mut h = Host::default();
    let m = &mut h.session.model;
    m.ready = true;
    m.inventory.slots[0] = Some(stack(kind, 1));
    m.body.position = [5.5, 3., 8.5];
    assert!(m.terrain.apply_chunk([0; 3], &[AIR; 4096]));
    for z in 0..16 {
        for x in 0..16 {
            m.terrain.set([x, 2, z], GRASS);
        }
    }
    h
}

#[test]
fn preview_follows_shared_rotation_and_configured_geometry() {
    for (kind, count) in [
        (Kind::Tee, 12),
        (Kind::Pipe, 3),
        (Kind::Valve, 3),
        (Kind::Pump, 3),
        (Kind::PipeRack, 2),
        (Kind::Tank, 1),
    ] {
        let mut h = scene(kind);
        for i in 0..=count {
            let frame = h.build_view(AIM);
            let expected = if kind == Kind::PipeRack {
                i % count * 2
            } else {
                i % count
            };
            assert_eq!(frame.axis, expected);
            let d = frame.preview.unwrap().device;
            assert_eq!((d.kind, d.axis), (kind, expected));
            rotate(&mut h.session);
        }
    }
    let mut h = scene(Kind::Column);
    assert!(h.build_view(AIM).preview.is_none());
    let design = ColumnDesign::default();
    let a = h.build_view(AIM).use_column(design.clone()).unwrap();
    assert!(a.accepts(Panel::Build) && a.accepts(Panel::Design));
    a.apply(&h.build_view(AIM).stamp, &mut h.session).unwrap();
    let d = h.build_view(AIM).preview.unwrap().device;
    assert_eq!(d.size(), design.size());
    assert_eq!(d.column_design, Some(design));
}

#[test]
fn switching_from_tee_to_rack_keeps_only_raw_axis_two() {
    let mut h = scene(Kind::Tee);
    for raw in [1, 2, 5, 11] {
        h.session.model.inventory.slots[0] = Some(stack(Kind::Tee, 1));
        h.session.equipment_axis = raw;
        assert_eq!(h.build_view(AIM).axis, raw);
        h.session.model.inventory.slots[0] = Some(stack(Kind::PipeRack, 1));
        let rack = h.build_view(AIM);
        let expected = if raw == 2 { 2 } else { 0 };
        assert_eq!(rack.axis, expected);
        assert_eq!(rack.preview.unwrap().device.axis, expected);
        rotate(&mut h.session);
        assert_eq!(h.build_view(AIM).axis, 2 - expected);
    }
}

#[test]
fn actor_occlusion_hides_device_captions_without_changing_build_previews() {
    use crate::inventory::Target;
    let mut h = scene(Kind::Pipe);
    let mut pipe = h.build_view(AIM).preview.unwrap().device;
    pipe.id = 52;
    pipe.revision = 8;
    pipe.axis = 1;
    pipe.origin = [5, 4, 6];
    let view = View { yaw: 0., pitch: 0. };
    h.session.model.terrain.equipment.insert(pipe.id, pipe);
    let read = |h: &Host| Crosshair::read(&h.session.model, view, false).unwrap();
    h.session.model.actors.push(exa_protocol::Actor3d {
        id: 1 << 31,
        kind: 1,
        position: [5.5, 3., 5.5],
        yaw: 0.,
        hp: 21,
        max_hp: 30,
    });
    let aim = read(&h);
    assert_eq!(
        aim.target,
        Some(Target::Equipment {
            id: 52,
            revision: 8
        })
    );
    assert_eq!(aim.actor, None);
    h.session.model.actors[0].position[2] = 7.5;
    let near = read(&h);
    assert_eq!(near.target, None);
    assert!(matches!(near.actor, Some(ActorHint::Zombie { hp: 21, .. })));
    let cached = h.build_at(view, near.static_surface);
    let original = h.build_view(view);
    assert_eq!(cached.target, original.target);
    assert_eq!(
        cached.preview.unwrap().device,
        original.preview.unwrap().device
    );
    h.session.model.actors.clear();
    h.session.model.terrain.set([5, 4, 7], exa_protocol::STONE);
    assert_eq!(read(&h).target, None);
    h.session.model.terrain.set([5, 4, 7], exa_protocol::AIR);
    assert_eq!(read(&h).target, aim.target);
    h.session.model.terrain.equipment.remove(&52);
    assert_eq!(read(&h).target, None);
}

#[test]
fn tank_ticket_pins_scope_slot_bag_aim_and_target_revision() {
    let mut h = scene(Kind::Vessel);
    let size = TankSize {
        diameter: 6,
        height: 12,
    };
    let mut d = h.build_view(AIM).preview.unwrap().device;
    d.id = 35;
    d.revision = 7;
    h.session.model.terrain.equipment.insert(35, d);
    let displayed = h.build_view(AIM);
    assert_eq!(displayed.target.unwrap().id, 35);
    for (diameter, height) in [(1, 3), (7, 3), (2, 2), (2, 13)] {
        let invalid = TankSize { diameter, height };
        assert!(displayed.set_tank(invalid).is_none());
        assert_eq!(capacity_m3(invalid), None);
    }
    let apply = displayed.set_tank(size).unwrap();
    assert!(apply.accepts(Panel::Build) && !apply.accepts(Panel::Design));
    let column = displayed.use_column(ColumnDesign::default()).unwrap();
    assert!(column.accepts(Panel::Design) && !column.accepts(Panel::Build));
    let reject = |h: &mut Host, view| {
        let current = h.build_view(view).stamp;
        assert_eq!(
            apply.clone().apply(&current, &mut h.session),
            Err(CommandError::Stale)
        );
        assert_eq!(h.session.tank_size, TankSize::default());
    };
    reject(&mut h, View::default());
    h.session.model.inventory.slots[1] = Some(stack(Kind::Vessel, 1));
    h.session.model.inventory.selected = 1;
    reject(&mut h, AIM);
    h.session.model.inventory.selected = 0;
    h.session.model.inventory.slots[0] = Some(stack(Kind::Tank, 1));
    reject(&mut h, AIM);
    h.session.model.inventory.slots[0] = Some(stack(Kind::Vessel, 1));
    h.session.model.inventory.revision += 1;
    reject(&mut h, AIM);
    h.session.model.inventory.revision -= 1;
    h.session
        .model
        .terrain
        .equipment
        .get_mut(&35)
        .unwrap()
        .revision += 1;
    reject(&mut h, AIM);
    h.session
        .model
        .terrain
        .equipment
        .get_mut(&35)
        .unwrap()
        .revision -= 1;
    h.release_controls();
    reject(&mut h, AIM);
    h.session.model.terrain.equipment.clear();
    let frame = h.build_view(AIM);
    let current = frame.stamp.clone();
    frame
        .set_tank(size)
        .unwrap()
        .apply(&current, &mut h.session)
        .unwrap();
    let p = h.build_view(AIM).preview.unwrap();
    assert_eq!(p.device.size(), size.size());
    assert_eq!(
        capacity_m3(size),
        Some(presentation::tank_capacity_m3(&p.device))
    );
    assert!(p.blocked.is_some());
}

#[test]
fn same_batch_routing_and_invalidation_need_no_draw_or_tick() {
    let mut h = scene(Kind::Pipe);
    let mut input = Input::new(Mode::Virtual);
    let mut context = Context {
        world: Some(World::default()),
        focused: true,
        ..Default::default()
    };
    let _ = input.sync(context);
    let click = |input: &mut Input, b| {
        let out = input.event(Event::Button(b, Edge::Press), false);
        let _ = input.event(Event::Button(b, Edge::Release), false);
        out.command
    };
    assert_eq!(click(&mut input, Button::Left), None);
    h.industry.toggle(&mut h.session);
    h.sync_route(&mut input, &mut context);
    assert_eq!(click(&mut input, Button::Left), None);
    assert_eq!(click(&mut input, Button::Right), Some(Key::PipePoint));
    h.session.model.inventory.slots[1] = Some(stack(Kind::Pipe, 2));
    h.session.model.inventory.selected = 1;
    h.sync_route(&mut input, &mut context);
    assert!(!h.session.pipe_mode());
    assert_eq!(click(&mut input, Button::Right), Some(Key::Place));
    h.industry.toggle(&mut h.session);
    h.cancel_route();
    h.industry.queued_slot(0);
    assert!(!h.industry.selection_ready(&h.session));
    assert!(!h.session.pipe_mode());
    h.session.model.inventory.selected = 0;
    assert!(h.industry.selection_ready(&h.session));
    h.industry.toggle(&mut h.session);
    h.release_controls();
    assert!(!h.session.pipe_mode());
    assert!(h.industry(AIM).is_none());
    assert_eq!(
        h.industry_key(AIM, Key::Rotate),
        Err(CommandError::Unavailable)
    );
}

#[test]
fn rejected_slot_does_not_block_edits_or_replace_an_earlier_request() {
    let mut h = scene(Kind::Pipe);
    h.industry.toggle(&mut h.session);
    // Without transport, enqueue fails through the real selection and cancellation paths.
    let result = h.select_slot(4);
    assert!(!h.session.pipe_mode());
    assert!(
        h.industry.selection_ready(&h.session),
        "failed slot selection blocked editing"
    );
    assert_eq!(result, Err(CommandError::Unavailable));

    h.industry.queued_slot(2);
    assert_eq!(h.select_slot(5), Err(CommandError::Unavailable));
    assert!(!h.industry.selection_ready(&h.session));
    h.session.model.inventory.selected = 2;
    assert!(h.industry.selection_ready(&h.session));
}

#[test]
fn failed_second_choice_keeps_use_and_wheel_on_the_last_queued_slot() {
    use crate::input::Key as Physical;
    let mut h = scene(Kind::Pipe);
    let mut input = Input::new(Mode::Virtual);
    let _ = input.sync(Context {
        focused: true,
        world: Some(World {
            life_generation: 1,
            ..World::default()
        }),
        ..Default::default()
    });
    let _ = input.event(Event::Button(Button::Left, Edge::Press), false);
    let tap = |input: &mut Input, physical| {
        let key = |edge| Event::Key {
            physical,
            logical: physical,
            edge,
            modifiers: Default::default(),
        };
        let command = input.event(key(Edge::Press), false).command;
        let _ = input.event(key(Edge::Release), false);
        command
    };
    assert_eq!(
        tap(&mut input, Physical::Digit(3)),
        Some(Key::SelectSlot(2))
    );
    h.industry.queued_slot(2);
    assert_eq!(
        tap(&mut input, Physical::Digit(6)),
        Some(Key::SelectSlot(5))
    );
    assert_eq!(h.select_slot(5), Err(CommandError::Unavailable));
    h.sync_slot(&mut input);
    assert_eq!(tap(&mut input, Physical::U), Some(Key::UseSlot(2)));
    assert_eq!(
        input.event(Event::Wheel(-1.), false).command,
        Some(Key::SelectSlot(3))
    );
    // An earlier slot snapshot cannot roll back U after consecutive successful selections.
    h.industry.queued_slot(3);
    h.session.model.inventory.selected = 2;
    h.industry.refresh(&h.session, None);
    assert!(!h.industry.selection_ready(&h.session));
    h.sync_slot(&mut input);
    assert_eq!(tap(&mut input, Physical::U), Some(Key::UseSlot(3)));
    h.session.model.inventory.selected = 3;
    h.industry.refresh(&h.session, None);
    assert!(h.industry.selection_ready(&h.session));
}

#[test]
fn handoff_death_and_new_session_clear_drafts_and_old_tickets() {
    let mut h = scene(Kind::Pipe);
    let old = h.scope;
    h.industry.toggle(&mut h.session);
    // Seat waiting ended on receipt this frame. Drop the tool during the transition.
    h.advance(h.boundary(), true, 0., None);
    assert_ne!(old, h.scope);
    assert!(!h.session.pipe_mode());
    h.industry.toggle(&mut h.session);
    h.session.model.hp = 0;
    assert!(!h.refresh_route(AIM));
    h.session.model.hp = 100;
    h.industry.toggle(&mut h.session);
    let before = h.boundary();
    let stale = h.scope;
    h.session.generation += 1;
    h.advance(before, false, 0., None);
    assert!(!h.session.pipe_mode());
    assert!(h.build_view(AIM).route.receipt.is_none());
    assert_eq!(
        h.dispatch(stale, crate::Command::SelectSlot(0)),
        Err(CommandError::Stale)
    );
}

#[test]
fn shared_planner_projects_elbows_materials_ports_and_stale_endpoints() {
    let mut h = scene(Kind::Pipe);
    let mut d = h.build_view(AIM).preview.unwrap().device;
    let s = &mut h.session;
    let mut put = |id, origin, port| {
        d.id = id;
        d.origin = origin;
        s.model.terrain.equipment.insert(id, d.clone());
        PipeAnchor {
            id,
            revision: d.revision,
            port,
        }
    };
    let a = put(1, [1, 3, 5], 1);
    let b = put(2, [5, 4, 5], 0);
    let grid = &s.model.terrain;
    let cells = pipe_route::plan(grid, a, b).unwrap();
    let ends = pipe_route::validate(grid, a, b, &cells).unwrap();
    h.industry.toggle(s);
    s.pipe_plan = cells.into_iter().zip(ends).collect();
    s.pipe_target = Some(b);
    let route = h.industry.route(s);
    assert!(route.elbows >= 2);
    assert!(
        route.message.contains("管道不足"),
        "Missing pipe shortage notice"
    );
    assert_eq!(route.target.unwrap().position, [5., 4.5, 5.5]);
    assert!(!route.can_submit());
    s.model.inventory.slots[15] = Some(stack(Kind::Pipe, 16));
    assert_eq!(h.industry.route(s).held, 17);
    s.model.terrain.equipment.get_mut(&2).unwrap().revision += 1;
    assert!(h.industry.route(s).target.is_none());
    h.cancel_route();
    let route = h.build_view(AIM).route;
    assert!(!route.active && route.cells.is_empty() && route.target.is_none());
}
