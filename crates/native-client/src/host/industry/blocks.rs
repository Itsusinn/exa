//! Read-only crosshair suggestions. The server validates every edit against its own snapshot.
use crate::{
    input::View,
    inventory::{Gather, Target},
};
use exa_client::{
    presentation::{actor_in_front, overlaps_block, ActorHint, InteractionObstacles, WorldHit},
    session::Model,
};
use exa_protocol::{
    block_parts, container_block, placed_block, valid_block, AIR, HOTBAR_SLOTS, WATER,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    Occupied,
    SelfCollision,
    Actor,
    Drop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub cell: [i32; 3],
    /// The world orientation, including furniture and partial road steps.
    pub block: u8,
    pub blocked: Option<Blocked>,
}

fn obstruction(m: &Model, cell: [i32; 3], block: u8) -> Option<Blocked> {
    if cell[1] <= 0
        || m.terrain.get(cell) != AIR
        || m.terrain.equipment.at_cell(cell).next().is_some()
    {
        return Some(Blocked::Occupied);
    }
    if overlaps_block(m.body.position, cell, block) {
        return Some(Blocked::SelfCollision);
    }
    if m.actors.iter().any(|a| {
        a.hp > 0 && !(a.kind == 0 && a.id == m.player_id) && overlaps_block(a.position, cell, block)
    }) || exa_client::presentation::frontier_occupies(m, cell, block)
    {
        return Some(Blocked::Actor);
    }
    m.ground_items()
        .iter()
        .any(|d| d.position.map(|v| v.floor() as i32) == cell)
        .then_some(Blocked::Drop)
}

