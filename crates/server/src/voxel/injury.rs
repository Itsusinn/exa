//! Authoritative trauma belongs to the life. A dressing belongs to one connection.
use super::*;
use BodyPart::*;

const LOSS_PERIOD: u16 = 5 * TICKS_PER_SECOND as u16;
// Rotate on actual contact, independent of clock, attack attempts and reconnects.
const HIT_ORDER: [BodyPart; 6] = [LeftLeg, RightArm, Torso, RightLeg, LeftArm, Head];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Injuries {
    generation: u32,
    pub(super) wounds: [Wound; 6],
    next_hit: u8,
    loss_units: u16,
}

impl Injuries {
    pub(super) fn new(generation: u32) -> Self {
        Self {
            generation,
            wounds: Default::default(),
            next_hit: 0,
            loss_units: 0,
        }
    }

    pub(super) fn valid(self, life: CharacterLife) -> bool {
        self.generation == life.generation
            && (self.next_hit as usize) < HIT_ORDER.len()
            && self.loss_units < LOSS_PERIOD
            && (self.bleeding() || self.loss_units == 0)
            && self.wounds.iter().all(|w| {
                w.damage <= 100
                    && if w.damage == 0 {
                        *w == Wound::default()
                    } else if w.bandaged {
                        w.bleeding == 0
                    } else {
                        w.bleeding == grade(w.damage)
                    }
            })
    }

    fn hit(&mut self) {
        let part = HIT_ORDER[self.next_hit as usize];
        self.next_hit = (self.next_hit + 1) % 6;
        let wound = &mut self.wounds[part as usize];
        wound.damage = (wound.damage + 16).min(100);
        wound.bleeding = grade(wound.damage);
        wound.bandaged = false;
    }

    pub(super) fn bleeding(self) -> bool {
        self.wounds.iter().any(|w| w.bleeding > 0)
    }

    pub(super) fn arm_delay(self) -> u8 {
        (self.wounds[LeftArm as usize].damage + self.wounds[RightArm as usize].damage).div_ceil(20)
    }

    pub(super) fn impaired(self) -> bool {
        self.wounds[Head as usize].damage + self.wounds[Torso as usize].damage > 0
    }

    pub(super) fn heal(&mut self) {
        for w in &mut self.wounds {
            w.damage = w.damage.saturating_sub(4);
            if w.damage == 0 {
                *w = Wound::default();
            }
        }
    }
}

fn grade(damage: u8) -> u8 {
    (damage / 32 + 1).min(3)
}

pub(super) enum Damage {
    OutOfWorld,
    Enemy(GameMode),
    Dehydration,
    Starvation,
    Cold,
    BloodLoss,
}

#[derive(Clone, Copy)]
pub(super) struct Dressing {
    pub(super) view: DressingView,
    revision: u64,
    slot: u8,
}

impl Player {
    // Single HP transition for all sources. Only the first lethal source can reach zero.
    pub(super) fn hurt(&mut self, source: Damage) {
        if self.character.hp <= 0 {
            return;
        }
        self.interrupt_crafting("受伤打断制作。");
        self.actions.interrupt_rest();
        if !matches!(source, Damage::BloodLoss) {
            self.interrupt_dressing("受伤打断包扎。");
        }
        let (amount, cause) = match source {
            Damage::OutOfWorld => (self.character.hp, DeathCause::OutOfWorld),
            Damage::Enemy(mode) => {
                if mode == GameMode::Survival {
                    self.character.injuries.hit();
                }
                (4, DeathCause::Combat)
            }
            Damage::Dehydration => (2, DeathCause::Dehydration),
            Damage::Starvation => (2, DeathCause::Starvation),
            Damage::Cold => (2, DeathCause::Hypothermia),
            Damage::BloodLoss => (1, DeathCause::BloodLoss),
        };
        self.character.hp = (self.character.hp - amount).max(0);
        if self.character.hp == 0 {
            self.character.death_cause = Some(cause);
        }
    }

