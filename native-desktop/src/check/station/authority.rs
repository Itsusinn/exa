//! Check authoritative inventory and devices every frame. Log snapshots at audit boundaries.
use super::{plan::*, Drawing, Layout, Stage};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    crafting::Event, industry::equipment_ports, utility::UtilityInventory, Controller,
};
use ring::digest::{digest, SHA256};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Book {
    hammer: Option<[u8; 16]>,
    last: Option<(u64, u64, usize)>,
    progress: Option<u64>,
    tick: u64,
    ack: u32,
    generation: u64,
    slots: Value,
    facts: Value,
    position: [f32; 3],
    selected: u8,
}
pub(super) fn expected(rev: usize) -> Result<(BTreeMap<&'static str, i32>, u32)> {
    ensure!(rev <= 30);
    let mut totals = BTreeMap::from(RAW);
    let mut wear = 0u32;
    for (_, _, w, changes) in JOBS.iter().take(rev) {
        wear += *w;
        for &(item, n) in *changes {
            *totals.entry(item).or_default() += n;
        }
    }
    for &(_, _, slot, _, _) in PLAN.iter().take(rev.saturating_sub(15)) {
        *totals
            .get_mut(BAR[slot])
            .context("device has not been crafted")? -= 1;
    }
    totals.retain(|_, v| *v != 0);
    Ok((totals, 40 - wear))
}

pub(super) fn hash(id: [u8; 16]) -> String {
    digest(&SHA256, &id)
        .as_ref()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}

fn devices(g: &Controller, l: &Layout) -> Result<(Value, Value)> {
    let map = &g.frame().world.terrain.equipment;
    let mut devices = Vec::new();
    let mut facts = Vec::new();
    ensure!(map.len() <= 15 && l.upload.faces.len() == map.len());
    for (i, &(x, z, slot, _, _)) in PLAN.iter().take(map.len()).enumerate() {
        let id = i as u64 + 1;
        let d = map.get(&id).context("missing device")?;
        ensure!(d.id == id && d.valid() && d.kind.item_id() == BAR[slot] && d.origin == [x, 48, z]);
        ensure!(
            d.axis == 0
                && d.is_empty()
                && !d.enabled
                && !d.unit_enabled
                && !d.pump_reversed
                && d.contents.is_empty()
                && d.internal_energy_j == 0.
        );
        let stock = match (id, d.utility) {
            (8, Some(UtilityInventory::DrinkingWater(0)))
            | (15, Some(UtilityInventory::Fuel(0))) => Some(0),
            (8 | 15, _) => anyhow::bail!("unexpected stock"),
            (_, None) => None,
            _ => anyhow::bail!("unexpected device stock type"),
        };
        if matches!(id, 1 | 5) {
            let s = d.tank_size_or_default();
            ensure!((s.diameter, s.height) == (2, 3));
        }
        if id == 3 {
            ensure!(d.opening == 1.);
        }
        if (2..=5).contains(&id) {
            let left = equipment_ports(&map[&(id - 1)]);
            let right = equipment_ports(d);
            let a = left.get(1).context("missing outlet")?;
            let b = right.first().context("missing inlet")?;
            ensure!(
                a.position == [27. + id as f32, 48.5, 40.5]
                    && a.position == b.position
                    && a.normal == [1, 0, 0]
                    && b.normal == [-1, 0, 0]
            );
        }
        let faces = *l
            .upload
            .faces
            .get(&id)
            .context("missing rendered face mask")?;
        // Compare persistent facts without transient readings or rendered connections.
        facts.push(json!([
            d.id,
            d.revision,
            d.kind.item_id(),
            d.origin,
            d.axis,
            d.pipe_ends,
            d.tank_size,
            d.column_design,
            stock,
            d.contents,
            d.internal_energy_j,
            d.enabled,
            d.unit_enabled,
            d.opening,
            d.pump_reversed,
            d.thermal
        ]));
        devices.push(json!({"id":id,"kind":d.kind.item_id(),"origin":d.origin,"revision":d.revision,"axis":d.axis,"enabled":d.enabled,"opening":d.opening,"stock":stock,"contents":d.contents,"internal_energy_j":d.internal_energy_j,"reading":d.reading,"faces":faces}));
    }
    if map.len() == 15 {
        for (id, mask) in [
            (7, 32),
            (9, 34),
            (10, 2),
            (11, 34),
            (12, 18),
            (13, 2),
            (14, 32),
        ] {
            ensure!(l.upload.faces.get(&id) == Some(&mask));
        }
    }
    Ok((json!(devices), json!(facts)))
}

