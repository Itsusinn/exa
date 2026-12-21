//! Godot objects are retained only on the owning bridge's main thread.
//! Terrain revisions do not track actor, inventory, journal or chest updates.
use super::{vector, GameBridge};
use exa_protocol::{Actor3d, ContainerSnapshot, GroundItem3d, InventoryEntry};
use godot::prelude::*;
use std::collections::BTreeMap;

type Rows<T> = Option<(Vec<T>, VarArray)>;

struct GroundView {
    connection: u64,
    life: Option<u32>,
    changed_at: Option<u64>,
    projection: GroundProjection,
}

#[derive(Clone)]
struct GroundProjection {
    items: VarArray,
    batches: VarArray,
}

#[derive(Default)]
struct Batch {
    ids: Vec<i64>,
    buffer: Vec<f32>,
}

// One transform per ID, including coincident drops. Preserve the server's
// ordered slice for selection; only the rendering projection is grouped.
fn batches(items: &[GroundItem3d], known: impl Fn(&str) -> bool) -> BTreeMap<&str, Batch> {
    let mut groups = BTreeMap::<&str, Batch>::new();
    for run in items.chunk_by(|a, b| a.item_id == b.item_id) {
        // Legacy names can all be different. They already share the
        // fallback miniature, so don't allocate one renderer per name.
        let kind = run[0].item_id.as_str();
        let group = groups
            .entry(if known(kind) { kind } else { "unknown" })
            .or_default();
        group.ids.reserve(run.len());
        group.buffer.reserve(run.len() * 12);
        for item in run {
            let [x, y, z] = item.position;
            group.ids.push(item.id.into());
            // MultiMesh.TRANSFORM_3D stores three rows of four floats.
            group
                .buffer
                .extend_from_slice(&[1., 0., 0., x, 0., 1., 0., y, 0., 0., 1., z]);
        }
    }
    groups
}

fn ground_row(m: &exa_client::session::Model, i: &GroundItem3d) -> Variant {
    vdict! { "id" => i64::from(i.id), "position" => vector(i.position), "item_id" => i.item_id.as_str(), "name" => m.item_label(&i.item_id) }
        .into_read_only().to_variant()
}

#[derive(Default)]
pub(super) struct SnapshotCache {
    generation: u64,
    actors: Rows<Actor3d>,
    offline_items: Rows<GroundItem3d>,
    ground: Option<GroundView>,
    wounds: Rows<exa_protocol::Wound>,
    remains: Rows<exa_protocol::RemainsView>,
    inventory: Rows<InventoryEntry>,
    slots: Rows<Option<InventoryEntry>>,
    load: exa_protocol::CarryLoad,
    journal: Rows<String>,
    container: Option<(Option<ContainerSnapshot>, VarDictionary)>,
}

// Compare the Rust projection before allocating any Godot objects. Clone of a
// read-only Godot array shares storage; rebuilding replaces, never mutates it.
fn rows<'a, T: PartialEq + Clone + 'a>(
    cache: &mut Rows<T>,
    values: impl Iterator<Item = &'a T> + Clone,
    encode: impl Fn(&T) -> Variant,
) -> VarArray {
    if let Some((previous, array)) = cache {
        if previous.iter().eq(values.clone()) {
            return array.clone();
        }
    }
    let source: Vec<_> = values.cloned().collect();
    let array = source
        .iter()
        .map(encode)
        .collect::<VarArray>()
        .into_read_only();
    *cache = Some((source, array.clone()));
    array
}

fn stack(model: &exa_client::session::Model, item: &InventoryEntry) -> VarDictionary {
    let limit = model
        .item_registry
        .as_ref()
        .map_or(exa_protocol::ITEM_STACK_LIMIT, |r| {
            r.stack_limit(&item.item_id)
        });
    let def = model
        .item_registry
        .as_ref()
        .and_then(|r| r.get(&item.item_id));
    let (verb, amount) = match def.and_then(|d| d.effect) {
        Some(exa_protocol::UseEffect::Food(n)) => ("食用", n),
        Some(exa_protocol::UseEffect::Water(n)) => ("饮用", n),
        None => ("", 0),
    };
    let mut row = vdict! {
        "use_verb"=>verb,"restore"=>i64::from(amount),
        "item_id" => item.item_id.as_str(), "name" => model.item_label(&item.item_id),
        "stack_limit" => i64::from(limit), "quantity" => i64::from(item.quantity),
        "mass_g" => i64::from(def.and_then(|d| d.mass_g).unwrap_or_default()) * i64::from(item.quantity),
        "volume_ml" => i64::from(def.and_then(|d| d.volume_ml).unwrap_or_default()) * i64::from(item.quantity)
    };
    if let Some(instance) = item.instance {
        row.set(
            "instance_id",
            format!("{:032x}", u128::from_be_bytes(instance.uuid)).as_str(),
        );
        row.set("durability", i64::from(instance.durability));
        row.set(
            "durability_max",
            i64::from(def.and_then(|d| d.durability_max).unwrap_or_default()),
        );
    }
    row
}

