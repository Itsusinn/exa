use super::*;
use crate::ground::fixture::World;
use exa_native_client::industry::{Anchor, Preview, Route};
use exa_protocol::{
    ColumnDesign, Equipment as Device, EquipmentKind as K, PipeAnchor, ServerMessage,
};

mod lighting;
mod offscreen;
mod shadows;

fn device(id: u64, kind: K, origin: [i32; 3]) -> Device {
    Device {
        id,
        revision: 3,
        kind,
        origin,
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: kind.is_column().then(ColumnDesign::default),
        utility: kind.initial_utility(),
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: false,
        unit_enabled: false,
        opening: 1.0,
        pump_reversed: false,
        thermal: kind.has_thermal_control().then(Default::default),
        reading: None,
    }
}

fn world(id: u64) -> World {
    let mut w = World::new(id, 1);
    w.inline(&[]);
    w
}

fn publish(w: &mut World, f: &mut Facility, rows: &[Device]) -> Result<()> {
    w.model
        .receive_aux(
            w.connection,
            ServerMessage::EquipmentState {
                revision: w.model.equipment_revision + 1,
                devices: rows.iter().cloned().map(Into::into).collect(),
            },
        )
        .unwrap();
    f.test_frame(&w.frame())?;
    ensure!(f.devices().len() == rows.len());
    for d in rows {
        let i = f
            .devices()
            .get(&d.id)
            .context("fixture device not published")?;
        ensure!(
            i.device() == d && i.shape == Shape::from_device(d)?,
            "device did not update {:?}",
            d.kind
        );
    }
    Ok(())
}

pub(in crate::gpu) fn gallery() -> Result<Facility> {
    let kinds = [
        K::Tank,
        K::Vessel,
        K::HeatExchanger,
        K::Condenser,
        K::Reboiler,
        K::Pump,
    ];
    // Round the visual gallery positions to the closest legal origin cell.
    let devices: Vec<_> = (0..24)
        .map(|i| {
            let row = i / 6;
            let origin = [56 + i % 6 * 3, 109 + (3 * row + 1) / 2, 25 - row * 4];
            device(i as u64 + 1, kinds[i as usize % 6], origin)
        })
        .collect();
    let mut facility = Facility::default();
    let mut w = world(27);
    for x in [48, 64] {
        for y in [96, 112] {
            for z in [0, 16] {
                w.model
                    .receive_aux(
                        w.connection,
                        ServerMessage::Chunk3d {
                            origin: [x, y, z],
                            blocks: vec![exa_protocol::AIR; 4096],
                        },
                    )
                    .map_err(|e| anyhow::anyhow!("Gallery chunk rejected: {e:?}"))?;
            }
        }
    }
    publish(&mut w, &mut facility, &devices)?;
    Ok(facility)
}

#[test]
fn all_kinds_replace_same_id() -> Result<()> {
    let lib = Library::load()?;
    let mut w = world(10);
    let mut f = Facility::default();
    let mut scene = Scene::default();
    assert_eq!(K::ALL.len(), 16);
    for kind in K::ALL {
        let d = device(1, kind, [4; 3]);
        assert!(d.valid());
        publish(&mut w, &mut f, &[d])?;
        let mut stats = EquipmentUploads::default();
        assert!(scene.sync(&f, &lib, true, &mut stats)?);
        assert_eq!((stats.devices_changed, stats.models_built), (1, 1));
        assert!(scene.models.contains_key(&f.devices()[&1].shape));
    }
    Ok(())
}

fn pipes() -> Vec<Device> {
    (0..MAX_EQUIPMENT)
        .map(|i| {
            let n = i as i32;
            device(i as u64 + 1, K::Pipe, [n % 32 - 16, 4, n / 32 - 16])
        })
        .collect()
}

fn route() -> Route<'static> {
    Route {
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
    }
}

fn ghost(blocked: bool) -> Preview {
    Preview {
        device: device(1, K::Pump, [4, 4, 4]),
        wire_faces: 0,
        blocked: blocked.then_some("位置被占用"),
    }
}

fn preview_wire() -> Preview {
    Preview {
        device: device(2, K::Cable, [4, 4, 3]),
        wire_faces: 32,
        blocked: None,
    }
}