pub(super) fn ready(g: &Controller, n: usize) -> bool {
    let f = g.frame();
    let w = f.world;
    f.connected
        && f.local_running
        && f.frontier_source.is_some()
        && w.ready
        && w.body.grounded
        && w.terrain.equipment.len() == n
        && g.craft_state().owner.is_some()
        && w.survival.is_some()
        && g.camera().is_some()
        && w.online()
            .is_some_and(|o| o.allows_input() && o.private().is_some() && o.tick().is_some())
}

impl Book {
    // The first active update may already show progress. Record the unpaid inventory once.
    fn snapshot(
        &mut self,
        state: (u64, u64, usize),
        active: Option<(u64, u16, u16)>,
        saved: bool,
    ) -> bool {
        let changed = self.last.replace(state) != Some(state);
        let first = active.is_some_and(|(id, total, left)| {
            left > 0 && left < total && self.progress.replace(id) != Some(id)
        });
        changed || first || saved
    }

    pub fn read(
        &mut self,
        g: &Controller,
        l: &Layout,
        stage: Stage,
        reopen: bool,
        saved: bool,
    ) -> Result<Value> {
        let f = g.frame();
        let w = f.world;
        let o = w.online().context("offline")?;
        let source = o.source().connection;
        let tick = o.tick().context("missing tick")?;
        let ack = w.last_ack();
        let survival = w.survival.as_ref().context("missing survival state")?;
        ensure!(survival.needs.claim_in == 0 && survival.life.died_at.is_none());
        let life = survival.life.generation;
        ensure!(
            life == 1
                && o.allows_input()
                && Some(source) == f.frontier_source
                && o.source().player_id == w.player_id
        );
        ensure!(o
            .private()
            .is_some_and(|p| p.generation == life && p.player_id == w.player_id));
        ensure!(
            w.hp == 100
                && !w.dead()
                && !w.flying
                && w.body.grounded
                && w.container_error.is_empty()
        );
        let position = w.authoritative_body().position;
        let body = w.body.position;
        for [x, y, z] in [body, position] {
            ensure!(x.is_finite() && z.is_finite() && (y - 48.).abs() < 0.01);
        }
        let cam = g.camera().context("missing camera")?;
        let moving = w
            .pending
            .iter()
            .any(|(_, i)| i.forward != 0. || i.strafe != 0.);
        let inventory = w.inventory.revision;
        let count = w.terrain.equipment.len();
        let slot = w.inventory.selected;
        let fresh = self.last.is_none_or(|v| v.0 != source);
        ensure!(tick >= self.tick);
        if fresh {
            ensure!(
                stage == Stage::Enter && inventory == 0 && count == if reopen { 15 } else { 0 }
            );
            if reopen {
                ensure!(
                    self.last.is_some() && f.generation > self.generation && slot == self.selected
                );
                ensure!(position
                    .into_iter()
                    .zip(self.position)
                    .all(|(x, y)| (x - y).abs() < 0.01));
            } else {
                ensure!(self.last.is_none() && position[0] == 30.5 && position[2] == 43.5);
            }
        } else {
            ensure!(self.generation == f.generation && ack >= self.ack);
            let (_, old, n) = self.last.unwrap();
            ensure!(
                inventory == old
                    || inventory == old + 1 && matches!(stage, Stage::Progress | Stage::Placed)
            );
            ensure!(count == n || count == n + 1 && stage == Stage::Placed);
        }
        let rev = if reopen {
            ensure!(inventory == 0);
            30
        } else {
            usize::try_from(inventory)?
        };
        let (want, durability) = expected(rev)?;
        let mut actual = BTreeMap::new();
        let mut slots = Vec::new();
        ensure!(w.inventory.slots.len() == 36);
        for (i, s) in w.inventory.slots.iter().enumerate() {
            let Some(item) = s else { continue };
            ensure!(item.quantity > 0);
            *actual.entry(item.item_id.as_str()).or_insert(0i32) += i32::try_from(item.quantity)?;
            if item.item_id == HAMMER {
                let t = item.instance.context("missing hammer")?;
                ensure!(
                    i == 1
                        && item.quantity == 1
                        && t.uuid != [0; 16]
                        && *self.hammer.get_or_insert(t.uuid) == t.uuid
                        && t.durability == durability
                );
                ensure!(
                    w.item_registry
                        .as_ref()
                        .and_then(|r| r.get(HAMMER))
                        .and_then(|d| d.durability_max)
                        == Some(40)
                );
            } else {
                ensure!(item.instance.is_none());
            }
            if rev == 0 {
                ensure!((9..15).contains(&i) && item.item_id == RAW[i - 9].0);
            }
            if rev >= 15 {
                ensure!(if i < 9 {
                    item.item_id == BAR[i]
                } else {
                    matches!((i, item.item_id.as_str()), (9, WOOD) | (14, COAL))
                });
            }
            slots.push(json!([
                i,
                item.item_id,
                item.quantity,
                item.instance.map(|t| t.durability)
            ]));
        }
        ensure!(actual == want);
        let slots = json!(slots);
        if self.last.is_some_and(|(_, r, _)| r == inventory) || reopen {
            ensure!(slots == self.slots);
        }
        let v = g.craft_state();
        let owner = v.owner.context("missing craft state")?;
        ensure!(
            owner.progression.profession().is_none()
                && matches!(v.event, None | Some(Event::Started | Event::Completed))
        );
        let xp: Vec<_> = v.skills.iter().map(|s| s.xp).collect();
        let jobs = rev.min(15) as u8;
        ensure!(xp == [jobs.min(3) * 2, 0, jobs.saturating_sub(3) * 2]);
        let active = owner.active.as_ref().map(|a| {
            (
                a.action_id,
                &a.recipe_id,
                a.target_slot,
                a.total_ticks,
                a.remaining_ticks,
            )
        });
        let snapshot = self.snapshot(
            (source, inventory, count),
            active.as_ref().map(|a| (a.0, a.3, a.4)),
            saved,
        );
        let craft = json!({"request":owner.request_id,"result":owner.result.as_ref().map(|r|r.request_id),"event":v.event.map(|e|format!("{e:?}")),"pending":v.pending_id,"selection":v.selection.map(|s|(s.recipe_id,s.target_slot)),"active":active,"xp":xp});
        let mut row = json!({"tick":tick,"ack":ack,"player":w.player_id,"life":life,"position":position,"body":body,"eye":cam.eye,"yaw":cam.view.yaw,"pitch":cam.view.pitch,"moving":moving,"slot":slot,"inventory":inventory,"geometry":w.equipment_geometry_revision,"count":count,"target":g.industry().and_then(|b|b.target.map(|d|d.id)),"preview":null,"craft":craft});
        if snapshot {
            let (devices, facts) = devices(g, l)?;
            if reopen {
                ensure!(facts == self.facts);
            }
            self.facts = facts;
            row["slots"] = slots.clone();
            row["devices"] = devices;
            row["hammer_same"] = json!(self.hammer.is_some());
            row["hammer_sha256"] = json!(self.hammer.map(hash));
        }
        self.slots = slots;
        self.position = position;
        self.selected = slot;
        self.generation = f.generation;
        self.ack = ack;
        self.tick = tick;
        Ok(row)
    }
}
pub(super) fn preview(
    i: usize,
    g: &mut Controller,
    layout: &Layout,
    drawing: &Drawing,
) -> Result<Value> {
    let (x, z, slot, adjacent, faces) = PLAN[i];
    // Intersect the camera ray with the F0 plane before checking placement and occlusion.
    let camera = g.camera().context("missing preview camera")?;
    let [ex, ey, ez] = camera.eye;
    let distance = (48. - ey) / camera.view.pitch.tan();
    ensure!(distance > 0.);
    ensure!((ex + camera.view.yaw.sin() * distance).floor() == x as f32);
    ensure!((ez - camera.view.yaw.cos() * distance).floor() == z as f32);
    let terrain = &g.frame().world.terrain;
    // Stable IDs from model/src/block.rs identify planks, sandstone and shoreline water.
    let floor = if matches!(z, 40 | 37) { 7 } else { 10 };
    ensure!(terrain.get([x, 47, z]) == floor && terrain.get([x, 48, z]) == 0);
    ensure!(terrain.get([26, 47, 39]) == 6);
    let build = g.industry().context("missing placement state")?;
    ensure!(build.target.is_none() && !build.route.active && build.route.pending.is_none());
    ensure!(build.slot() as usize == slot && build.inventory_revision() == 15 + i as u64);
    ensure!(build.error.is_empty() && build.axis == 0 && build.quantity > 0);
    let p = build.preview.context("placement ray missed the ground")?;
    ensure!(p.blocked.is_none() && p.device.origin == [x, 48, z] && p.device.axis == 0);
    ensure!(p.device.kind.item_id() == BAR[slot] && build.selected == Some(p.device.kind));
    ensure!(p.wire_faces == faces);
    ensure!(
        layout.upload.ghost == Some((p.device.origin, faces, true))
            && drawing.preview > 0
            && drawing.calls[1] > 0
    );
    let label = g.frame().world.item_label(BAR[slot]);
    ensure!(
        layout.has(&format!("{label} · 右键建造")),
        "incomplete placement hint"
    );
    let hints = g.utility_preview_hints();
    if adjacent < 0 {
        ensure!(hints.is_none());
        layout.hints(None, None)?;
        return Ok(
            json!({"origin":p.device.origin,"kind":BAR[slot],"faces":faces,"floor":floor,"water":null,"power":null}),
        );
    }
    let h = hints.context("missing shared preview hints")?;
    let water = match i + 1 {
        6 => Some("近区常压罐 #1 · 水源 (26, 47, 39)"),
        8 => Some("近区常压罐 #5 · 使用罐内原水"),
        _ => None,
    };
    ensure!(h.server_status.is_none() && h.water.as_deref() == water);
    ensure!(
        h.power.starts_with(&format!(
            "近区推断（范围外接线未知，以服务端为准）· 相邻电缆 {adjacent} 段，"
        )),
        "Nearby cable count mismatch"
    );
    let summary = if BAR[slot] == CABLE || adjacent > 0 {
        "同网未见发电机。"
    } else {
        "未见接线，需与电缆面相邻。"
    };
    ensure!(h.power.ends_with(summary));
    layout.hints(water, Some(&h.power))?;
    Ok(
        json!({"origin":p.device.origin,"kind":BAR[slot],"faces":faces,"floor":floor,"water":water,"power":h.power}),
    )
}

#[test]
fn first_progress_payment_and_reconnect_have_separate_snapshots() {
    for first in [60, 52] {
        let mut b = Book::default();
        let raw = (42, 0, 0);
        assert!(b.snapshot(raw, None, false));
        assert!(!b.snapshot(raw, None, false));
        assert_eq!(b.snapshot(raw, Some((1, 60, first)), false), first < 60);
        assert_eq!(b.snapshot(raw, Some((1, 60, 51)), false), first == 60);
        assert!(!b.snapshot(raw, Some((1, 60, 50)), false));
        assert!(b.snapshot(raw, Some((1, 60, 49)), true));
        assert!(b.snapshot((42, 1, 0), None, false));
        assert!(!b.snapshot((42, 1, 0), None, false));
        assert!(b.snapshot((42, 1, 0), Some((2, 60, 43)), false));
        assert!(b.snapshot((42, 1, 1), None, false));
        assert!(b.snapshot((43, 1, 1), None, false));
    }
}
