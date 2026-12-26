//! Fixed-step world scheduling. Only a completed step has frame recipients.

use super::*;

#[cfg(test)]
mod tests;

pub(super) fn settle(world: &mut VoxelWorld) -> Option<Vec<u32>> {
    if world.activity() == Activity::Paused {
        world.cool_saved_sections();
        return None;
    }
    if let Err(error) = world.advance_calendar() {
        tracing::error!(%error, "world calendar transition rejected");
        return None;
    }

    world.ground.begin_step();
    world.resume_teleports();
    world.stream_chunks();
    world.broadcast_terrain();
    world.broadcast_equipment();

    let mut occupants = pedestrians::Occupants::capture(world);
    let mut ids: Vec<_> = world.players.keys().copied().collect();
    ids.sort_unstable();

    // Every movement sees the previous moves and every action sees all moves.
    let actions = move_players(world, &ids, &mut occupants);
    for (id, input) in actions {
        world.action(id, input);
    }
    world.step_npcs(&mut occupants);

    // No joins during settlement. Death may disconnect its own player when
    // a required pipe cancellation cannot be delivered. Retain pending deaths
    // and retired characters as long as they are still registered.
    ids.retain(|&id| match world.players.get(&id).map(Player::life_phase) {
        None => false,
        Some(LifePhase::Fatal) => {
            world.end_life(id);
            world.players.contains_key(&id)
        }
        Some(_) => true,
    });
    world.step_residents();
    maintain_players(world);
    Some(ids)
}

fn move_players(
    world: &mut VoxelWorld,
    ids: &[u32],
    occupants: &mut pedestrians::Occupants,
) -> Vec<(u32, PlayerInput)> {
    let mut actions = Vec::new();
    for &id in ids {
        let player = world.players.get_mut(&id).expect("registered player");
        if player.life_phase() != LifePhase::Alive {
            continue;
        }
        let idle = PlayerInput {
            yaw: player.character.yaw,
            pitch: player.character.pitch,
            ..PlayerInput::default()
        };
        if world.frontier.fleet.driven_by(id).is_some() {
            world.tick_driver(id, idle);
            continue;
        }

        // Reborrow the fleet after earlier drivers have committed their moves.
        let step = WalkingStep {
            terrain: &world.terrain,
            frontier: &world.frontier,
            mode: world.mode,
            clock: world.clock,
            tick: world.tick,
        };
        let obstacles = occupants.obstacles_for(&world.npcs, id, &player.character.body);
        if let Some(input) = step.advance(player, idle, obstacles) {
            occupants.move_player(id, player.character.body.position);
            if player.character.hp > 0 && (input.attack || input.pickup) {
                actions.push((id, input));
            }
        }
    }
    actions
}

struct WalkingStep<'a> {
    terrain: &'a Grid,
    frontier: &'a crate::frontier_data::Restored,
    mode: GameMode,
    clock: WorldClock,
    tick: u64,
}

impl WalkingStep<'_> {
    // Falling out of the world acknowledges movement but publishes no new
    // occupancy. A fatal vitals tick still leaves the body in this step.
    fn advance(
        &self,
        player: &mut Player,
        idle: PlayerInput,
        obstacles: &[[f32; 3]],
    ) -> Option<PlayerInput> {
        let before = player.character.body.position;
        let grounded = player.character.body.grounded;
        let mobility = if self.mode == GameMode::Survival {
            exa_simulation::Mobility::from_wounds(&player.character.injuries.wounds)
        } else {
            Default::default()
        };
        let input = player.connection.inputs.execute(idle, |input| {
            player.character.yaw = input.yaw;
            player.character.pitch = input.pitch;
            pedestrians::step(
                &mut player.character.body,
                input,
                player.actions.flying,
                self.terrain,
                obstacles,
                mobility,
                self.frontier,
            );
        });
        let position = player.character.body.position;
        if position[1] < -2.0 {
            player.hurt(injury::Damage::OutOfWorld);
            return None;
        }
        if self.mode == GameMode::Survival {
            let moved = distance(before, position) > 0.001;
            let jumped = grounded && input.jump && position[1] > before[1];
            player.tick_vitals(self.terrain, self.clock, input, moved, jumped);
        }
        if player.character.hp > 0 {
            player.footsteps(before, grounded, self.tick);
        }
        Some(input)
    }
}

fn maintain_players(world: &mut VoxelWorld) {
    // Preserve player table order for timed actions that allocate instances.
    for (&id, player) in &mut world.players {
        if world.mode == GameMode::Survival && player.life_phase() == LifePhase::Alive {
            world.survival_dirty |=
                player.advance_timed_action(world.registry, &mut world.restored_instances);
        }
        if player.actions.open_container.is_some_and(|position| {
            !world.frontier.container_reachable(
                world.mode,
                id,
                &world.terrain,
                player.character.body.position,
                position,
            )
        }) {
            player.actions.open_container = None;
            player.actions.container_error = "距离箱子过远或被遮挡，已关闭。".into();
        }
    }
}