impl SnapshotCache {
    fn ground_items(&mut self, m: &exa_client::session::Model) -> GroundProjection {
        let encode = |i: &GroundItem3d| ground_row(m, i);
        let Some(online) = m.online() else {
            self.ground = None;
            return GroundProjection {
                items: rows(&mut self.offline_items, m.ground_items().iter(), encode),
                batches: VarArray::new().into_read_only(),
            };
        };
        // Page staging and empty deltas do not change the published rows.
        // Keep the same array identity so Godot can skip scene updates too.
        let connection = online.source().connection;
        let life = m.survival.as_ref().map(|s| s.life.generation);
        let changed_at = online.ground_changed_at();
        if let Some(cached) = &self.ground {
            if cached.connection == connection
                && cached.life == life
                && cached.changed_at == changed_at
            {
                return cached.projection.clone();
            }
        }
        let source = m.ground_items();
        let projection = if source.len() > exa_protocol::frontier::ground::INLINE_LIMIT {
            let batches = batches(source, |id| {
                m.item_registry
                    .as_ref()
                    .is_some_and(|r| r.get(id).is_some())
            })
            .into_iter()
            .map(|(kind, batch)| {
                let ids = PackedInt64Array::from(batch.ids.as_slice());
                let buffer = PackedFloat32Array::from(batch.buffer.as_slice());
                vdict! { "item_id" => kind, "ids" => &ids, "buffer" => &buffer }
                    .into_read_only()
                    .to_variant()
            })
            .collect::<VarArray>()
            .into_read_only();
            GroundProjection {
                items: VarArray::new().into_read_only(),
                batches,
            }
        } else {
            GroundProjection {
                items: source
                    .iter()
                    .map(encode)
                    .collect::<VarArray>()
                    .into_read_only(),
                batches: VarArray::new().into_read_only(),
            }
        };
        self.ground = Some(GroundView {
            connection,
            life,
            changed_at,
            projection: projection.clone(),
        });
        projection
    }

    fn container(&mut self, m: &exa_client::session::Model) -> VarDictionary {
        let current = &m.container;
        if let Some((previous, view)) = &self.container {
            if previous == current {
                return view.clone();
            }
        }
        let view = current.as_ref().map_or_else(VarDictionary::new, |c| {
            let items = c.items.iter()
                .map(|i| stack(m, i).into_read_only().to_variant())
                .collect::<VarArray>().into_read_only();
            let name = m.item_registry.as_ref().and_then(|r| r.block_item_id(m.terrain.get(c.position))).map(|id| m.item_label(id)).unwrap_or("容器");
            vdict! { "name" => name, "position" => Vector3i::new(c.position[0],c.position[1],c.position[2]),
                "revision" => c.revision as i64, "items" => &items, "capacity" => exa_protocol::CONTAINER_SLOTS as i64 }
        }).into_read_only();
        self.container = Some((current.clone(), view.clone()));
        view
    }
}

#[godot_api(secondary)]
impl GameBridge {
    // The existing particle ambiguity limit applies only to feedback. Pickup
    // input and target selection never depend on this list or render batches.
    #[func]
    fn pickup_effect_rows(&self, limit: u32) -> VarArray {
        let m = &self.session.model;
        let body = vector(m.body.position);
        m.ground_items()
            .iter()
            .filter(|i| vector(i.position).distance_to(body) < 2.)
            .take(limit.saturating_add(1) as usize)
            .map(|i| ground_row(m, i))
            .collect::<VarArray>()
            .into_read_only()
    }

