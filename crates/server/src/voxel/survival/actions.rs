//! Short player actions use one current, complete neighbourhood per input.
use super::*;
use exa_simulation::targeting::frontier::Obstacles;

mod melee;
mod pickup;
#[cfg(test)]
mod tests;

pub(crate) use melee::commit_swing;

type Point = [f32; 3];

#[derive(Clone, Copy)]
struct ActionView<'a> {
    position: Point,
    terrain: &'a Grid,
    obstacles: Obstacles<'a>,
}

impl ActionView<'_> {
    fn visible(self, from: Point, to: Point) -> bool {
        !self.obstacles.blocks_line(from, to) && clear_line_grid(from, to, self.terrain)
    }
}

enum Pickup {
    Remains([i32; 2], u64),
    Ground(usize),
}

enum Melee {
    Idle,
    Miss,
    Hit(hecs::Entity),
}

struct ActionPlan {
    pickup: Option<Pickup>,
    melee: Melee,
}

impl VoxelWorld {
    fn with_action_view<T>(
        &self,
        id: u32,
        p: &Player,
        query: impl FnOnce(ActionView<'_>) -> T,
    ) -> Option<T> {
        if p.character.hp <= 0
            || p.character.life.died_at.is_some()
            || self.frontier.fleet.driven_by(id).is_some()
        {
            return None;
        }
        let position = p.character.body.position;
        self.frontier
            .with_interaction(self.mode, id, position, |obstacles| {
                query(ActionView {
                    position,
                    terrain: &self.terrain,
                    obstacles,
                })
            })
    }

    fn plan_action(&self, id: u32, input: PlayerInput) -> Option<ActionPlan> {
        let player = self.players.get(&id)?;
        let attack = input.attack && player.melee_ready(self.mode, self.tick);
        if !attack && !input.pickup {
            return None;
        }

        // Pickup changes neither bodies nor obstacles. Both rays use the same view.
        self.with_action_view(id, player, |view| ActionPlan {
            pickup: if input.pickup {
                self.pickup_target(view)
            } else {
                None
            },
            melee: if attack {
                view.melee(&self.npcs, input)
            } else {
                Melee::Idle
            },
        })
    }

    pub(in crate::voxel) fn action(&mut self, id: u32, input: PlayerInput) {
        let Some(plan) = self.plan_action(id, input) else {
            return;
        };
        // Consume indices immediately and resolve the held tool only after pickup.
        match plan.pickup {
            Some(Pickup::Remains(column, bag_id)) => {
                self.transfer_remains(id, column, bag_id);
            }
            Some(Pickup::Ground(i)) => self.pickup_item(id, i),
            None => {}
        }
        match plan.melee {
            Melee::Idle => {}
            Melee::Miss => self.commit_swing(id, None),
            Melee::Hit(target) => self.commit_swing(id, Some(target)),
        }
    }
}