/// Require a known floor, four two-block walls and standing room. Never infer walls from missing chunks.
pub fn narrow_pit(m: &Model) -> bool {
    let [x, y, z] = m.body.position.map(|v| v.floor() as i32);
    let full = |cell| {
        let b = m.terrain.get(cell);
        valid_block(b) && !matches!(b, AIR | WATER) && block_parts(b).is_none()
    };
    m.body.grounded
        && full([x, y - 1, z])
        && [y, y + 1].into_iter().all(|h| {
            m.terrain.get([x, h, z]) == AIR
                && [[x - 1, h, z], [x + 1, h, z], [x, h, z - 1], [x, h, z + 1]]
                    .into_iter()
                    .all(full)
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Harvest {
    Available,
    Floor,
    Full,
    /// Closed containers reveal neither contents nor emptiness.
    EmptyFirst {
        bag_full: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockHint {
    pub cell: [i32; 3],
    pub block: u8,
    /// None for an obscured or unmapped surface. Placement keeps its own blockers.
    pub harvest: Option<Harvest>,
    pub place: Option<Placement>,
}

/// Current captions and the independent placement preview share the same interaction ray.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crosshair {
    pub(super) static_surface: Option<WorldHit>,
    pub actor: Option<ActorHint>,
    pub target: Option<Target>,
    pub gather: Option<Gather>,
    pub block: Option<BlockHint>,
}

impl Crosshair {
    pub(super) fn read(m: &Model, view: View, preview: bool) -> Option<Self> {
        let scene = m.online().and_then(|o| o.scene());
        let obstacles = if let Some(scene) = scene {
            if scene.driven_by(m.player_id).is_some() {
                return None;
            }
            let o = scene.obstacles();
            InteractionObstacles::new(o.vehicles.boxes(), o.residents)?
        } else {
            InteractionObstacles::default()
        };
        let aim = obstacles.aim(&m.terrain, m.body.position, view.yaw, view.pitch)?;
        let static_surface = aim.static_surface;
        let actor = actor_in_front(m, &aim);
        let block = aim
            .surface
            .filter(|hit| preview && hit.equipment.is_none())
            .and_then(|hit| BlockHint::surface(m, view, hit, actor.is_none()));
        if actor.is_some() {
            return Some(Self {
                static_surface,
                actor,
                block,
                ..Self::default()
            });
        }
        let target = aim.surface.and_then(|hit| {
            if let Some(id) = hit.equipment {
                let revision = m.terrain.equipment.get(&id)?.revision;
                Some(Target::Equipment { id, revision })
            } else {
                obstacles
                    .container_reachable(&m.terrain, m.body.position, hit.position)
                    .then_some(Target::Container(hit.position))
            }
        });
        let gather = aim.gather.map(|(_, b)| {
            if b == WATER {
                Gather::Drink
            } else {
                Gather::Berries
            }
        });
        Some(Self {
            static_surface,
            actor,
            target,
            gather,
            block,
        })
    }
}

impl BlockHint {
    #[cfg(test)]
    fn read(m: &Model, view: View) -> Option<Self> {
        Crosshair::read(m, view, true)?.block
    }

    fn surface(m: &Model, view: View, hit: WorldHit, visible: bool) -> Option<Self> {
        let registry = m.item_registry.as_ref()?;
        let block = m.terrain.get(hit.position);
        let harvest = registry.block_item_id(block).filter(|_| visible).map(|id| {
            if hit.position[1] <= 0 {
                return Harvest::Floor;
            }
            let bag_full = !m.inventory.slots.iter().any(|slot| {
                slot.as_ref().is_none_or(|s| {
                    s.item_id == id && s.instance.is_none() && s.quantity < registry.stack_limit(id)
                })
            });
            if container_block(block) {
                Harvest::EmptyFirst { bag_full }
            } else if bag_full {
                Harvest::Full
            } else {
                Harvest::Available
            }
        });
        let slot = usize::from(m.inventory.selected);
        let place = m
            .inventory
            .slots
            .get(slot)
            .and_then(Option::as_ref)
            .filter(|s| slot < HOTBAR_SLOTS && s.quantity > 0 && hit.normal != [0; 3])
            .and_then(|s| registry.item_block(&s.item_id))
            .map(|held| {
                let cell = std::array::from_fn(|i| hit.position[i] + hit.normal[i]);
                let block = placed_block(held, view.yaw);
                Placement {
                    cell,
                    block,
                    blocked: obstruction(m, cell, block),
                }
            });
        Some(Self {
            cell: hit.position,
            block,
            harvest,
            place,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_client::session::Session;
    use exa_protocol::{
        GroundItem3d, InventoryEntry, BIRCH_WOOD, CHEST, PLANK, RATION, STONE, WATER,
    };

    const AIM: View = View { yaw: 0., pitch: 0. };
    const CELL: [i32; 3] = [-3, 2, 7];

    fn sample() -> Model {
        let mut s = Session::default();
        s.load_demo();
        let m = &mut s.model;
        m.terrain = exa_simulation::grid::Grid::unknown();
        assert!(m.terrain.apply_chunk([-16, 0, 0], &[AIR; 4096]));
        m.body.position = [-2.5, 1., 10.5];
        m.items.clear();
        m.actors.clear();
        m.inventory = Default::default();
        m.inventory.slots[0] = Some(InventoryEntry {
            item_id: "exa:plank".into(),
            quantity: 2,
            instance: None,
        });
        m.terrain.set(CELL, BIRCH_WOOD);
        std::mem::take(m)
    }

    #[test]
    fn first_surface_slot_and_placement_face_must_be_usable() {
        let mut m = sample();
        let hint = |m: &Model| BlockHint::read(m, AIM).unwrap();
        assert_eq!(
            hint(&m),
            BlockHint {
                cell: CELL,
                block: BIRCH_WOOD,
                harvest: Some(Harvest::Available),
                place: Some(Placement {
                    cell: [-3, 2, 8],
                    block: PLANK,
                    blocked: None
                })
            }
        );
        m.inventory.selected = 1;
        assert_eq!(hint(&m).place, None);
        m.inventory.selected = 0;
        m.inventory.slots[0].as_mut().unwrap().quantity = 0;
        assert_eq!(hint(&m).place, None);
        m.inventory.slots[0].as_mut().unwrap().quantity = 1;
        m.items.push(GroundItem3d {
            id: 1,
            item_id: RATION.into(),
            instance: None,
            position: [-2.5, 2., 8.5],
        });
        assert_eq!(hint(&m).place.unwrap().blocked, Some(Blocked::Drop));
        m.items.clear();
        m.terrain.set([-3, 2, 8], WATER);
        assert_eq!(hint(&m).place.unwrap().blocked, Some(Blocked::Occupied));
        m.terrain.set([-3, 2, 9], STONE);
        assert_eq!(
            hint(&m),
            BlockHint {
                cell: [-3, 2, 9],
                block: STONE,
                harvest: Some(Harvest::Available),
                place: Some(Placement {
                    cell: [-3, 2, 10],
                    block: PLANK,
                    blocked: Some(Blocked::SelfCollision)
                })
            }
        );
        m.terrain.set([-3, 2, 9], CHEST);
        assert_eq!(
            hint(&m).harvest,
            Some(Harvest::EmptyFirst { bag_full: false })
        );
        m.terrain.set([-3, 2, 9], 255);
        assert!(BlockHint::read(&m, AIM).is_none());
    }

    #[test]
    fn no_collection_through_unknown_space_out_of_reach_at_floor_or_without_capacity() {
        let mut m = sample();
        let mut food = m.inventory.slots[0].clone().unwrap();
        food.item_id = RATION.into();
        m.inventory.slots.fill(Some(food));
        let harvest = |m: &Model| BlockHint::read(m, AIM).unwrap().harvest;
        assert_eq!(harvest(&m), Some(Harvest::Full));
        m.terrain.set(CELL, CHEST);
        assert_eq!(harvest(&m), Some(Harvest::EmptyFirst { bag_full: true }));
        m.terrain.set(CELL, BIRCH_WOOD);
        let id = "exa:birch_wood";
        let limit = m.item_registry.as_ref().unwrap().stack_limit(id);
        let last = m.inventory.slots.last_mut().unwrap().as_mut().unwrap();
        last.item_id = id.into();
        last.quantity = limit;
        assert_eq!(harvest(&m), Some(Harvest::Full));
        m.inventory
            .slots
            .last_mut()
            .unwrap()
            .as_mut()
            .unwrap()
            .quantity -= 1;
        assert_eq!(harvest(&m), Some(Harvest::Available));
        m.inventory.slots[1] = None;
        assert_eq!(harvest(&m), Some(Harvest::Available));
        m.body.position[2] = 14.;
        assert_eq!(BlockHint::read(&m, AIM), None);
        m.body.position[2] = 10.5;
        m.terrain.set([-3, 0, 10], STONE);
        let down = View {
            yaw: 0.,
            pitch: -1.5,
        };
        assert_eq!(
            BlockHint::read(&m, down).unwrap().harvest,
            Some(Harvest::Floor)
        );
        m.terrain = exa_simulation::grid::Grid::unknown();
        assert_eq!(BlockHint::read(&m, AIM), None);
    }

    #[test]
    fn furniture_gaps_and_rotated_storage_use_the_first_visible_part() {
        use exa_protocol::{FurnitureFacing, FurnitureKind};
        let mut m = sample();
        let cell = [-3, 2, 8];
        let table = FurnitureKind::Table.block(FurnitureFacing::NegX);
        m.terrain.set(cell, table);
        let hit = |m: &Model| BlockHint::read(m, AIM).unwrap();
        assert_eq!(hit(&m).cell, CELL);
        m.body.position[1] += 0.17;
        assert_eq!((hit(&m).cell, hit(&m).block), (cell, table));
        assert_eq!(hit(&m).harvest, Some(Harvest::Available));
        for facing in FurnitureFacing::ALL {
            let cabinet = FurnitureKind::MedicalCabinet.block(facing);
            m.terrain.set(cell, cabinet);
            let visible = hit(&m);
            assert_eq!(visible.block, cabinet);
            assert_eq!(
                visible.harvest,
                Some(Harvest::EmptyFirst { bag_full: false })
            );
        }
    }

    #[test]
    fn placement_uses_rotated_parts_and_live_actors() {
        use exa_protocol::{Actor3d, FurnitureFacing, FurnitureKind};
        let mut m = sample();
        m.inventory.slots[0].as_mut().unwrap().item_id = "exa:furniture/chair".into();
        let view = View {
            yaw: std::f32::consts::FRAC_PI_2,
            pitch: 0.,
        };
        m.terrain.set([-1, 2, 10], STONE);
        let place = |m: &Model| BlockHint::read(m, view).unwrap().place.unwrap();
        let p = place(&m);
        assert_eq!(p.cell, [-2, 2, 10]);
        assert_eq!(p.block, FurnitureKind::Chair.block(FurnitureFacing::NegX));
        assert_eq!(p.blocked, None);
        m.actors.push(Actor3d {
            id: m.player_id + 1,
            kind: 1,
            position: [-1.5, 1., 10.5],
            yaw: 0.,
            hp: 10,
            max_hp: 10,
        });
        assert_eq!(place(&m).blocked, Some(Blocked::Actor));
        assert_eq!(BlockHint::read(&m, view).unwrap().harvest, None);
        m.actors[0].position[0] = 0.5;
        assert_eq!(
            BlockHint::read(&m, view).unwrap().harvest,
            Some(Harvest::Available)
        );
        m.actors[0].position[0] = -1.5;
        m.actors[0].hp = 0;
        assert_eq!(
            BlockHint::read(&m, view).unwrap().harvest,
            Some(Harvest::Available)
        );
        assert_eq!(place(&m), p);
        assert_eq!(obstruction(&m, [0, 2, 10], STONE), Some(Blocked::Occupied));
    }

    fn enemy(id: u32, z: f32, hp: i32) -> exa_protocol::Actor3d {
        exa_protocol::Actor3d {
            id: (1 << 31) | id,
            kind: 1,
            position: [-2.5, 1., z],
            yaw: 0.,
            hp,
            max_hp: 45,
        }
    }

    #[test]
    fn closest_live_actor_wins_without_revealing_players_or_relying_on_snapshot_order() {
        let mut m = sample();
        m.player_id = 7;
        m.terrain.set(CELL, AIR);
        m.actors = vec![
            enemy(2, 6.5, 18),
            enemy(7, 8.5, 36),
            exa_protocol::Actor3d {
                id: 7,
                kind: 0,
                ..enemy(1, 10.5, 42)
            },
            exa_protocol::Actor3d {
                id: 2,
                kind: 0,
                ..enemy(1, 9.5, 0)
            },
        ];
        let actor = |m: &Model| Crosshair::read(m, AIM, true).unwrap().actor;
        let Some(ActorHint::Zombie {
            hp: 36,
            max_hp: 45,
            distance,
        }) = actor(&m)
        else {
            panic!("Expected nearest live zombie");
        };
        assert!((distance - (2. - exa_simulation::RADIUS)).abs() < 1e-5);
        m.actors[3].hp = 19;
        assert_eq!(actor(&m), Some(ActorHint::Obscured));
        m.actors[3].position = m.actors[1].position;
        m.actors.reverse();
        assert_eq!(actor(&m), Some(ActorHint::Obscured));
        m.actors[0].position[0] += 1.;
        m.actors[2].hp = 0;
        assert!(matches!(actor(&m), Some(ActorHint::Zombie { hp: 18, .. })));
        m.actors.pop();
        assert_eq!(actor(&m), None);
        m.actors.push(enemy(4, 8.5, 46));
        assert_eq!(actor(&m), Some(ActorHint::Obscured));
        m.actors.last_mut().unwrap().id = 4;
        m.actors.last_mut().unwrap().hp = 30;
        assert_eq!(actor(&m), Some(ActorHint::Obscured));
    }

    #[test]
    fn captions_stop_at_actors_while_the_placement_face_survives() {
        use exa_protocol::{FurnitureFacing, FurnitureKind};
        let mut m = sample();
        m.terrain.set(CELL, CHEST);
        let read = |m: &Model| Crosshair::read(m, AIM, true).unwrap();
        let chest = read(&m);
        assert_eq!(chest.target, Some(Target::Container(CELL)));
        m.actors.push(enemy(3, 8.5, 20));
        let aim = read(&m);
        assert!(matches!(aim.actor, Some(ActorHint::Zombie { .. })));
        assert_eq!(aim.target, None);
        let preview = aim.block.unwrap();
        assert_eq!(preview.harvest, None);
        assert_eq!(
            preview.place.unwrap().cell,
            chest.block.unwrap().place.unwrap().cell
        );
        assert_eq!(preview.place.unwrap().blocked, Some(Blocked::Actor));
        let near = [-3, 2, 9];
        m.terrain
            .set(near, FurnitureKind::Table.block(FurnitureFacing::PosZ));
        assert_eq!(read(&m).actor, aim.actor);
        m.body.position[1] += 0.17;
        assert_eq!(read(&m).actor, None);
        assert_eq!(read(&m).block.unwrap().cell, near);
        m.body.position[1] = 1.;
        m.terrain.set(near, STONE);
        assert_eq!(read(&m).actor, None);
        m.terrain.set(near, AIR);
        m.terrain.set(CELL, exa_protocol::GRASS);
        assert_eq!(read(&m).gather, None);
        m.actors.clear();
        assert_eq!(read(&m).gather, Some(Gather::Berries));
        m.terrain.set(CELL, AIR);
        m.terrain.set([-3, 0, 6], STONE);
        m.actors.push(enemy(3, 8.5, 10));
        let down = View {
            yaw: 0.,
            pitch: -0.41,
        };
        let result = Crosshair::read(&m, down, true).unwrap();
        assert!(result.actor.is_some() && result.block.is_some());
        assert_eq!(
            Crosshair::read(&m, down, false).unwrap().actor,
            result.actor
        );
    }

    #[test]
    fn actual_jump_clears_the_floor_and_known_walls_trigger_escape_advice() {
        let mut m = sample();
        let down = View {
            yaw: 0.,
            pitch: -1.45,
        };
        m.body.grounded = true;
        m.terrain.set([-3, 0, 10], STONE);
        let hint = |m: &Model| BlockHint::read(m, down).unwrap().place.unwrap();
        assert_eq!(hint(&m).blocked, Some(Blocked::SelfCollision));
        assert!(!narrow_pit(&m));
        for h in 1..=2 {
            for cell in [[-4, h, 10], [-2, h, 10], [-3, h, 9], [-3, h, 11]] {
                m.terrain.set(cell, STONE);
            }
        }
        assert!(narrow_pit(&m));
        m.terrain.set([-2, 2, 10], 255);
        assert!(!narrow_pit(&m));
        m.terrain.set([-2, 2, 10], STONE);
        for tick in 0..10 {
            exa_simulation::step_in_grid(
                &mut m.body,
                exa_protocol::PlayerInput {
                    jump: tick == 0,
                    ..Default::default()
                },
                &m.terrain,
                &[],
            );
        }
        assert!(!narrow_pit(&m));
        assert_eq!(
            hint(&m),
            Placement {
                cell: [-3, 1, 10],
                block: PLANK,
                blocked: None
            }
        );
    }
}
