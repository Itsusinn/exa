//! Read-only crosshair suggestions. The server validates every edit against its own snapshot.
use crate::input::View;
use exa_client::{
    presentation::{overlaps_block, InteractionObstacles},
    session::Model,
};
use exa_protocol::{container_block, placed_block, AIR, HOTBAR_SLOTS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockHint {
    pub collect: Option<u8>,
    pub place: Option<u8>,
}

impl BlockHint {
    pub(super) fn read(m: &Model, view: View) -> Option<Self> {
        let registry = m.item_registry.as_ref()?;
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
        let hit = obstacles.target_block(&m.terrain, m.body.position, view.yaw, view.pitch)?;
        let block = m.terrain.get(hit.position);
        // A closed container's contents are private. Offer opening it instead of assuming it is empty.
        let collect = (hit.position[1] > 0 && !container_block(block))
            .then(|| registry.block_item_id(block))
            .flatten()
            .filter(|id| {
                m.inventory.slots.iter().any(|slot| {
                    slot.as_ref().is_none_or(|s| {
                        s.item_id == *id
                            && s.instance.is_none()
                            && s.quantity < registry.stack_limit(id)
                    })
                })
            })
            .map(|_| block);
        let slot = usize::from(m.inventory.selected);
        let place = m
            .inventory
            .slots
            .get(slot)
            .and_then(Option::as_ref)
            .filter(|s| slot < HOTBAR_SLOTS && s.quantity > 0 && hit.normal != [0; 3])
            .and_then(|s| registry.item_block(&s.item_id))
            .filter(|&held| {
                let cell = std::array::from_fn(|i| hit.position[i] + hit.normal[i]);
                let placed = placed_block(held, view.yaw);
                // Unknown and out-of-bounds cells never read as air.
                cell[1] > 0
                    && m.terrain.get(cell) == AIR
                    && m.terrain.equipment.at_cell(cell).next().is_none()
                    && !overlaps_block(m.body.position, cell, placed)
                    && !m.actors.iter().any(|a| {
                        a.hp > 0 && a.id != m.player_id && overlaps_block(a.position, cell, placed)
                    })
                    && !m
                        .ground_items()
                        .iter()
                        .any(|d| d.position.map(|v| v.floor() as i32) == cell)
            });
        Some(Self { collect, place })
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
                collect: Some(BIRCH_WOOD),
                place: Some(PLANK)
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
        assert_eq!(hint(&m).place, None);
        m.items.clear();
        m.terrain.set([-3, 2, 8], WATER);
        assert_eq!(hint(&m).place, None);
        m.terrain.set([-3, 2, 9], STONE);
        assert_eq!(
            hint(&m),
            BlockHint {
                collect: Some(STONE),
                place: None
            }
        );
        m.terrain.set([-3, 2, 9], CHEST);
        assert_eq!(hint(&m), BlockHint::default());
    }

    #[test]
    fn no_collection_through_unknown_space_out_of_reach_at_floor_or_without_capacity() {
        let mut m = sample();
        let mut food = m.inventory.slots[0].clone().unwrap();
        food.item_id = RATION.into();
        m.inventory.slots.fill(Some(food));
        assert_eq!(BlockHint::read(&m, AIM), Some(BlockHint::default()));
        m.inventory.slots[1] = None;
        assert_eq!(BlockHint::read(&m, AIM).unwrap().collect, Some(BIRCH_WOOD));
        m.body.position[2] = 14.;
        assert_eq!(BlockHint::read(&m, AIM), None);
        m.body.position[2] = 10.5;
        m.terrain.set([-3, 0, 10], STONE);
        let down = View {
            yaw: 0.,
            pitch: -1.5,
        };
        assert_eq!(BlockHint::read(&m, down).unwrap().collect, None);
        m.terrain = exa_simulation::grid::Grid::unknown();
        assert_eq!(BlockHint::read(&m, AIM), None);
    }
}
