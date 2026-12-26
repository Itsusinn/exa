//! Body costs belong to a life. A rest belongs only to the connection that started it.
use super::*;

const SCALE: u32 = 36;
const MAX: u32 = 10_000 * SCALE;
const SECOND: u16 = TICKS_PER_SECOND as u16;
const REST_TICKS: u16 = 180 * SECOND;
const HEAL_TICKS: u16 = 5 * SECOND;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Recovery {
    generation: u32,
    // Keep fractional fatigue even across disconnect and checkpoint boundaries.
    units: u32,
    heal_ticks: u16,
}

impl Recovery {
    pub(super) fn new(generation: u32) -> Self {
        Self {
            generation,
            units: 0,
            heal_ticks: 0,
        }
    }

    pub(super) fn valid(self, life: CharacterLife) -> bool {
        self.generation == life.generation && self.units <= MAX && self.heal_ticks < HEAL_TICKS
    }

    pub(super) fn fatigue(self) -> u16 {
        (self.units / SCALE) as u16
    }

    pub(super) fn melee_ticks(self) -> u8 {
        match self.fatigue() {
            0..6000 => 12,
            6000..9000 => 18,
            _ => 24,
        }
    }

    fn add(&mut self, units: u32) {
        self.units = (self.units + units).min(MAX);
    }

    pub(super) fn mine(&mut self) {
        self.add(3 * SCALE);
    }