#[test]
fn v5_switch_rebuilds_body_and_preview() -> Result<()> {
    let lib = Library::load()?;
    let mut f = Facility::default();
    let mut w = world(8);
    publish(&mut w, &mut f, &[device(1, K::Pump, [4; 3])])?;
    f.test_guides(&w.model, Some(preview_wire()), &route())?;
    let g = f.overlay().placement.as_ref().unwrap();
    assert_eq!((g.leads.faces, g.leads.clearance), (32, 32));
    let mut scene = Scene::default();
    let mut counts = Vec::new();
    for v5 in [true, false, true, false, true] {
        let mut stats = EquipmentUploads::default();
        assert!(scene.sync(&f, &lib, v5, &mut stats)?);
        assert_eq!(stats.models_built, 2);
        assert!(stats.overlay_changed);
        assert_eq!(scene.labels().any(|(id, _, _)| id == 1), v5);
        let pump = machinery::build_with_v5(&lib, &f.devices()[&1].shape, v5)?;
        let cable = machinery::build_with_v5(&lib, &g.shape, v5)?;
        let expected = fittings::preview_with_v5(&cable, g, v5)?;
        let rows = &scene.preview.batches[&Mesh::Cylinder(12)].rows;
        for p in &expected.parts {
            assert!(rows.iter().any(|r| r[1][..3] == p.offset.to_array()));
        }
        let solid = scene
            .solid
            .batches
            .values()
            .flat_map(|b| &b.rows)
            .filter(|r| r[1][3] != 0.)
            .count();
        assert_eq!(solid, pump.instances.len());
        let preview = scene
            .preview
            .batches
            .values()
            .flat_map(|b| &b.rows)
            .filter(|r| r[1][3] != 0.)
            .count();
        assert_eq!(preview, cable.instances.len());
        counts.push((solid, expected.parts.len()));
        assert!(!scene.sync(&f, &lib, v5, &mut EquipmentUploads::default())?);
    }
    assert!(counts[0].0 > counts[1].0 && counts[0].1 > counts[1].1);
    assert_eq!(counts[..3], counts[2..]);
    publish(
        &mut w,
        &mut f,
        &[device(1, K::Pump, [4; 3]), preview_wire().device],
    )?;
    for v5 in [true, false, true] {
        scene.sync(&f, &lib, v5, &mut EquipmentUploads::default())?;
        let wire = &scene.solid.batches[&Mesh::Cylinder(12)].rows;
        let dynamic: Vec<_> = wire
            .iter()
            .filter(|r| r[1][3] == 0. && r[0][2] == 3.)
            .collect();
        assert_eq!(dynamic.len(), if v5 { 6 } else { 5 });
        assert_eq!(dynamic.iter().any(|r| r[1][1] < 0.5), v5);
    }
    Ok(())
}

#[test]
fn failed_patch_discards_ticket_and_rows() -> Result<()> {
    let lib = Library::load()?;
    let mut f = Facility::default();
    let mut w = world(9);
    let mut scene = Scene::default();
    publish(&mut w, &mut f, &[device(1, K::Pump, [4; 3])])?;
    flush(&mut scene, &f, &lib)?;
    publish(&mut w, &mut f, &[device(1, K::Tank, [4; 3])])?;
    let missing = Library {
        components: vec![],
        materials: vec![],
    };
    assert!(flush(&mut scene, &f, &missing).is_err());
    assert!(scene.solid.batches.is_empty() && scene.labels().next().is_none());
    assert!(flush(&mut scene, &f, &lib)? > 0);
    Ok(())
}

fn anchor(d: &Device, port: u8) -> Anchor {
    let p = exa_native_client::industry::equipment_ports(d)[port as usize];
    Anchor {
        key: PipeAnchor {
            id: d.id,
            revision: d.revision,
            port,
        },
        position: p.position,
        normal: p.normal,
    }
}

