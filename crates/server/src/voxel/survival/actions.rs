//! Short player actions use one current, complete neighbourhood per input.
use super::*;
use exa_simulation::targeting::frontier::Obstacles;

#[cfg(test)]
mod tests;

type Point = [f32; 3];
const PICKUP_REACH: u16 = 2;

enum Pickup {
    Remains([i32; 2], u64),
    Ground(usize),
}

pub(crate) fn commit_swing(
    player: &mut Player,
    npcs: &mut npcs::Npcs,
    mode: GameMode,
    tick: u64,
    target: Option<hecs::Entity>,
) -> Option<(String, bool)> {
    player.actions.attack_tick = tick;
    if let Some(target) = target {
        let bag = &mut player.character.inventory;
        let held = &mut bag.slots[usize::from(bag.selected)];
        let mut broken = false;
        if let Some(tool) = held.as_mut().filter(|i| i.item_id == CROWBAR) {
            let (Some(instance), Ok(next)) = (
                tool.instance.as_mut(),
                inventory::next_revision(bag.revision),
            ) else {
                return None;
            };
            let remaining = instance.durability.checked_sub(1)?;
            instance.durability = remaining;
            bag.revision = next;
            if remaining == 0 {
                *held = None;
                broken = true;
            }
        }
        if mode == GameMode::Survival {
            player.character.recovery.hit();
        }
        npcs.update(target, |n| n.actor.hp -= 10);
        let killed = npcs.npc(target).actor.hp <= 0;
        if killed {
            npcs.despawn(target);
        }
        player.swing(tick);
        return Some((
            format!(
                "hit a zombie for 10{}",
                if killed { " (defeated)." } else { "." }
            ),
            broken,
        ));
    }
    player.swing(tick);
    None
}

impl VoxelWorld {
    fn with_action_view<T>(
        &self,
        id: u32,
        p: &Player,
        query: impl FnOnce(Obstacles<'_>) -> T,
    ) -> Option<T> {
        if p.character.hp <= 0
            || p.character.life.died_at.is_some()
            || self.frontier.fleet.driven_by(id).is_some()
        {
            return None;
        }
        self.frontier
            .with_interaction(self.mode, id, p.character.body.position, query)
    }

    fn can_pick_up(&self, view: Obstacles<'_>, pos: Point, target: Point) -> bool {
        let from = [pos[0], pos[1] + 0.5, pos[2]];
        let to = [target[0], target[1] + 0.2, target[2]];
        distance(pos, target) < f32::from(PICKUP_REACH)
            && !view.blocks_line(from, to)
            && clear_line_grid(from, to, &self.terrain)
    }

    fn first_remains(&self, view: Obstacles<'_>, pos: Point) -> Option<Pickup> {
        if self.mode != GameMode::Survival {
            return None;
        }
        self.survival
            .nearby(pos)
            .find(|b| self.can_pick_up(view, pos, b.position))
            .map(|b| Pickup::Remains(column_at(b.position), b.id))
    }

    fn pickup_target(&self, view: Obstacles<'_>, pos: Point) -> Option<Pickup> {
        self.first_remains(view, pos).or_else(|| {
            self.ground
                .first_near(pos, PICKUP_REACH, |target| {
                    self.can_pick_up(view, pos, target)
                })
                .map(Pickup::Ground)
        })
    }

    fn melee_target(
        &self,
        view: Obstacles<'_>,
        pos: Point,
        input: PlayerInput,
    ) -> Option<hecs::Entity> {
        let eye = [pos[0], pos[1] + exa_simulation::EYE_HEIGHT, pos[2]];
        let direction = [
            input.yaw.sin() * input.pitch.cos(),
            input.pitch.sin(),
            -input.yaw.cos() * input.pitch.cos(),
        ];
        self.npcs
            .nearby(pos, 2.8)
            .filter_map(|(handle, n)| {
                let center = [
                    n.body.position[0],
                    n.body.position[1] + 1.0,
                    n.body.position[2],
                ];
                let d = distance(eye, center);
                let dot = (0..3)
                    .map(|i| (center[i] - eye[i]) * direction[i])
                    .sum::<f32>()
                    / d.max(0.001);
                (d < 2.8
                    && dot > 0.65
                    && !view.blocks_line(eye, center)
                    && clear_line_grid(eye, center, &self.terrain))
                .then_some((n.actor.id, d, handle))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
            .map(|a| a.2)
    }

    pub(in crate::voxel) fn action(&mut self, id: u32, input: PlayerInput) {
        let Some(p) = self.players.get(&id) else {
            return;
        };
        let cooldown = if self.mode == GameMode::Survival {
            p.melee_ticks()
        } else {
            12
        };
        let attack = input.attack && self.tick >= p.actions.attack_tick + u64::from(cooldown);
        if !attack && !input.pickup {
            return;
        }

        // Neither transfer moves a body or obstacle. Resolve both rays together,
        // then apply pickup first so a newly held tool can still wear on this hit.
        let pos = p.character.body.position;
        let Some((pickup, target)) = self.with_action_view(id, p, |view| {
            let pickup = if input.pickup {
                self.pickup_target(view, pos)
            } else {
                None
            };
            let target = if attack {
                self.melee_target(view, pos, input)
            } else {
                None
            };
            (pickup, target)
        }) else {
            return;
        };
        match pickup {
            Some(Pickup::Remains(column, bag_id)) => {
                self.transfer_remains(id, column, bag_id);
            }
            Some(Pickup::Ground(i)) => self.pickup_item(id, i),
            None => {}
        }
        if attack {
            self.commit_swing(id, target);
        }
    }

    pub(super) fn remains_view(&self, id: u32, p: &Player) -> Vec<RemainsView> {
        let pos = p.character.body.position;
        let mut nearby = self.survival.nearby(pos).peekable();
        if nearby.peek().is_none() {
            return Vec::new();
        }
        let mut scan = |view: Option<Obstacles<'_>>| {
            let mut remains = Vec::new();
            let mut found = false;
            for bag in nearby.by_ref() {
                let reachable = view.is_some_and(|v| self.can_pick_up(v, pos, bag.position));
                let marker = RemainsView {
                    id: bag.id,
                    position: bag.position,
                    stacks: bag.stacks.len() as u8,
                    reachable,
                };
                if remains.len() < 32 {
                    remains.push(marker);
                } else if reachable {
                    // Beyond 32 we are still scanning only if none was reachable.
                    remains[31] = marker;
                }
                found |= reachable;
                if remains.len() == 32 && (view.is_none() || found) {
                    break;
                }
            }
            remains
        };
        // An unavailable view keeps the public markers, all unreachable.
        self.with_action_view(id, p, |view| scan(Some(view)))
            .unwrap_or_else(|| scan(None))
    }

    #[cfg(test)]
    pub(in crate::voxel) fn collect_remains(&mut self, id: u32) -> bool {
        let Some(p) = self.players.get(&id) else {
            return false;
        };
        let Some(Some(Pickup::Remains(column, bag_id))) = self.with_action_view(id, p, |view| {
            self.first_remains(view, p.character.body.position)
        }) else {
            return false;
        };
        self.transfer_remains(id, column, bag_id)
    }
}