    pub(super) fn bleed(&mut self) {
        if self.character.hp == 0 {
            return;
        }
        let i = &mut self.character.injuries;
        i.loss_units += i
            .wounds
            .iter()
            .map(|w| u16::from(w.bleeding))
            .sum::<u16>()
            .min(5);
        if i.loss_units >= LOSS_PERIOD {
            i.loss_units -= LOSS_PERIOD;
            self.hurt(Damage::BloodLoss);
        }
    }

    pub(super) fn interrupt_dressing(&mut self, reason: &str) {
        if self.actions.dressing().is_some() {
            self.actions.timed = None;
            self.actions.needs_reply.1 = reason.into();
        }
    }

    pub(super) fn cancel_dressing(&mut self, action_id: u64) -> Result<String> {
        anyhow::ensure!(
            self.actions
                .dressing()
                .is_some_and(|d| d.view.action_id == action_id),
            "该次包扎已结束。"
        );
        self.actions.timed = None;
        Ok("已取消包扎，未消耗绷带。".into())
    }

    pub(super) fn start_dressing(
        &mut self,
        action_id: u64,
        revision: u64,
        part: BodyPart,
        slot: u8,
        item_id: &str,
    ) -> Result<String> {
        match self.actions.timed {
            Some(TimedAction::Rest(_)) => anyhow::bail!("请先结束短休。"),
            Some(TimedAction::Dressing(_)) => anyhow::bail!("正在包扎。"),
            Some(TimedAction::Craft(_)) => anyhow::bail!("制作期间不能包扎。"),
            None => {}
        }
        anyhow::ensure!(self.character.body.grounded, "请落地后再包扎。");
        anyhow::ensure!(item_id == BANDAGE, "请选择绷带。");
        let action = Dressing {
            view: DressingView {
                action_id,
                part,
                remaining: DRESSING_TICKS,
            },
            revision,
            slot,
        };
        self.check_dressing(action)?;
        self.actions.timed = Some(TimedAction::Dressing(action));
        Ok("原地包扎中，请保持静止。".into())
    }

    fn check_dressing(&self, action: Dressing) -> Result<()> {
        anyhow::ensure!(
            self.character.injuries.wounds[action.view.part as usize].bleeding > 0,
            "此处没有流血。"
        );
        anyhow::ensure!(
            action.revision == self.character.inventory.revision
                && self
                    .character
                    .inventory
                    .slots
                    .get(action.slot as usize)
                    .and_then(Option::as_ref)
                    .is_some_and(|s| s.item_id == BANDAGE
                        && s.quantity > 0
                        && s.instance.is_none()),
            "背包或绷带已变化，包扎中止。"
        );
        Ok(())
    }

    // Called after movement, inventory actions, hazards, NPC hits and death settlement.
    pub(super) fn advance_dressing(&mut self, mut action: Dressing) -> bool {
        if let Err(e) = self.check_dressing(action) {
            self.actions.needs_reply.1 = e.to_string();
            return false;
        }
        action.view.remaining -= 1;
        if action.view.remaining > 0 {
            self.actions.timed = Some(TimedAction::Dressing(action));
            return false;
        }
        let Ok(revision) = inventory::next_revision(action.revision) else {
            self.actions.needs_reply.1 = "背包无法更新，包扎中止。".into();
            return false;
        };
        let cell = &mut self.character.inventory.slots[action.slot as usize];
        let item = cell.as_mut().unwrap();
        item.quantity -= 1;
        if item.quantity == 0 {
            *cell = None;
        }
        self.character.inventory.revision = revision;
        let wound = &mut self.character.injuries.wounds[action.view.part as usize];
        wound.bleeding = 0;
        wound.bandaged = true;
        if !self.character.injuries.bleeding() {
            self.character.injuries.loss_units = 0;
        }
        self.actions.needs_reply.1 = "已止血。短休可恢复伤势。".into();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        let mut w = VoxelWorld::fixture(1);
        w.mode = GameMode::Survival;
        w.npcs.clear();
        let (tx, rx) = mpsc::channel(2048);
        w.register_profile(1, [1; 16], "Alice".into(), tx).unwrap();
        (w, rx)
    }

