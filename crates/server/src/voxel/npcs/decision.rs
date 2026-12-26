//! Pick the nearest visible living player before consulting static memories.
use super::*;

/// Reuse only the allocation across decisions. An earlier attacker can
/// kill a player in this same pass, before their sight token changes.
#[derive(Default)]
pub(super) struct Targets {
    candidates: Vec<(f32, u32)>,
}

impl Targets {
    fn visible<'a>(
        &mut self,
        origin: [f32; 3],
        players: &'a HashMap<u32, Player>,
        mut clear: impl FnMut(u32, [f32; 3]) -> bool,
    ) -> Option<(u32, &'a Player, Pursuit)> {
        self.candidates.clear();
        self.candidates
            .extend(players.iter().filter_map(|(&id, player)| {
                if player.life_phase() != LifePhase::Alive {
                    return None;
                }
                let d = distance(origin, player.character.body.position);
                (d < Pursuit::RANGE).then_some((d, id))
            }));
        self.candidates
            .sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        self.candidates.iter().find_map(|&(d, id)| {
            let player = &players[&id];
            let pursuit = Pursuit::at(d, || clear(id, player.character.body.position));
            (pursuit != Pursuit::Idle).then_some((id, player, pursuit))
        })
    }

    pub(super) fn decide(
        &mut self,
        origin: [f32; 3],
        memory: &mut Option<Sighting>,
        hearing: &mut Hearing,
        players: &HashMap<u32, Player>,
        sight: &Sight<'_>,
        tick: u64,
    ) -> Intent {
        let visible = self.visible(origin, players, |id, point| sight.clear(origin, id, point));
        if let Some((player, p, pursuit)) = visible {
            hearing.dismiss(tick);
            let point = p.character.body.position;
            *memory = Some(Sighting {
                player,
                token: p.actions.sight_token.clone(),
                point,
                tick,
            });
            return Intent::Visible {
                player,
                point,
                pursuit,
                token: p.actions.sight_token.clone(),
            };
        }

        // Death can occur earlier in this same NPC pass, before the token
        // changes at the end of the tick. Check life but never read position here.
        if let Some(last) = memory
            .as_ref()
            .filter(|last| last.active(origin, players, tick, MEMORY_TICKS))
        {
            hearing.dismiss(tick);
            return Intent::Investigate {
                point: last.point,
                token: last.token.clone(),
            };
        }
        *memory = None;
        hearing.investigate(origin, players, tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::npcs::tests::player;

    #[test]
    fn target_order_matches_exhaustive_sight_and_stops_after_first_clear_ray() {
        let mut world = VoxelWorld::fixture(42);
        let origin = [32., 7., 34.];
        let mut targets = Targets::default();
        let mut connections = Vec::new();
        for (id, offset) in [(1, 12.99), (4, -1.5), (3, 13.), (2, 1.5), (5, 1.)] {
            connections.push(player(&mut world, id, [32. + offset, 7., 34.]));
        }
        for mask in 0..32 {
            let clear = |id: u32| mask & (1 << (id - 1)) != 0;
            let expected = world
                .players
                .iter()
                .filter_map(|(&id, player)| {
                    let d = distance(origin, player.character.body.position);
                    let pursuit = Pursuit::at(d, || clear(id));
                    (pursuit != Pursuit::Idle).then_some((d, id, pursuit))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                .map(|(_, id, pursuit)| (id, pursuit));
            let mut probes = Vec::new();
            let actual = targets.visible(origin, &world.players, |id, _| {
                probes.push(id);
                clear(id)
            });
            assert_eq!(actual.map(|(id, _, pursuit)| (id, pursuit)), expected);
            let ordered = [5, 2, 4, 1];
            let last = ordered.iter().position(|&id| clear(id)).unwrap_or(3);
            assert_eq!(probes, ordered[..=last]);
        }
        world.players.get_mut(&5).unwrap().character.hp = 0;
        let mut probed = Vec::new();
        let found = targets
            .visible(origin, &world.players, |id, _| {
                probed.push(id);
                true
            })
            .unwrap();
        assert_eq!(found.0, 2);
        assert_eq!(probed, [2]);
    }
}