    #[func]
    pub(super) fn snapshot(&self) -> VarDictionary {
        let m = &self.session.model;
        let mut cache = self.snapshots.borrow_mut();
        if cache.generation != self.session.generation {
            *cache = SnapshotCache {
                generation: self.session.generation,
                ..Default::default()
            };
        }
        let scene = m.online().and_then(|s| s.scene());
        let actors = rows(
            &mut cache.actors,
            m.actors.iter().filter(|a| {
                a.id != m.player_id && scene.is_none_or(|s| s.driven_by(a.id).is_none())
            }),
            |a| {
                vdict! { "id" => i64::from(a.id), "kind" => i64::from(a.kind),
                "position" => vector(a.position), "yaw" => a.yaw,
                "hp" => a.hp, "max_hp" => a.max_hp }
                .into_read_only()
                .to_variant()
            },
        );
        let items = cache.ground_items(m);
        let inventory = rows(
            &mut cache.inventory,
            m.inventory.slots.iter().flatten(),
            |i| stack(m, i).into_read_only().to_variant(),
        );
        if cache
            .slots
            .as_ref()
            .is_none_or(|(slots, _)| *slots != m.inventory.slots)
        {
            cache.load = m
                .item_registry
                .as_ref()
                .map(|r| m.inventory.load(r))
                .unwrap_or_default();
        }
        let inventory_slots = rows(&mut cache.slots, m.inventory.slots.iter(), |slot| {
            slot.as_ref()
                .map_or_else(VarDictionary::new, |i| stack(m, i))
                .into_read_only()
                .to_variant()
        });
        let journal = rows(&mut cache.journal, m.log.iter().map(|e| &e.text), |text| {
            text.to_variant()
        });
        let survival = m.survival.as_deref();
        let needs = survival.map(|s| &s.needs);
        let wounds = rows(
            &mut cache.wounds,
            needs.into_iter().flat_map(|n| n.wounds.iter()),
            |w| {
                vdict! { "damage"=>w.damage, "bleeding"=>w.bleeding, "bandaged"=>w.bandaged }
                    .into_read_only()
                    .to_variant()
            },
        );
        let dressing = needs.and_then(|n| n.dressing);
        let rest = needs.and_then(|n| n.rest);
        use exa_protocol::{Cold, Shelter};
        let t = needs.map(|n| n.thermal).unwrap_or_default();
        let cold = match t.cold {
            Cold::Normal => "",
            Cold::Chilly => "寒冷",
            Cold::Hypothermia => "失温",
            Cold::Severe => "严重失温",
        };
        let shelter = match t.shelter {
            Shelter::Surveying => "感知中",
            Shelter::Open => "露天",
            Shelter::Covered => "遮顶",
            Shelter::Enclosed => "庇护",
        };
        let life = survival.map(|s| s.life);
        use exa_protocol::DeathCause;
        let cause = match survival.and_then(|s| s.death_cause) {
            None => "",
            Some(DeathCause::Unknown) => "死因未知",
            Some(DeathCause::Combat) => "战斗",
            Some(DeathCause::BloodLoss) => "失血",
            Some(DeathCause::Dehydration) => "脱水",
            Some(DeathCause::Starvation) => "饥饿",
            Some(DeathCause::Hypothermia) => "失温",
            Some(DeathCause::OutOfWorld) => "坠出世界",
        };
        let (death_day, death_hour, death_minute) = life
            .and_then(|l| l.died_at)
            .map(|c| c.calendar())
            .unwrap_or_default();
        let remains = rows(
            &mut cache.remains,
            survival.into_iter().flat_map(|s| s.remains.iter()),
            |bag| {
                vdict! {"id"=>bag.id as i64, "position"=>vector(bag.position), "stacks"=>i64::from(bag.stacks), "reachable"=>bag.reachable}
                .into_read_only().to_variant()
            },
        );
        let container = cache.container(m);
        let (mode, (day, hour, minute)) = m.calendar.map_or(("", (0, 0, 0)), |(mode, clock)| {
            let name = match mode {
                exa_protocol::GameMode::Sandbox => "sandbox",
                exa_protocol::GameMode::Survival => "survival",
            };
            (name, clock.calendar())
        });
        // Only the fresh outer dictionary belongs to the caller. Every shared
        // collection inside is frozen, including the individual row dictionaries.
        vdict! {
            "frontier"=>&self.frontier_scene(),
            "wounds"=>&wounds, "dressing_id"=>dressing.map_or(0, |d| d.action_id as i64),
            "dressing_part"=>dressing.map_or(-1, |d| d.part as i32),
            "dressing_remaining"=>dressing.map_or(0,|d| d.remaining), "dressing_ticks"=>exa_protocol::DRESSING_TICKS,
            "food"=>needs.map_or(0,|v|v.food),"water"=>needs.map_or(0,|v|v.water),
            "temperature"=>t.temperature, "temperature_change"=>i32::from(t.change),
            "cold"=>cold, "shelter"=>shelter, "snow_ground"=>t.snow, "high_ground"=>t.high,
            "night"=>t.night, "active_motion"=>t.active, "cold_damage_in"=>t.damage_in,
            "cold_blocks_heal"=>matches!(t.cold, Cold::Hypothermia | Cold::Severe),
            "fatigue"=>needs.map_or(0,|v|v.fatigue),
            "melee_ticks"=>needs.map_or(0,|v|v.melee_ticks),
            "rest_id"=>rest.map_or(0,|r|r.action_id as i64),
            "rest_remaining"=>rest.map_or(0,|r|r.remaining_seconds),
            "healing_blocked"=>rest.is_some_and(|r|r.healing_blocked),
            "heal_in"=>rest.map_or(0,|r|r.heal_in),
            "damage_in"=>needs.map_or(0,|v|v.damage_in),
            "near_spawn"=>needs.is_some_and(|v|v.near_spawn),
            "claim_in"=>needs.map_or(0,|v|v.claim_in),
            "forage_in"=>needs.map_or(0,|v|v.forage_in),
            "needs_request"=>needs.map_or(0,|v|v.request_id as i64),
            "needs_feedback"=>needs.map_or("",|v|v.feedback.as_str()),
            "life_generation" => life.map_or(0, |l| i64::from(l.generation)), "dead" => m.dead(),
            "death_cause" => cause, "death_day" => death_day as i64, "death_hour" => death_hour, "death_minute" => death_minute,
            "remains" => &remains,
            "game_mode" => mode, "world_day" => day as i64, "world_hour" => hour, "world_minute" => minute,
            "elapsed_seconds" => m.calendar.map_or(-1, |(_, clock)| clock.elapsed_seconds() as i64),
            "ready" => m.ready, "demo" => self.session.demo(),
            "local_running" => self.session.local_running(), "local_error" => self.session.local_error,
            "shutdown_pending" => self.session.shutdown_pending(),
            "connected" => self.session.connected(), "status" => self.session.status.as_str(),
            "generation" => self.session.generation as i64, "revision" => m.revision as i64,
            "equipment_revision" => m.equipment_revision as i64,
            "equipment_geometry_revision" => m.equipment_geometry_revision as i64,
            "equipment_count" => m.terrain.equipment.len() as i64,
            "equipment_axis" => i64::from(self.session.equipment_axis),
            "loaded_sections" => m.terrain.blocks.len() as i64,
            "position" => vector(self.movement.position()), "body_position" => vector(m.body.position),
            "grounded" => m.body.grounded, "hp" => m.hp, "player_id" => i64::from(m.player_id),
            "flying" => m.flying,
            "pending" => m.pending.len() as i64,
            "spawn_rotation" => Vector2::new(m.spawn_rotation[0], m.spawn_rotation[1]),
            "carry_mass_g" => cache.load.mass_g as i64, "carry_volume_ml" => cache.load.volume_ml as i64,
            "carry_unmeasured" => cache.load.unmeasured as i64,
            "inventory_slots" => &inventory_slots, "inventory_revision" => m.inventory.revision as i64,
            "selected_slot" => i64::from(m.inventory.selected), "stack_limit" => exa_protocol::ITEM_STACK_LIMIT,
            "container" => &container, "container_error" => m.container_error.as_str(),
            "actors" => &actors, "items" => &items.items, "ground_batches" => &items.batches,
            "ground_count" => m.ground_items().len() as i64, "inventory" => &inventory, "journal" => &journal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_drops_keep_id_position_pairs_across_removals_and_unknown_names() {
        let row = |id, name: &str, x| GroundItem3d {
            id,
            item_id: name.to_owned(),
            position: [x, 7., -3.],
            instance: None,
        };
        let mut rows = vec![
            row(u32::MAX, "exa:stone", 8.),
            row(4, "legacy:first", -4.),
            row(9, "exa:stone", 8.),
            row(1, "exa:stone", -2.),
            row(0, "legacy:second", 2.),
        ];
        let known = |id: &str| id == "exa:stone";
        let initial = batches(&rows, known);
        assert_eq!(initial.len(), 2);
        assert_eq!(initial["unknown"].ids, [4, 0]);
        assert_eq!(initial["exa:stone"].ids, [i64::from(u32::MAX), 9, 1]);
        drop(initial);
        rows.remove(2);
        let next = batches(&rows, known);
        let stone = &next["exa:stone"];
        assert_eq!(stone.ids, [i64::from(u32::MAX), 1]);
        assert_eq!(stone.buffer.len(), 24);
        assert_eq!(
            &stone.buffer[12..],
            &[1., 0., 0., -2., 0., 1., 0., 7., 0., 0., 1., -3.]
        );
    }
}
