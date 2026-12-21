use super::*;
use exa_native_client::{controller::Camera, input::View};

#[path = "probe.rs"]
mod probe;
use probe::Probe;

fn camera(center: [f32; 3], distance: f32, yaw: f32, pitch: f32) -> Camera {
    let offset = Vec3::new(
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    );
    Camera {
        eye: (Vec3::from_array(center) + distance * offset).to_array(),
        view: View { yaw, pitch },
        fov_degrees: 44.,
    }
}

fn sync(p: &mut Probe, f: &Facility, v5: bool) -> Result<EquipmentUploads> {
    let stats = p.renderer.update_equipment(f, v5)?;
    eprintln!("v5={v5} {stats:?}");
    let keep = p.renderer.update_equipment(f, v5)?;
    ensure!(keep.instance_bytes == 0 && keep.mesh_bytes == 0 && keep.writes == 0);
    Ok(stats)
}

#[test]
#[ignore = "requires exclusive RX 7900 XTX Vulkan industrial offscreen validation"]
fn industrial_scene() -> Result<()> {
    let mut p = Probe::new()?;
    let library = Arc::new(Library::load()?);
    p.renderer.install_equipment(library.clone())?;
    let mut f = Facility::default();
    let mut w = world(7);
    for kind in K::ALL {
        let d = device(1, kind, [4; 3]);
        let size = Vec3::from_array(d.size().map(|n| n as f32));
        let at = (Vec3::splat(4.) + size * 0.5).to_array();
        publish(&mut w, &mut f, &[d])?;
        let current = &f.devices()[&1];
        eprintln!(
            "published={kind:?} id={} origin={:?} thermal={} shape={:?}",
            current.device().id,
            current.origin,
            current.device().thermal.is_some(),
            current.shape
        );
        ensure!(sync(&mut p, &f, true)?.models_built == 1);
        let shot = p.capture(
            &format!("view-{kind:?}"),
            camera(at, size.max_element() * 2., 2.55, -0.33),
        )?;
        ensure!(
            shot.covered() > 100,
            "insufficient pixel coverage for {kind:?}"
        );
    }
    let front = camera([4.5; 3], 1.45, std::f32::consts::PI, -0.18);
    let mut pump = device(1, K::Pump, [4; 3]);
    publish(&mut w, &mut f, &[pump.clone()])?;
    let full = sync(&mut p, &f, true)?;
    let normal = p.capture("pump", front)?;
    for (name, detail) in [("no-grain", [0., 1.]), ("no-wear", [1., 0.])] {
        p.renderer.equipment.as_mut().unwrap().painter.detail = detail;
        let comparison = p.capture(name, front)?;
        let changed = normal.color_changes(&comparison);
        eprintln!(
            "{name} changed={changed} same_depth={}",
            normal.same_depth(&comparison)
        );
        ensure!(normal.same_depth(&comparison) && changed > 0);
    }
    p.renderer.equipment.as_mut().unwrap().painter.detail = [1.; 2];
    ensure!(p.renderer.equipment_labels().count() == 1);
    pump.pump_reversed = true;
    publish(&mut w, &mut f, &[pump.clone()])?;
    let patch = sync(&mut p, &f, true)?;
    ensure!(patch.instance_bytes > 0 && patch.instance_bytes < full.instance_bytes);
    let reversed = p.capture("reverse", front)?;
    ensure!(normal.color_changes(&reversed) > 0);
    p.audit("reverse")?;
    sync(&mut p, &f, false)?;
    ensure!(p.renderer.equipment_labels().count() == 0);
    ensure!(reversed != p.capture("fallback", front)?);
    ensure!(sync(&mut p, &f, true)?.models_built == 1);
    ensure!(reversed == p.capture("pump-restored", front)?);
    f.test_guides(&w.model, Some(preview_wire()), &route())?;
    let side = camera([4.5, 4.5, 4.], 2.25, 1.8, -0.16);
    sync(&mut p, &f, true)?;
    let detour = p.capture("wire-preview", side)?;
    ensure!(sync(&mut p, &f, false)?.models_built == 2);
    ensure!(detour != p.capture("wire-straight", side)?);
    p.audit("wire-straight")?;
    ensure!(sync(&mut p, &f, true)?.models_built == 2);
    ensure!(detour == p.capture("wire-restored", side)?);
    p.audit("wire-restored")?;
    let cable = device(2, K::Cable, [4, 4, 3]);
    publish(
        &mut w,
        &mut f,
        &[pump.clone(), cable, device(3, K::Generator, [5, 4, 3])],
    )?;
    sync(&mut p, &f, true)?;
    let wires = camera([4.9, 4.5, 3.7], 2.7, 2.4, -0.55);
    ensure!(p.capture("cables", wires)?.covered() > 1000);
    let installed = p.capture("installed", side)?;
    sync(&mut p, &f, false)?;
    ensure!(installed != p.capture("installed-straight", side)?);
    p.audit("installed-straight")?;
    sync(&mut p, &f, true)?;
    ensure!(installed == p.capture("installed-restored", side)?);
    let mut elbow = device(2, K::Pipe, [6, 4, 4]);
    elbow.pipe_ends = Some([0, 3]);
    publish(&mut w, &mut f, &[pump.clone(), elbow.clone()])?;
    sync(&mut p, &f, true)?;
    let run = camera([5.5, 4.5, 4.5], 3.2, 3., -0.4);
    let bare = p.capture("fittings", run)?;
    let mut r = route();
    r.active = true;
    r.start = Some(anchor(&pump, 1));
    r.target = Some(anchor(&elbow, 0));
    r.cells = &[([5, 4, 4], [0, 1])];
    f.test_guides(&w.model, None, &r)?;
    sync(&mut p, &f, true)?;
    let short = p.capture("route-short", run)?;
    ensure!(short != bare);
    r.held = 1;
    f.test_guides(&w.model, None, &r)?;
    sync(&mut p, &f, true)?;
    ensure!(short != p.capture("route-ready", run)?);
    p.audit("route")?;
    publish(&mut w, &mut f, &[])?;
    sync(&mut p, &f, true)?;
    let empty = p.capture("empty", front)?;
    f.test_guides(&w.model, Some(ghost(false)), &route())?;
    sync(&mut p, &f, true)?;
    let valid = p.capture("allowed", front)?;
    ensure!(valid != empty && valid.covered() == 0);
    f.test_guides(&w.model, Some(ghost(true)), &route())?;
    sync(&mut p, &f, true)?;
    let denied = p.capture("blocked", front)?;
    ensure!(valid != denied && denied.covered() == 0);
    let occluder = device(1, K::Tank, [4, 3, 1]);
    publish(&mut w, &mut f, &[occluder])?;
    sync(&mut p, &f, true)?;
    let behind = camera([5., 4.5, 4.5], 6., std::f32::consts::PI, 0.);
    let wall = p.capture("tank", behind)?;
    f.test_guides(&w.model, Some(ghost(true)), &route())?;
    sync(&mut p, &f, true)?;
    ensure!(wall.depth() > 0. && wall == p.capture("occluded", behind)?);
    publish(&mut w, &mut f, &pipes())?;
    sync(&mut p, &f, true)?;
    p.audit("capacity")?;
    p.renderer.install_equipment(library)?;
    ensure!(sync(&mut p, &f, true)?.devices == MAX_EQUIPMENT);
    p.audit("rebuild")?;
    sync(&mut p, &Facility::default(), true)?;
    ensure!(p.capture("disconnected", front)? == empty);
    p.renderer.faults.check()
}
