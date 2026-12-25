//! Capture the running station on the isolated desktop. Input follows successful presentation.
use super::super::{bind_pixels, budget, Check, Guard, Overlay, Presented, Window};
use super::*;
use crate::check::utility::fixture::read;
use std::{fs::File, path::Path};
use winit::dpi::PhysicalSize;

const PROFILE: &str = "exa-native-operation-v1";

pub(in crate::check) struct Driver {
    pub startup: Startup,
    guard: Guard,
    route: Route,
    keys: Keys,
    bytes: usize,
    batches: u64,
}

// fresh_output resolves the run directory to a verbatim path on Windows.
fn same_world(world: &Path, user: &Path) -> Result<()> {
    verify_child(world, user, "world3d.bin")
}

fn verify_child(path: &Path, root: &Path, name: &str) -> Result<()> {
    ensure!(
        path.canonicalize()? == root.join(name),
        "Unexpected operation checkpoint path"
    );
    Ok(())
}

#[test]
fn normalized_paths_must_still_name_the_expected_file() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let parent = root.canonicalize()?;
    verify_child(&root.join("Cargo.toml"), &parent, "Cargo.toml")?;
    ensure!(same_world(&root.join("Cargo.toml"), &parent).is_err());
    Ok(())
}

impl Driver {
    pub fn open(out: &Path, mut guard: Guard) -> Result<Self> {
        let startup = guard.startup()?;
        let user = out.parent().context("Missing run directory")?.join("user");
        same_world(startup.paths.world(true), &user)?;
        guard.stopped(false)?;
        let identity = String::from_utf8(read(&user.join("client.uuid"), 36)?)?;
        let file = File::create_new(out.join("timeline.jsonl"))?;
        Ok(Self {
            startup,
            guard,
            route: Route::new(Book::new(file, identity)),
            keys: Keys::default(),
            bytes: 0,
            batches: 0,
        })
    }

    pub fn account(&mut self, len: usize) -> Result<()> {
        self.bytes = budget(self.bytes, len)?;
        Ok(())
    }

    pub fn shot(&self) -> Option<&'static str> {
        self.route.scheduled
    }

    pub fn report(&mut self, c: &Controls, report: &mut Value) -> Result<()> {
        let f = c.game.frame();
        let r = &self.route;
        ensure!(r.step()? == Exit && r.stops == 2 && r.book.completed());
        ensure!(r.captures == SHOTS.len() && r.scheduled.is_none() && r.pending_item.is_none());
        ensure!(r.requests == 9 && r.needs == 3);
        ensure!(
            f.flow == Flow::Exited && !f.connected && !f.world.ready && f.frontier_source.is_none()
        );
        ensure!(!f.local_error && !f.local_running && !f.shutdown_pending);
        let bytes = self.guard.stopped(false)?;
        report["profile"] = json!(PROFILE);
        report["readbacks"] = json!(SHOTS);
        report["manifest_bytes"] = json!(bytes);
        report["identity_same"] = json!(true);
        report["stops"] = json!(r.stops);
        report["requests"] = json!(r.requests);
        report["needs"] = json!(r.needs);
        report["batches"] = json!(self.batches);
        report["marks"] = json!(record::ORDER.len());
        report["connected"] = json!(f.connected);
        report["local_running"] = json!(f.local_running);
        report["shutdown_pending"] = json!(f.shutdown_pending);
        report["local_error"] = json!(f.local_error);
        ensure!(serde_json::to_vec_pretty(report)?.len() <= 8192);
        Ok(())
    }
}

fn receipt(g: &Controller) -> Result<Value> {
    Ok(match g.utility_status() {
        UtilityStatus::Idle => Value::Null,
        UtilityStatus::Pending { id, request_id } => json!([id, request_id, null]),
        UtilityStatus::Finished(r) => json!([r.id, r.request_id, r.success]),
        UtilityStatus::Superseded { .. } => anyhow::bail!("Superseded station action"),
    })
}

