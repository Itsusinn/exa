//! Fixed-step world scheduling.
//!
//! The coordinator owns the commit boundary. This module owns the ordered
//! phases and keeps player movement, survival, actions, NPCs, and cleanup in
//! separate borrows of the coordinator.

use super::*;

struct PlayerStepResult {
    input: PlayerInput,
    out_of_world: bool,
}

#[allow(clippy::too_many_arguments)]
fn advance_player_step(
    player: &mut Player,
    idle: PlayerInput,
    obstacles: &[[f32; 3]],
    terrain: &exa_simulation::grid::Grid,
    frontier: &crate::frontier_data::Restored,
    mode: GameMode,
    clock: WorldClock,
    tick: u64,
) -> PlayerStepResult {
    let before = player.character.body.position;
    let grounded = player.character.body.grounded;
    let mobility = if mode == GameMode::Survival {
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
            terrain,
            obstacles,
            mobility,
            frontier,
        );
    });
    let out_of_world = player.character.body.position[1] < -2.0;
    if out_of_world {
        player.hurt(injury::Damage::OutOfWorld);
    }
    let moved = distance(before, player.character.body.position) > 0.001;
    let jumped = grounded && input.jump && player.character.body.position[1] > before[1];
    if !out_of_world && mode == GameMode::Survival {
        player.tick_vitals(terrain, clock, input, moved, jumped);
    }
    if !out_of_world && player.character.hp > 0 {
        player.footsteps(before, grounded, tick);
    }
    PlayerStepResult {
        input,
        out_of_world,
    }
}

fn maintain_player(
    id: u32,
    player: &mut Player,
    mode: GameMode,
    registry: &'static ItemRegistry,
    restored_instances: &mut crate::items::InstanceCheck,
    frontier: &crate::frontier_data::Restored,
    terrain: &exa_simulation::grid::Grid,
) -> bool {
    let mut dirty = false;
    if mode == GameMode::Survival && player.life_phase() == LifePhase::Alive {
        dirty |= player.tick_crafting(registry, restored_instances);
        dirty |= player.advance_dressing();
        player.recover();
    }
    if player.actions.open_container.is_some_and(|position| {
        !frontier.container_reachable(mode, id, terrain, player.character.body.position, position)
    }) {
        player.actions.open_container = None;
        player.actions.container_error = "距离箱子过远或被遮挡，已关闭。".into();
    }
    dirty
}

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

    let mut actions = Vec::new();
    let mut occupants: Vec<_> = world
        .players
        .iter()
        .filter(|&(&id, p)| p.character.hp > 0 && world.frontier.fleet.driven_by(id).is_none())
        .map(|(&id, p)| (id, p.character.body.position))
        .collect();
    let mut ids: Vec<_> = world.players.keys().copied().collect();
    ids.sort_unstable();

    // Player movement and survival are one ordered phase. Inputs are consumed
    // only after the movement closure returns, preserving input confirmation.
    for &id in &ids {
        let p = world.players.get_mut(&id).unwrap();
        if p.life_phase() == LifePhase::AwaitingSuccessor || p.character.hp == 0 {
            continue;
        }
        let idle = PlayerInput {
            yaw: p.character.yaw,
            pitch: p.character.pitch,
            ..PlayerInput::default()
        };
        if world.frontier.fleet.driven_by(id).is_some() {
            world.tick_driver(id, idle);
            continue;
        }
        let obstacles = world.npcs.obstacles(id, p.character.body, &occupants);
        let result = advance_player_step(
            p,
            idle,
            &obstacles,
            &world.terrain,
            &world.frontier,
            world.mode,
            world.clock,
            world.tick,
        );
        if result.out_of_world {
            continue;
        }
        if let Some(a) = occupants.iter_mut().find(|a| a.0 == id) {
            a.1 = p.character.body.position;
        }
        if p.character.hp > 0 && (result.input.attack || result.input.pickup) {
            actions.push((id, result.input));
        }
    }

    // Actions are resolved after all player positions are authoritative for
    // this step. The action module commits pickup before melee for each input.
    for (id, input) in actions {
        world.action(id, input);
    }
    world.step_npcs(&occupants);

    let mut dead: Vec<_> = world
        .players
        .iter()
        .filter(|(_, p)| p.life_phase() == LifePhase::Fatal)
        .map(|(&id, _)| id)
        .collect();
    dead.sort_unstable();
    for id in dead {
        world.end_life(id);
    }
    ids.retain(|id| world.players.contains_key(id));
    world.step_residents();

    // Post-action player maintenance is deliberately last so crafting,
    // dressing, recovery, and container reachability observe committed state.
    for (&id, p) in &mut world.players {
        world.survival_dirty |= maintain_player(
            id,
            p,
            world.mode,
            world.registry,
            &mut world.restored_instances,
            &world.frontier,
            &world.terrain,
        );
    }
    Some(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_world_does_not_run_any_mutating_phase() {
        let mut world = VoxelWorld::fixture(1);
        let tick = world.tick;
        let removed = world.ground.removed().to_vec();
        assert!(settle(&mut world).is_none());
        assert_eq!(world.tick, tick);
        assert_eq!(world.ground.removed(), removed);
    }
}