    fn request(id: u64) -> NeedsRequest {
        NeedsRequest {
            player_id: 1,
            generation: 1,
            request_id: id,
            revision: 0,
            action: NeedsAction::Bandage {
                part: LeftLeg,
                slot: 8,
                item_id: BANDAGE.into(),
            },
        }
    }

    fn enemy(w: &mut VoxelWorld) {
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
    }

    #[test]
    fn contact_rotates_and_accumulates_but_sandbox_and_metabolic_costs_never_wound() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        for source in [
            Damage::Cold,
            Damage::Starvation,
            Damage::Enemy(GameMode::Sandbox),
        ] {
            p.hurt(source);
        }
        assert_eq!(
            (p.character.hp, p.character.injuries),
            (92, Injuries::new(1))
        );
        for (index, part) in HIT_ORDER.into_iter().enumerate() {
            p.hurt(Damage::Enemy(GameMode::Survival));
            assert_eq!(p.character.hp, 88 - index as i32 * 4);
            assert_eq!(
                p.character.injuries.wounds[part as usize],
                Wound {
                    damage: 16,
                    bleeding: 1,
                    bandaged: false
                }
            );
        }
        assert_eq!(p.melee_ticks(), 14);
        for _ in 0..60 {
            p.character.injuries.hit();
        }
        assert!(p
            .character
            .injuries
            .wounds
            .iter()
            .all(|w| w.damage == 100 && w.bleeding == 3));
        for _ in 0..30 {
            p.bleed();
        }
        assert_eq!(p.character.hp, 67);
        w.mode = GameMode::Sandbox;
        // Keep the fixture consistent with sandbox sight checks when switching
        // modes. A survival roster here would cause the contact to be rejected.
        w.frontier.roster = None;
        let before = w.players[&1].character.injuries;
        enemy(&mut w);
        w.tick = 29;
        w.tick();
        assert_eq!(w.players[&1].character.injuries, before);
        assert_eq!(w.players[&1].character.hp, 63);
        assert!(w.survival_view(&w.players[&1]).is_none());
    }

    #[test]
    fn two_encounters_with_two_contacts_each_leave_room_for_self_rescue() {
        let (mut w, _rx) = fixture();
        w.needs_request(
            1,
            NeedsRequest {
                action: NeedsAction::Claim,
                ..request(1)
            },
        );
        for encounter in 0..2 {
            enemy(&mut w);
            for _ in 0..60 {
                w.tick();
            }
            w.npcs.clear();
            for (index, &part) in HIT_ORDER.iter().enumerate().skip(encounter * 2).take(2) {
                let p = &w.players[&1];
                assert_eq!(p.character.injuries.wounds[part as usize].bleeding, 1);
                let mut r = request(index as u64 + 2);
                r.revision = p.character.inventory.revision;
                if let NeedsAction::Bandage { part: target, .. } = &mut r.action {
                    *target = part;
                }
                w.needs_request(1, r);
                for _ in 0..DRESSING_TICKS {
                    w.tick();
                }
            }
            let p = &w.players[&1];
            println!(
                "encounter {} hp={} dressings={:?} wounds={:?} cooldown={}",
                encounter + 1,
                p.character.hp,
                p.character.inventory.slots[8],
                p.character.injuries.wounds,
                w.needs_view(p).claim_in
            );
            assert!(!p.character.injuries.bleeding() && p.character.hp >= 75);
        }
        assert!(w.players[&1].character.inventory.slots[8].is_none());
        w.players.get_mut(&1).unwrap().start_rest(10).unwrap();
        let hp = w.players[&1].character.hp;
        for _ in 0..300 {
            w.tick();
        }
        assert_eq!(w.players[&1].character.hp, hp + 1);
    }

    #[test]
    fn bleed_can_kill_on_final_tick_once_and_new_life_rejects_old_action() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.injuries.hit();
        p.character.injuries.loss_units = 60;
        p.character.hp = 1;
        w.needs_request(1, request(1));
        for _ in 1..90 {
            w.tick();
        }
        assert_eq!(w.players[&1].character.hp, 1);
        enemy(&mut w);
        w.tick();
        let p = &w.players[&1];
        assert_eq!(p.character.hp, 0);
        assert!(p.actions.dressing().is_none() && p.character.life.died_at.is_some());
        assert_eq!(p.character.injuries.next_hit, 1);
        assert_eq!(p.character.death_cause, Some(DeathCause::BloodLoss));
        let frozen = p.character.injuries;
        for _ in 0..90 {
            w.tick();
        }
        assert_eq!(w.players[&1].character.injuries, frozen);
        let view = w.survival_view(&w.players[&1]).unwrap();
        assert_eq!(view.remains.len(), 1);
        assert_eq!(view.remains[0].stacks, 4);
        w.new_character(1, 1);
        w.needs_request(1, request(99));
        let p = &w.players[&1];
        assert_eq!(p.character.injuries, Injuries::new(2));
        assert_eq!(p.actions.needs_reply.0, 0);
        assert_eq!(p.character.inventory.slots[8].as_ref().unwrap().quantity, 2);
    }

    #[test]
    fn ninety_steps_allow_self_loss_but_not_last_step_hit_or_inventory_change() {
        for reason in [
            "enemy", "bag", "move", "attack", "spawn", "cancel", "success",
        ] {
            let (mut w, _rx) = fixture();
            let p = w.players.get_mut(&1).unwrap();
            p.hurt(Damage::Enemy(GameMode::Survival));
            p.character.injuries.loss_units = 60;
            assert!(p.start_dressing(1, 0, Head, 8, BANDAGE).is_err());
            assert!(p.start_dressing(1, 0, LeftLeg, 1, BANDAGE).is_err());
            assert!(p.start_dressing(1, 0, LeftLeg, 8, DRINK).is_err());
            assert!(p.start_dressing(1, 1, LeftLeg, 8, BANDAGE).is_err());
            p.start_rest(1).unwrap();
            assert!(p.start_dressing(1, 0, LeftLeg, 8, BANDAGE).is_err());
            p.cancel_rest(1).unwrap();
            w.needs_request(1, request(1));
            assert!(w.players.get_mut(&1).unwrap().start_rest(2).is_err());
            w.needs_request(
                1,
                NeedsRequest {
                    action: NeedsAction::CancelBandage { action_id: 2 },
                    ..request(2)
                },
            );
            for _ in 1..90 {
                w.tick();
            }
            let p = &w.players[&1];
            assert_eq!(p.actions.dressing().unwrap().view.remaining, 1);
            assert_eq!(p.character.inventory.slots[8].as_ref().unwrap().quantity, 2);
            match reason {
                "enemy" => enemy(&mut w),
                "bag" => w.inventory_command(
                    1,
                    InventoryCommand::Move {
                        revision: 0,
                        from: 1,
                        to: 4,
                        quantity: 1,
                    },
                ),
                "move" | "attack" => w
                    .input(
                        1,
                        1,
                        PlayerInput {
                            forward: if reason == "move" { 1. } else { 0. },
                            attack: reason == "attack",
                            ..Default::default()
                        },
                    )
                    .unwrap(),
                "spawn" => w.chat(1, "/spawn".into()).unwrap(),
                "cancel" => w.needs_request(
                    1,
                    NeedsRequest {
                        action: NeedsAction::CancelBandage { action_id: 1 },
                        ..request(3)
                    },
                ),
                _ => (),
            }
            w.tick();
            w.needs_request(1, request(1));
            let p = &w.players[&1];
            assert!(p.actions.dressing().is_none(), "{reason}");
            assert_eq!(p.character.hp, if reason == "enemy" { 91 } else { 95 });
            assert_eq!(
                p.character.inventory.slots[8].as_ref().unwrap().quantity,
                if reason == "success" { 1 } else { 2 }
            );
            let wound = p.character.injuries.wounds[4];
            assert_eq!(wound.damage, 16);
            assert_eq!(wound.bandaged, reason == "success");
            if reason == "success" {
                assert_eq!(wound.bleeding, 0);
                assert_eq!(p.character.inventory.revision, 1);
                let p = w.players.get_mut(&1).unwrap();
                for _ in 0..6 {
                    p.character.injuries.hit();
                }
                assert_eq!(
                    p.character.injuries.wounds[4],
                    Wound {
                        damage: 32,
                        bleeding: 2,
                        bandaged: false
                    }
                );
            }
        }
    }

    #[test]
    fn rest_heals_at_full_hp_but_not_while_bleeding_and_head_injury_slows_it() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.injuries.hit();
        p.start_rest(1).unwrap();
        for _ in 0..150 {
            assert!(!p.advance_timed_action(w.registry, &mut w.restored_instances));
        }
        assert_eq!(p.character.injuries.wounds[4].damage, 16);
        p.character.injuries.wounds[4] = Wound {
            damage: 8,
            bleeding: 0,
            bandaged: true,
        };
        p.character.injuries.wounds[0] = Wound {
            damage: 4,
            bleeding: 0,
            bandaged: true,
        };
        for _ in 1..300 {
            w.tick();
        }
        assert_eq!(w.players[&1].character.injuries.wounds[0].damage, 4);
        w.tick();
        let p = w.players.get_mut(&1).unwrap();
        assert_eq!(
            (p.character.hp, p.character.injuries.wounds[4].damage),
            (100, 4)
        );
        p.character.hp = 99;
        for _ in 0..150 {
            w.tick();
        }
        assert_eq!(w.players[&1].character.hp, 100);
        assert_eq!(
            w.players[&1].character.injuries.wounds,
            [Wound::default(); 6]
        );
    }

    #[test]
    fn checkpoint_freezes_loss_and_hit_order_without_action_and_invalid_records_fail_closed() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.hurt(Damage::Enemy(GameMode::Survival));
        p.character.injuries.loss_units = 148;
        w.needs_request(1, request(1));
        w.tick();
        let original = w.players[&1].character.injuries;
        assert!(w.players[&1].actions.dressing().is_some());
        w.unregister_player(1);
        let (tx, _rx) = mpsc::channel(1024);
        w.register_profile(2, [2; 16], "Bob".into(), tx.clone())
            .unwrap();
        for _ in 0..160 {
            w.tick();
        }
        let dir = crate::test_dir("injuries");
        let path = dir.path().join("world.bin");
        w.save(&path).unwrap();
        let mut loaded = VoxelWorld::load(&path).unwrap();
        loaded
            .register_profile(3, [1; 16], "Alice".into(), tx)
            .unwrap();
        let p = &loaded.players[&3];
        assert_eq!(p.character.injuries, original);
        assert!(p.actions.dressing().is_none());
        assert_eq!(p.character.inventory.slots[8].as_ref().unwrap().quantity, 2);
        loaded.tick();
        assert_eq!(loaded.players[&3].character.hp, 95);
        let bytes = std::fs::read(&path).unwrap();
        for variant in 0..8 {
            let mut save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
            let map = &mut save.survival.as_mut().unwrap().injuries;
            let i = map.get_mut(&[1; 16]).unwrap();
            match variant {
                0 => i.generation += 1,
                1 => i.next_hit = 6,
                2 => i.loss_units = LOSS_PERIOD,
                3 => i.wounds[4].damage = 101,
                4 => i.wounds[4].bleeding = 4,
                5 => i.wounds[4].bandaged = true,
                6 => i.wounds[4] = Wound::default(),
                _ => {
                    map.remove(&[1; 16]);
                }
            }
            let mut broken = bytes[..8].to_vec();
            broken.extend(rmp_serde::to_vec(&save).unwrap());
            std::fs::write(&path, &broken).unwrap();
            assert!(VoxelWorld::open_or_create(&path, GameMode::Sandbox).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), broken);
        }
    }
}