fn sample(g: &Controller, l: &Layout, detailed: bool) -> Result<Value> {
    let f = g.frame();
    let w = f.world;
    let o = w.online().context("No station session")?;
    let state = w.survival.as_ref().context("Missing survival state")?;
    let n = &state.needs;
    let cam = g.camera().context("Missing camera")?;
    ensure!(
        Some(o.source().connection) == f.frontier_source
            && o.source().player_id == 1
            && w.player_id == 1
    );
    ensure!(o
        .private()
        .is_some_and(|p| p.generation == 1 && p.player_id == 1));
    ensure!(state.life.generation == 1 && state.life.died_at.is_none() && w.hp == 100 && !w.flying);
    let b = Balance::read(g)?;
    let mut row = json!({
        "tick":o.tick(),"ack":w.last_ack(),"time":seconds(g)?,"player":w.player_id,
        "life":state.life.generation,"hp":w.hp,"position":w.authoritative_body().position,
        "body":w.body.position,"moving":w.pending.iter().any(|(_,i)|i.forward!=0. || i.strafe!=0.),
        "eye":cam.eye,"yaw":cam.view.yaw,"pitch":cam.view.pitch,
        "target":target(g),"inspection":g.inspection_target().map(|t|[t.id,t.revision]),
        "slot":w.inventory.selected,"inventory":w.inventory.revision,"geometry":w.equipment_geometry_revision,
        "balance":[b.left,b.right,b.stock,b.fuel], "faces":l.upload.faces, "ghost":l.upload.ghost,
        "status":receipt(g)?, "needs":[n.request_id,n.water,n.food,n.claim_in],
        "pond":drink_target(g),"protected":w.container_error.contains("仍有物料，不能拆除")
    });
    let mut devices = json!({});
    for id in [1, 2, 3, 5, 6, 8, 15] {
        let d = w
            .terrain
            .equipment
            .get(&id)
            .context("Missing station device")?;
        devices[id.to_string()] = json!([
            d.revision,
            d.enabled,
            d.opening,
            d.pump_reversed,
            d.reading.as_ref().map(|r| (&r.status, r.flow_m3_s))
        ]);
    }
    row["devices"] = devices;
    if detailed {
        row["facts"] = facts(g);
        row["feedback"] = json!(n.feedback);
        let slots: Vec<_> = w
            .inventory
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let a = s.as_ref()?;
                Some(json!([
                    i,
                    a.item_id,
                    a.quantity,
                    a.instance.map(|t| (authority::hash(t.uuid), t.durability))
                ]))
            })
            .collect();
        row["slots"] = json!(slots);
    }
    Ok(row)
}

impl Check {
    pub fn operation_failed(&mut self, c: &Controls, count: u64) {
        let Some(driver) = &self.operation else {
            return;
        };
        if driver.guard.verify(true).is_err() {
            return;
        }
        let f = c.game.frame();
        let row = json!({"passed":false,"profile":PROFILE,"index":driver.route.index,
            "controller":format!("{:?}",f.flow),"presented":count,"batches":driver.batches,
            "elapsed_ms":self.start.elapsed().as_millis(),"connected":f.connected,
            "local_running":f.local_running,"shutdown_pending":f.shutdown_pending,"local_error":f.local_error});
        let _ = self.log(row.clone());
        if let Ok(file) = File::create_new(self.out.join("result.json")) {
            let _ = serde_json::to_writer_pretty(file, &row);
        }
    }

