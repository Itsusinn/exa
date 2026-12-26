use super::*;
use crate::ground::{Ground, Work as GroundWork};
use exa_native_client::industry::{Anchor, Operation, Preview, Request, Route};
use exa_native_client::{input::Mode, settings::Mode as Launch, settings::Startup};
use exa_protocol::{
    EquipmentReading, GroundItem3d, PipeAnchor, RemainsView, ServerMessage, UtilityInventory, AIR,
    BANDAGE, FIELD_SUPPLIES, MAX_EQUIPMENT,
};
use fixture::World;
use std::time::Instant;

// Reuse ground item login, near terrain and initial publication without graphics features.
#[allow(dead_code)]
mod fixture {
    include!("../ground/tests/fixture.rs");
}

type Work = GroundWork;

fn device(id: u64, kind: Kind, origin: Cell) -> Equipment {
    Equipment {
        id,
        revision: 3,
        kind,
        origin,
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        contents: Vec::new(),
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

fn publish(w: &mut World, devices: &[Equipment]) {
    w.model
        .receive_aux(
            w.connection,
            ServerMessage::EquipmentState {
                revision: w.model.equipment_revision + 1,
                devices: devices.iter().cloned().map(Into::into).collect(),
            },
        )
        .unwrap();
    assert_eq!(w.model.terrain.equipment.len(), devices.len());
}

fn sync(f: &mut Facility, w: &World) -> super::Work {
    f.sync(&w.frame().render(), None).unwrap()
}

#[test]
fn controller_demo_focus_and_disconnect() -> Result<()> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("m8g3-demo-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&root)?;
    let start = Startup::resolve(["--fov", "72"], &root, Some(&root), |k| {
        (k == "EXA_SAVE_PATH").then(|| root.join("world.bin").into_os_string())
    })?;
    let (mut game, _) = Controller::open(&start, Mode::Virtual)?;
    assert!(game.set_identity_path(root.join("identity")));
    let mut f = Facility::default();
    f.update(&game)?;
    assert!(!f.published());
    let _ = game.start(&start, Launch::Demo)?;
    let _ = game.tick(1. / 30.);
    f.update(&game)?;
    assert!(f.published());
    let ticket = f.revision();
    for focus in [false, true, false, true] {
        let _ = game.focus(focus);
        assert_eq!(f.update(&game)?, super::Work::default());
        assert_eq!(ticket, f.revision());
    }
    let _ = game.disconnect();
    f.update(&game)?;
    assert!(!f.published() && f.devices().is_empty());
    assert!(matches!(f.changes(Some(ticket)).devices, Devices::Replace));
    Ok(())
}

#[test]
fn publication_unknown_sections_unload_and_new_source() {
    let mut w = World::new(1, 1);
    let mut f = Facility::default();
    let mut tank = device(1, Kind::Tank, [31, 4, 4]);
    let far = device(2, Kind::Pump, [33, 4, 4]);
    publish(&mut w, &[tank.clone(), far.clone()]);
    sync(&mut f, &w);
    assert!(!f.published() && f.devices().is_empty());
    w.inline(&[]);
    assert_eq!(sync(&mut f, &w).shapes, 1);
    assert_eq!(f.devices()[&1].origin, tank.origin);
    let ticket = f.revision();
    w.model
        .receive_aux(
            1,
            ServerMessage::Chunk3d {
                origin: [32, 0, 0],
                blocks: vec![AIR; 4096],
            },
        )
        .unwrap();
    assert_eq!(sync(&mut f, &w).shapes, 1);
    assert_eq!(f.devices().len(), 2);
    for (column, expected) in [([1, 0], 2), ([2, 0], 0)] {
        w.model
            .receive_aux(1, ServerMessage::UnloadColumn { column })
            .unwrap();
        sync(&mut f, &w);
        assert_eq!(f.devices().len(), expected);
    }
    assert!(matches!(f.changes(Some(ticket)).devices, Devices::Replace));
    let mut a = World::new(2, 1);
    let mut b = World::new(3, 1);
    a.inline(&[]);
    b.inline(&[]);
    tank.origin = [2, 4, 4];
    publish(&mut a, &[tank.clone()]);
    sync(&mut f, &a);
    let old = f.revision();
    tank.origin[0] += 2;
    publish(&mut b, &[tank.clone()]);
    assert_eq!(a.model.equipment_revision, b.model.equipment_revision);
    sync(&mut f, &b);
    assert_eq!(f.devices()[&1].origin, tank.origin);
    assert!(matches!(f.changes(Some(old)).devices, Devices::Replace));
    let mut stale = b.frame();
    stale.frontier_source = Some(2);
    f.sync(&stale.render(), None).unwrap();
    assert!(!f.published() && f.devices().is_empty());
}

#[test]
fn signals_motion_wiring_and_replacement_are_independent() {
    let mut w = World::new(4, 1);
    w.inline(&[]);
    let mut f = Facility::default();
    let mut rows = [
        device(1, Kind::Pump, [4, 4, 4]),
        device(2, Kind::Cable, [4, 4, 3]),
        device(3, Kind::Generator, [5, 4, 3]),
        device(4, Kind::WaterPurifier, [3, 4, 3]),
    ];
    publish(&mut w, &rows);
    assert_eq!(sync(&mut f, &w).shapes, 4);
    assert_eq!(f.devices()[&2].leads.clearance, 32);
    assert_eq!(f.devices()[&2].leads.faces, 35);
    let initial = f.revision();
    rows[0].reading = Some(EquipmentReading {
        status: "flowing".into(),
        temperature_k: Some(300.),
        pressure_pa: None,
        volume_m3: 0.,
        capacity_m3: 0.,
        flow_m3_s: 0.2,
        thermal: None,
    });
    rows[0].pump_reversed = true;
    rows[2].utility = Some(UtilityInventory::Fuel(10));
    rows[3].utility = Some(UtilityInventory::DrinkingWater(2));
    publish(&mut w, &rows);
    let work = sync(&mut f, &w);
    assert_eq!((work.shapes, work.signals, work.arrows), (0, 3, 1));
    assert_eq!(f.devices()[&1].instruments().flow_m3_s, Some(0.2));
    assert_eq!(f.devices()[&1].pump_reversed, Some(true));
    assert_eq!(sync(&mut f, &w), super::Work::default());
    let Devices::Patch(delta) = f.changes(Some(initial)).devices else {
        panic!("stable frames must retain the latest delta");
    };
    assert_eq!(delta.len(), 3);
    rows[0].origin[2] += 1;
    publish(&mut w, &rows);
    let moved = sync(&mut f, &w);
    assert_eq!((moved.positions, moved.shapes, moved.signals), (1, 0, 0));
    assert_eq!(f.devices()[&2].leads.clearance, 0);
    assert_eq!(f.devices()[&2].leads.faces, 3);
    assert!(matches!(f.changes(Some(initial)).devices, Devices::Replace));
    let last = f.revision();
    rows[0] = device(1, Kind::Valve, [4, 4, 5]);
    publish(&mut w, &rows[..3]);
    let work = sync(&mut f, &w);
    assert_eq!((work.shapes, work.arrows, work.removed), (1, 1, 1));
    assert!(f.devices()[&1].pump_reversed.is_none());
    assert!(matches!(f.changes(Some(last)).devices, Devices::Patch(_)));
    assert!(matches!(f.changes(None).devices, Devices::Replace));
    assert!(f.changes(None).replace_overlay);
}

#[test]
fn preview_joints_match_all_published_pipes_and_reject_bad_faces() {
    let mut published = device(11, Kind::Pipe, [-27, 64, 5]);
    for first in 0..6 {
        for second in first + 1..6 {
            let ends = [first, second];
            published.pipe_ends = Some(ends);
            assert_eq!(
                overlay::pipe(ends).unwrap(),
                Shape::from_device(&published).unwrap()
            );
        }
    }
    for invalid in [[1, 1], [3, 0], [2, 6], [255, 2]] {
        assert!(overlay::pipe(invalid).is_err());
    }
}

#[test]
fn placement_route_pending_and_stale_anchor() {
    let mut w = World::new(5, 1);
    w.inline(&[]);
    let mut f = Facility::default();
    let a = device(1, Kind::Pump, [4, 4, 4]);
    let b = device(2, Kind::Pipe, [6, 4, 4]);
    publish(&mut w, &[a.clone(), b.clone()]);
    sync(&mut f, &w);
    let equipment = w.frame().render().facility.unwrap().equipment;
    let anchor = |d: &Equipment, port| {
        let p = industry::equipment_ports(d)[port as usize];
        Anchor {
            key: PipeAnchor {
                id: d.id,
                revision: d.revision,
                port,
            },
            position: p.position,
            normal: p.normal,
        }
    };
    let mut r = Route {
        active: false,
        pending: None,
        receipt: None,
        revision: 1,
        start: None,
        target: None,
        cells: &[],
        elbows: 0,
        held: 0,
        message: "".into(),
    };
    for blocked in [None, Some("位置被占用或尚未加载")] {
        let p = Preview {
            device: device(1, Kind::Cable, [4, 4, 3]),
            wire_faces: 32,
            blocked,
        };
        assert!(f.project(equipment, Some(p), &r).unwrap());
        let ghost = f.overlay().placement.as_ref().unwrap();
        assert_eq!(ghost.leads.faces, if blocked.is_some() { 0 } else { 32 });
        assert_eq!(ghost.leads.clearance, 32);
        assert_eq!(f.devices()[&1].device(), &a);
    }
    r.active = true;
    r.start = Some(anchor(&a, 1));
    assert!(f.project(equipment, None, &r).unwrap());
    assert!(f.overlay().placement.is_none());
    assert_eq!(f.overlay().route.as_ref().unwrap().start, r.start);
    for port in [1, 0] {
        r.target = Some(anchor(&b, port));
        assert!(f.project(equipment, None, &r).unwrap());
        assert_eq!(f.overlay().route.as_ref().unwrap().target, r.target);
    }
    r.cells = &[([5, 4, 4], [0, 1])];
    assert!(f.project(equipment, None, &r).unwrap());
    assert!(!f.overlay().route.as_ref().unwrap().valid);
    r.held = 1;
    assert!(f.project(equipment, None, &r).unwrap());
    assert!(f.overlay().route.as_ref().unwrap().can_submit);
    assert!(!f.project(equipment, None, &r).unwrap());
    r.pending = Some(Request {
        id: 3,
        operation: Operation::Lay,
    });
    assert!(f.project(equipment, None, &r).unwrap());
    let trail = f.overlay().route.as_ref().unwrap();
    assert!(trail.valid && !trail.can_submit);
    assert_eq!(trail.segments.len(), 1);
    r.target.as_mut().unwrap().key.revision += 1;
    assert!(f.project(equipment, None, &r).unwrap());
    let trail = f.overlay().route.as_ref().unwrap();
    assert!(trail.target.is_none() && trail.segments.is_empty());
    r.active = false;
    r.pending.as_mut().unwrap().operation = Operation::Cancel;
    assert!(f.project(equipment, None, &r).unwrap());
    assert!(f.overlay().route.is_none());
    assert_eq!(f.overlay().pending, r.pending);
    let old = f.revision();
    assert!(sync(&mut f, &w).overlay);
    let changes = f.changes(Some(old));
    assert!(changes.replace_overlay && matches!(changes.devices, Devices::Keep));
}

#[test]
fn clearance_follows_assembled_panel_for_every_axis() -> Result<()> {
    let library = crate::components::Library::load()?;
    let mut w = World::new(7, 1);
    w.inline(&[]);
    let mut f = Facility::default();
    let mut pump = device(1, Kind::Pump, [4, 4, 4]);
    let x = device(2, Kind::Cable, [3, 4, 4]);
    let z = device(3, Kind::Cable, [4, 4, 3]);
    for axis in 0..3 {
        pump.axis = axis;
        publish(&mut w, &[pump.clone(), x.clone(), z.clone()]);
        sync(&mut f, &w);
        let model = crate::machinery::build(&library, &f.devices()[&1].shape)?;
        let normal = model.instrument.unwrap().basis.z_axis;
        for (id, direction, bit) in [(2, -glam::Vec3::X, 2), (3, -glam::Vec3::Z, 32)] {
            let leads = f.devices()[&id].leads;
            assert_eq!(leads.faces, bit);
            assert_eq!(leads.clearance, if normal == direction { bit } else { 0 });
        }
    }
    Ok(())
}

#[test]
fn full_subscription_stable_ticks() {
    let mut w = World::new(6, 1);
    w.inline(&[]);
    let rows: Vec<_> = (0..MAX_EQUIPMENT)
        .map(|i| {
            let n = i as i32;
            device(i as u64 + 1, Kind::Pipe, [n % 32 - 16, 4, n / 32 - 16])
        })
        .collect();
    publish(&mut w, &rows);
    let mut f = Facility::default();
    let start = Instant::now();
    assert_eq!(sync(&mut f, &w).shapes, rows.len());
    let first = start.elapsed();
    let ticket = f.revision();
    let start = Instant::now();
    for _ in 0..1000 {
        assert_eq!(sync(&mut f, &w), super::Work::default());
    }
    eprintln!(
        "{} devices, initial frame {first:?}, 1000 steady frames {:?}",
        rows.len(),
        start.elapsed()
    );
    assert_eq!(ticket, f.revision());
}