fn flush(scene: &mut Scene, f: &Facility, lib: &Library) -> Result<usize> {
    let mut stats = EquipmentUploads::default();
    let changed = scene.sync(f, lib, true, &mut stats)?;
    let mut writes = 0;
    for b in scene.solid.batches.values_mut() {
        writes += b.dirty.len();
        b.dirty.clear();
    }
    if !changed {
        assert_eq!(writes, 0);
        assert_eq!(stats.models_built, 0);
    }
    Ok(writes)
}

#[test]
fn capacity_swap_and_rebuild() -> Result<()> {
    let lib = Library::load()?;
    let mut scene = Scene::default();
    let mut f = Facility::default();
    let mut w = world(42);
    let mut rows = pipes();
    publish(&mut w, &mut f, &rows)?;
    let initial = flush(&mut scene, &f, &lib)?;
    assert!(initial >= MAX_EQUIPMENT);
    assert_eq!(flush(&mut scene, &f, &lib)?, 0);
    rows.remove(0);
    publish(&mut w, &mut f, &rows)?;
    assert_eq!(flush(&mut scene, &f, &lib)?, initial / MAX_EQUIPMENT);
    rows.last_mut().unwrap().origin = [1, 5, 1];
    publish(&mut w, &mut f, &rows)?;
    assert_eq!(flush(&mut scene, &f, &lib)?, initial / MAX_EQUIPMENT);
    for b in scene.solid.batches.values() {
        assert_eq!(b.rows.len() % rows.len(), 0);
        assert_eq!(
            b.rows.iter().filter(|r| r[0][1] == 5.).count(),
            b.rows.len() / rows.len()
        );
    }
    publish(&mut w, &mut f, &rows[..2])?;
    publish(&mut w, &mut f, &rows[..1])?;
    assert_eq!(flush(&mut scene, &f, &lib)?, initial / MAX_EQUIPMENT);
    let mut fresh = Scene::default();
    assert_eq!(flush(&mut fresh, &f, &lib)?, initial / MAX_EQUIPMENT);
    Ok(())
}

#[test]
fn independent_overlay_and_source() -> Result<()> {
    let lib = Library::load()?;
    let mut scene = Scene::default();
    let mut f = Facility::default();
    let mut w = world(3);
    let mut pump = device(1, K::Pump, [1, 4, 1]);
    publish(&mut w, &mut f, &[pump.clone()])?;
    let initial = flush(&mut scene, &f, &lib)?;
    pump.pump_reversed = true;
    publish(&mut w, &mut f, &[pump.clone()])?;
    let changed = flush(&mut scene, &f, &lib)?;
    assert!(changed > 0 && changed < initial);
    f.test_guides(&w.model, Some(ghost(false)), &route())?;
    assert_eq!(flush(&mut scene, &f, &lib)?, 0);
    assert!(!scene.preview.batches.is_empty());
    let mut other = world(4);
    publish(&mut other, &mut f, &[pump])?;
    assert_eq!(flush(&mut scene, &f, &lib)?, initial);
    assert!(scene.preview.batches.is_empty());
    flush(&mut scene, &Facility::default(), &lib)?;
    assert!(
        scene.solid.batches.is_empty()
            && scene.labels().next().is_none()
            && scene.models.is_empty()
    );
    Ok(())
}