    pub fn operation_presented(
        &mut self,
        window: &Window,
        c: &mut Controls,
        frame: &Presented,
        ui: Overlay,
        count: u64,
    ) -> Result<bool> {
        let d = self
            .operation
            .as_mut()
            .context("Missing operation driver")?;
        d.guard.verify(true)?;
        let step = d.route.step()?;
        let index = d.route.index;
        let dpi = window.scale_factor();
        let ppp = ui.output.full.pixels_per_point;
        ensure!(dpi == 1.25 && ppp == 1.25);
        ensure!(frame.size == [1280, 800] && window.inner_size() == PhysicalSize::new(1280, 800));
        ensure!(c.mode == Mode::Virtual && (c.focused || step == Focus) && !c.ui.editing());
        let l = &ui.station;
        let action = d.route.action(&d.startup, &ui, l.panel)?;
        let f = c.game.frame();
        ensure!(
            f.flow == frame.flow && !f.demo && !f.local_error && (!f.connected || f.local_running)
        );
        if f.flow == Flow::Home {
            ensure!(ui.menu_drawn && frame.landscape_seconds.is_some() && frame.solid == 0);
            ensure!(!f.connected && !f.local_running && !f.shutdown_pending && !f.world.ready);
            ensure!(f.frontier_source.is_none() && f.world.log.is_empty());
            ensure!(
                ui.drawing.devices == 0 && ui.drawing.glyphs == 0 && c.game.inspection().is_none()
            );
        }
        if action == "StartSurvival" {
            ensure!(f.flow == Flow::Home);
            d.guard.stopped(false)?;
        }
        let devices = f.world.terrain.equipment.len();
        let live = f.flow == Flow::World
            && matches!(devices, 14 | 15)
            && authority::ready(&c.game, devices);
        let ready = live
            && frame.scene.ready(false)
            && frame.solid > 0
            && ui.surface_ready
            && f.world.last_ack() > 0
            && devices == l.upload.faces.len()
            && ui.drawing.devices == devices
            && ui.drawing.solid > 0
            && ui.drawing.calls[0] > 0;
        if step == Enter && ready {
            d.guard.identity()?;
        }
        ensure!(frame.saved == d.shot().is_some() && (!frame.saved || ready));
        let detailed = matches!(step, Photo(_) | Mark(_));
        let reading = if live {
            sample(&c.game, l, detailed)?
        } else {
            Value::Null
        };
        let hit = step.label().and_then(|s| l.find(s));
        let mut drawing = ui.drawing.record();
        if !frame.saved {
            drawing.as_object_mut().unwrap().remove("rows");
        }
        let mut row = json!({
            "present":count,"size":frame.size,"dpi":dpi,"ppp":ppp,"stage":step.stage(),"index":index,"stops":d.route.stops,
            "flow":format!("{:?}",f.flow),"generation":f.generation,"source":f.frontier_source,
            "scope":format!("{:?}",f.scope),"ready":ready,"connected":f.connected,
            "local_running":f.local_running,"shutdown_pending":f.shutdown_pending,"local_error":f.local_error,
            "layout":l.record(hit.as_ref()),"consumes":l.consumes,"focus":ui.focus,
            "capture":format!("{:?}",c.game.capture()),"focused":c.focused,"action":action,
            "readback":frame.saved,"png":d.shot(),"near":frame.scene.current,"pending":frame.scene.pending,
            "columns":frame.scene.columns,"solid":frame.solid,"surface_ready":ui.surface_ready,
            "authority":reading,"drawing":drawing
        });
        if let Mark(s) = step {
            row["mark"] = json!(s);
        }
        if frame.saved || matches!(step, Verify(_)) {
            row["visible"] = json!(l.visible());
        }
        bind_pixels(&mut row, frame.saved, frame.rgba_sha256.as_deref())?;
        if let Some(request) = ui.request {
            c.dispatch_world(request, &NoPointer);
        }
        let closing = c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer);
        ensure!(closing == (action == "RequestExit"));
        let f = c.game.frame();
        row["after_panel"] = json!(format!("{:?}", c.ui.check_panel()));
        row["after_flow"] = json!(format!("{:?}", f.flow));
        row["after_scope"] = json!(format!("{:?}", f.scope));
        row["after_generation"] = json!(f.generation);
        row["after_source"] = json!(f.frontier_source);
        row["after_editing"] = json!(c.ui.editing());
        row["after_consumes"] = json!(c.ui.consumes());
        row["after_capture"] = json!(format!("{:?}", c.game.capture()));
        row["after_status"] = receipt(&c.game)?;
        if step == Stop && frame.flow == Flow::Home {
            row["manifest_bytes"] = json!(d.guard.stopped(true)?);
            row["identity_same"] = json!(true);
            row["lock_released"] = json!(true);
        }
        let us = self.log_at_present(row)?;
        if closing {
            return Ok(true);
        }
        let d = self.operation.as_mut().unwrap();
        let next = d
            .route
            .advance(Page {
                us,
                c,
                layout: l,
                ready,
                saved: frame.saved,
            })
            .with_context(|| format!("Operation step {index} ({})", step.stage()))?;
        if let Some(batch) = next {
            d.batches += 1;
            ensure!(d.batches <= 2048);
            let mut event = batch.send(c, &mut d.keys, dpi)?;
            event["batch"] = json!(d.batches);
            event["after_present"] = json!(count);
            event["panel"] = json!(format!("{:?}", c.ui.check_panel()));
            event["capture"] = json!(format!("{:?}", c.game.capture()));
            event["scope"] = json!(format!("{:?}", c.game.frame().scope));
            self.log(event)?;
        }
        Ok(false)
    }
}