    pub(super) fn hit(&mut self) {
        self.add(5 * SCALE);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Rest {
    action_id: u64,
    remaining: u16,
}

impl Player {
    pub(super) fn start_rest(&mut self, action_id: u64) -> Result<String> {
        match self.actions.timed {
            Some(TimedAction::Craft(_)) => anyhow::bail!("制作期间不能短休。"),
            Some(TimedAction::Dressing(_)) => anyhow::bail!("请先结束包扎。"),
            Some(TimedAction::Rest(_)) => anyhow::bail!("正在短休。"),
            None => {}
        }
        anyhow::ensure!(self.character.body.grounded, "请落地后再短休。");
        self.actions.timed = Some(TimedAction::Rest(Rest {
            action_id,
            remaining: REST_TICKS,
        }));
        Ok("移动、攻击或受伤会中断短休。".into())
    }

    pub(super) fn cancel_rest(&mut self, action_id: u64) -> Result<String> {
        anyhow::ensure!(
            self.actions
                .rest()
                .is_some_and(|r| r.action_id == action_id),
            "该次短休已结束。"
        );
        self.actions.timed = None;
        Ok("已结束短休。".into())
    }

    pub(super) fn rest_view(&self) -> Option<RestView> {
        self.actions.rest().map(|r| RestView {
            action_id: r.action_id,
            remaining_seconds: r.remaining.div_ceil(SECOND),
            healing_blocked: self.character.injuries.bleeding()
                || !self.character.needs.nourished()
                || self.character.thermal.numb(),
            heal_in: self
                .character
                .thermal
                .heal_wait(
                    HEAL_TICKS - self.character.recovery.heal_ticks,
                    self.character.injuries.impaired(),
                )
                .div_ceil(SECOND),
        })
    }

    pub(super) fn exert(&mut self, input: PlayerInput, moved: bool, jumped: bool) {
        // Blocked movement and missed attacks interrupt but incur no extra cost.
        if moved
            || !self.character.body.grounded
            || input.forward != 0.0
            || input.strafe != 0.0
            || input.jump
            || input.attack
        {
            self.actions.interrupt_rest();
            self.interrupt_crafting("移动、离地或攻击打断制作。");
            self.interrupt_dressing(if input.attack {
                "攻击打断包扎。"
            } else {
                "移动打断包扎。"
            });
        }
        if self.actions.rest().is_none() {
            self.character.recovery.add(if moved { 4 } else { 1 });
            if jumped {
                self.character.recovery.add(2 * SCALE);
            }
        }
    }

    // Run once after all damage and death settlement, before publishing snapshots.
    pub(super) fn recover(&mut self, mut rest: Rest) {
        self.character.recovery.units = self.character.recovery.units.saturating_sub(2 * SCALE);
        if (self.character.hp < 100 || self.character.injuries.wounds.iter().any(|w| w.damage > 0))
            && !self.character.injuries.bleeding()
            && self.character.needs.nourished()
            && self
                .character
                .thermal
                .can_heal(self.character.injuries.impaired())
        {
            self.character.recovery.heal_ticks += 1;
            if self.character.recovery.heal_ticks == HEAL_TICKS {
                self.character.recovery.heal_ticks = 0;
                self.character.hp = (self.character.hp + 1).min(100);
                self.character.injuries.heal();
            }
        }
        rest.remaining -= 1;
        if rest.remaining > 0 {
            self.actions.timed = Some(TimedAction::Rest(rest));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        let mut w = VoxelWorld::fixture(1);
        w.mode = GameMode::Survival;
        w.npcs.clear();
        let (tx, rx) = mpsc::channel(1024);
        w.register_profile(1, [1; 16], "Alice".into(), tx).unwrap();
        (w, rx)
    }

    #[test]
    fn exploration_thresholds_rest_duration_and_no_overheal() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        let mut idle = p.character.recovery;
        let minute = 60 * TICKS_PER_SECOND;
        for _ in 1..30 * minute {
            p.exert(PlayerInput::default(), true, false);
            idle.add(1);
        }
        assert_eq!(p.character.recovery.melee_ticks(), 12);
        p.exert(PlayerInput::default(), true, false);
        assert_eq!(
            (
                p.character.recovery.fatigue(),
                p.character.recovery.melee_ticks()
            ),
            (6000, 18)
        );
        assert_eq!(idle.fatigue(), 1499);
        p.character.recovery.add(MAX);
        assert_eq!(
            (
                p.character.recovery.fatigue(),
                p.character.recovery.melee_ticks()
            ),
            (10000, 24)
        );
        p.character.hp = 99;
        p.start_rest(1).unwrap();
        for step in 1..=REST_TICKS {
            p.exert(PlayerInput::default(), false, false);
            assert!(!p.advance_timed_action(w.registry, &mut w.restored_instances));
            if step == 30 * SECOND {
                assert_eq!(p.character.recovery.fatigue(), 8200);
            }
            if step == 60 * SECOND {
                assert_eq!(p.character.recovery.fatigue(), 6400);
            }
            assert_eq!(p.character.hp, if step < HEAL_TICKS { 99 } else { 100 });
            assert_eq!(p.actions.rest().is_some(), step < REST_TICKS);
        }
        assert_eq!(p.character.recovery, Recovery::new(1));
    }

    #[test]
    fn only_executed_motion_and_hits_count_and_cooldown_is_bounded() {
        let (mut w, _rx) = fixture();
        let attack = PlayerInput {
            attack: true,
            ..Default::default()
        };
        w.tick = 100;
        let p = w.players.get_mut(&1).unwrap();
        p.start_rest(1).unwrap();
        w.input(1, 1, attack).unwrap();
        w.input(
            1,
            2,
            PlayerInput {
                forward: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(w.players[&1].actions.rest().is_some());
        w.tick();
        assert!(w.players[&1].actions.rest().is_none());
        assert_eq!(w.players[&1].character.recovery.units, 1);
        w.players.get_mut(&1).unwrap().start_rest(2).unwrap();
        w.tick();
        assert_eq!(w.players[&1].character.recovery.units, 5);
        assert!(w.players[&1].actions.rest().is_none());
        let mut position = w.players[&1].character.body.position;
        position[2] -= 1.5;
        let npc = w.npcs.spawn((Npc {
            uuid: [4; 16],
            actor: Actor3d {
                id: 1 << 31,
                kind: 1,
                position,
                yaw: 0.,
                hp: 30,
                max_hp: 30,
            },
            body: Body {
                position,
                grounded: true,
                ..Default::default()
            },
            attack_tick: w.tick,
        },));
        w.tick += 12;
        w.action(1, attack);
        assert_eq!(w.players[&1].character.recovery.units, 5 + 5 * SCALE);
        w.players.get_mut(&1).unwrap().character.recovery.add(MAX);
        w.tick += 23;
        w.action(1, attack);
        assert_eq!(w.npcs.npc(npc).actor.hp, 20);
        w.tick += 1;
        w.action(1, attack);
        assert_eq!(w.npcs.npc(npc).actor.hp, 10);
    }

    #[test]
    fn damage_wins_on_healing_boundary_and_death_freezes_until_succession() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.hp = 8;
        p.character.recovery.heal_ticks = HEAL_TICKS - 1;
        p.character.recovery.add(10 * SCALE);
        p.start_rest(1).unwrap();
        let position = [28.5, 7., 31.2];
        w.npcs.spawn((Npc {
            uuid: [4; 16],
            actor: Actor3d {
                id: 1 << 31,
                kind: 1,
                position,
                yaw: 0.,
                hp: 30,
                max_hp: 30,
            },
            body: Body {
                position,
                grounded: true,
                ..Default::default()
            },
            attack_tick: 0,
        },));
        w.tick = 29;
        w.tick();
        let p = w.players.get_mut(&1).unwrap();
        assert!(p.actions.rest().is_none());
        assert_eq!(
            (
                p.character.hp,
                p.character.recovery.heal_ticks,
                p.character.recovery.fatigue()
            ),
            (4, HEAL_TICKS - 1, 10)
        );
        p.start_rest(2).unwrap();
        w.tick = 59;
        w.restart_inline_after_skip();
        w.tick();
        let frozen = w.players[&1].character.recovery;
        assert!(w.awaiting_successor(1) && w.players[&1].actions.rest().is_none());
        w.tick();
        assert_eq!(w.players[&1].character.recovery, frozen);
        w.new_character(1, 1);
        assert_eq!(w.players[&1].character.recovery, Recovery::new(2));
        assert!(w.players[&1].actions.rest().is_none());
    }

    #[test]
    fn partial_healing_persists_but_action_does_not_and_bad_records_fail_closed() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.hp = 90;
        p.character.recovery.units = 300 * SCALE + 7;
        p.character.recovery.heal_ticks = HEAL_TICKS - 2;
        p.start_rest(1).unwrap();
        w.tick();
        let before = w.players[&1].character.recovery;
        assert_eq!(before.units, 298 * SCALE + 7);
        assert_eq!(before.heal_ticks, HEAL_TICKS - 1);
        let dir = crate::test_dir("recovery");
        let path = dir.path().join("world.bin");
        w.save(&path).unwrap();
        let mut loaded = VoxelWorld::load(&path).unwrap();
        let (tx, _rx) = mpsc::channel(1024);
        loaded
            .register_profile(2, [1; 16], "again".into(), tx)
            .unwrap();
        let p = loaded.players.get_mut(&2).unwrap();
        assert!(p.actions.rest().is_none());
        assert_eq!((p.character.recovery, p.character.hp), (before, 90));
        loaded.tick();
        let p = loaded.players.get_mut(&2).unwrap();
        assert_eq!(p.character.hp, 90);
        p.start_rest(1).unwrap();
        loaded.tick();
        assert_eq!(loaded.players[&2].character.hp, 91);
        assert_eq!(loaded.players[&2].character.recovery.heal_ticks, 0);
        let bytes = std::fs::read(&path).unwrap();
        for bad in [
            None,
            Some(Recovery {
                units: MAX + 1,
                ..before
            }),
            Some(Recovery {
                generation: 2,
                ..before
            }),
            Some(Recovery {
                heal_ticks: HEAL_TICKS,
                ..before
            }),
        ] {
            let mut saved: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
            let records = &mut saved.survival.as_mut().unwrap().recovery;
            records.clear();
            if let Some(record) = bad {
                records.insert([1; 16], record);
            }
            let mut broken = bytes[..8].to_vec();
            broken.extend(rmp_serde::to_vec(&saved).unwrap());
            std::fs::write(&path, &broken).unwrap();
            assert!(VoxelWorld::open_or_create(&path, GameMode::Sandbox).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), broken);
        }
    }
}