#[test]
fn meter_range_tracks_the_camera_and_resets_with_the_device() -> Result<()> {
    let lib = Library::load()?;
    let mut w = world(17);
    let mut f = Facility::default();
    let mut scene = Scene::default();
    let mut pump = device(1, K::Pump, [4; 3]);
    publish(&mut w, &mut f, std::slice::from_ref(&pump))?;
    let model = machinery::build_with_v5(&lib, &f.devices()[&1].shape, true)?;
    let mount = model.instrument.as_ref().unwrap().position + Vec3::splat(4.);
    let check = |scene: &mut Scene,
                 f: &Facility,
                 distance: f32,
                 visible: bool,
                 changed: bool|
     -> Result<usize> {
        let mut stats = EquipmentUploads::default();
        let eye = mount + Vec3::X * distance;
        assert_eq!(
            scene.sync_at(f, &lib, true, Some(eye), &mut stats)?,
            changed
        );
        assert_eq!(scene.labels().count(), usize::from(visible));
        let mut parts = 0;
        for batch in scene.solid.batches.values_mut() {
            parts += batch.rows.len();
            if !changed {
                assert!(batch.dirty.is_empty());
            }
            batch.dirty.clear();
        }
        if !changed {
            assert_eq!((stats.models_built, stats.devices_changed), (0, 0));
        }
        Ok(parts)
    };
    let on = check(&mut scene, &f, 14., true, true)?;
    for d in [14.01, 13.99, 14.8, 15.] {
        assert_eq!(check(&mut scene, &f, d, true, false)?, on);
    }
    let off = check(&mut scene, &f, 15.01, false, true)?;
    let visual = fittings::device(&model, &f.devices()[&1], true)?;
    assert_eq!(
        on - off,
        visual
            .parts
            .iter()
            .filter(|p| p.group == fittings::Group::Instrument)
            .count()
    );
    assert!(off >= model.instances.len());
    for d in [14.5, 13.99, 13.01] {
        assert_eq!(check(&mut scene, &f, d, false, false)?, off);
    }
    // Hidden control changes must appear on the next entry without resetting the threshold.
    pump.enabled = true;
    pump.revision += 1;
    publish(&mut w, &mut f, std::slice::from_ref(&pump))?;
    assert_eq!(check(&mut scene, &f, 13.5, false, true)?, off);
    let updated = check(&mut scene, &f, 13., true, true)?;
    assert_eq!(updated, on + 1);
    let (_, _, labels) = scene.labels().next().unwrap();
    assert!(labels
        .iter()
        .any(|l| l.role == fittings::Role::Control && l.text == "已启用"));
    check(&mut scene, &f, 14.5, true, false)?;
    publish(&mut w, &mut f, &[])?;
    assert_eq!(check(&mut scene, &f, 14.5, false, true)?, 0);
    publish(&mut w, &mut f, std::slice::from_ref(&pump))?;
    assert_eq!(check(&mut scene, &f, 14.5, false, true)?, off);
    check(&mut scene, &f, 12., true, true)?;
    check(&mut scene, &f, 14.5, true, false)?;
    let mut next = world(18);
    publish(&mut next, &mut f, &[pump])?;
    assert_eq!(check(&mut scene, &f, 14.5, false, true)?, off);
    Ok(())
}

#[test]
fn nearby_meter_survives_its_neighbors_batch_removal() -> Result<()> {
    let lib = Library::load()?;
    let mut w = world(19);
    let mut f = Facility::default();
    let mut scene = Scene::default();
    let pumps = [device(1, K::Pump, [1, 4, 4]), device(2, K::Pump, [7, 4, 4])];
    publish(&mut w, &mut f, &pumps)?;
    let check = |scene: &mut Scene, f: &Facility, x: f32, expected: &[u64]| -> Result<()> {
        let mut stats = EquipmentUploads::default();
        let eye = Some(Vec3::new(x, 4.5, 4.2));
        scene.sync_at(f, &lib, true, eye, &mut stats)?;
        let mut visible: Vec<_> = scene.labels().map(|(id, _, _)| id).collect();
        visible.sort_unstable();
        assert_eq!(visible, expected);
        let actual: usize = scene.solid.batches.values().map(|b| b.rows.len()).sum();
        let mut wanted = 0;
        for (&id, instance) in f.devices() {
            let model = &scene.models[&instance.shape];
            let visual = fittings::device(model, instance, true)?;
            wanted += model.instances.len()
                + visual
                    .parts
                    .iter()
                    .filter(|p| p.group != fittings::Group::Instrument || expected.contains(&id))
                    .count();
        }
        assert_eq!(actual, wanted);
        Ok(())
    };
    check(&mut scene, &f, 4., &[1, 2])?;
    check(&mut scene, &f, 17., &[2])?;
    check(&mut scene, &f, 15., &[2])?;
    check(&mut scene, &f, -9., &[1])?;
    check(&mut scene, &f, 4., &[1, 2])?;
    let mut moved = pumps;
    moved[0].origin[0] = -10;
    moved[0].revision += 1;
    publish(&mut w, &mut f, &moved)?;
    check(&mut scene, &f, 5., &[2])?;
    check(&mut scene, &f, 3., &[1, 2])?;
    Ok(())
}
