//! Only the integrator belongs to a life. Terrain and trends are re-sampled online.
use super::*;

const SECOND: u8 = TICKS_PER_SECOND as u8;
const DAMAGE_PERIOD: u8 = 5 * SECOND;
const NORMAL: u16 = 3680;
const MINIMUM: u16 = 3200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Thermal {
    generation: u32,
    temperature: u16,
    ticks: u8,
    moving: u8,
    damage_ticks: u8,
}

impl Thermal {
    pub(super) fn new(generation: u32) -> Self {
        Self {
            generation,
            temperature: NORMAL,
            ticks: 0,
            moving: 0,
            damage_ticks: 0,
        }
    }

    pub(super) fn valid(self, life: CharacterLife) -> bool {
        self.generation == life.generation
            && (MINIMUM..=NORMAL).contains(&self.temperature)
            && self.ticks < SECOND
            && self.moving <= self.ticks
            && self.damage_ticks < DAMAGE_PERIOD
            && if self.cold() == Cold::Severe {
                // A downward crossing is possible only on the second boundary.
                self.damage_ticks % SECOND == self.ticks
            } else {
                self.damage_ticks == 0
            }
    }

    pub(super) fn cold(self) -> Cold {
        match self.temperature {
            3600.. => Cold::Normal,
            3500.. => Cold::Chilly,
            3300.. => Cold::Hypothermia,
            _ => Cold::Severe,
        }
    }

    pub(super) fn numb(self) -> bool {
        matches!(self.cold(), Cold::Hypothermia | Cold::Severe)
    }

    pub(super) fn can_heal(self, impaired: bool) -> bool {
        !self.numb() && self.ticks.is_multiple_of(self.heal_interval(impaired))
    }

    fn heal_interval(self, impaired: bool) -> u8 {
        match (self.cold() == Cold::Chilly, impaired) {
            (true, true) => 3,
            (true, false) | (false, true) => 2,
            _ => 1,
        }
    }

    pub(super) fn heal_wait(self, remaining: u16, impaired: bool) -> u16 {
        let interval = self.heal_interval(impaired);
        u16::from(interval) * remaining - u16::from(self.ticks % interval)
    }

    fn advance(
        &mut self,
        moved: bool,
        resting: bool,
        exposure: &mut Exposure,
        sample: impl FnOnce() -> Exposure,
    ) -> i32 {
        let severe = self.cold() == Cold::Severe;
        self.ticks += 1;
        self.moving += u8::from(moved);
        if self.ticks == SECOND {
            *exposure = sample();
            exposure.active = self.moving >= SECOND / 3;
            let (target, rate) = exposure.exchange(resting);
            let before = self.temperature;
            self.temperature = before + rate.min(target.saturating_sub(before))
                - rate.min(before.saturating_sub(target));
            exposure.change = (i32::from(self.temperature) - i32::from(before)) as i8;
            self.ticks = 0;
            self.moving = 0;
        }
        if self.cold() != Cold::Severe {
            self.damage_ticks = 0;
        } else if severe {
            self.damage_ticks += 1;
            if self.damage_ticks == DAMAGE_PERIOD {
                self.damage_ticks = 0;
                return 2;
            }
        }
        0
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct Exposure {
    shelter: Shelter,
    high: bool,
    snow: bool,
    night: bool,
    active: bool,
    change: i8,
}

impl Exposure {
    // Five short ground probes, one overhead ray, four horizontal rays. A missing
    // section blocks movement but must never supply insulation or snow.
    fn sample(position: [f32; 3], clock: WorldClock, mut read: impl FnMut([i32; 3]) -> u8) -> Self {
        let [x, y, z] = position.map(|v| v.floor() as i32);
        let directions = [[1, 0], [-1, 0], [0, 1], [0, -1]];
        let snow = std::iter::once([0, 0]).chain(directions).any(|[dx, dz]| {
            (-2..=0).any(|dy| matches!(read([x + dx, y + dy, z + dz]), SNOW | ICE))
        });
        let roof = (2..=9)
            .map(|h| read([x, y + h, z]))
            .find(|b| furniture(*b).is_none() && !matches!(*b, AIR | WATER | 255));
        let shelter = match roof {
            None => Shelter::Open,
            Some(LEAVES | PINE_LEAVES | BIRCH_LEAVES) => Shelter::Covered,
            Some(_) => {
                let walls = directions
                    .into_iter()
                    .filter(|&[dx, dz]| {
                        (1..=5).any(|d| {
                            let block = read([x + dx * d, y + 1, z + dz * d]);
                            furniture(block).is_none()
                                && !matches!(
                                    block,
                                    AIR | WATER | 255 | LEAVES | PINE_LEAVES | BIRCH_LEAVES
                                )
                        })
                    })
                    .count();
                if walls >= 3 {
                    Shelter::Enclosed
                } else {
                    Shelter::Covered
                }
            }
        };
        Self {
            shelter,
            high: y >= 65,
            snow,
            night: !(6..19).contains(&clock.calendar().1),
            ..Self::default()
        }
    }

    // Target and maximum change per second. Ordinary lowland nights cannot
    // cause hypothermia. A simple three-sided hut always permits recovery.
    fn exchange(self, resting: bool) -> (u16, u16) {
        if self.shelter == Shelter::Enclosed {
            return (NORMAL, if resting { 5 } else { 2 });
        }
        let covered = self.shelter == Shelter::Covered;
        if self.high || self.snow {
            if covered {
                return (if self.active { 3550 } else { 3450 }, 1);
            }
            let severity = 2 + u16::from(self.night) + u16::from(self.high && self.snow);
            return (MINIMUM, severity - u16::from(self.active));
        }
        if self.night && !covered && !self.active {
            (3550, 1)
        } else {
            (NORMAL, 2)
        }
    }
}

impl Player {
    pub(super) fn regulate(&mut self, grid: &Grid, clock: WorldClock, moved: bool) {
        let damage = self.character.thermal.advance(
            moved,
            self.actions.rest.is_some(),
            &mut self.character.exposure,
            || Exposure::sample(self.character.body.position, clock, |cell| grid.get(cell)),
        );
        if damage > 0 {
            self.hurt(injury::Damage::Cold);
        }
    }

    pub(super) fn melee_ticks(&self) -> u8 {
        self.character.recovery.melee_ticks()
            + self.character.injuries.arm_delay()
            + if self.character.thermal.numb() { 6 } else { 0 }
    }

    pub(super) fn thermal_view(&self) -> ThermalView {
        let t = self.character.thermal;
        let e = self.character.exposure;
        ThermalView {
            temperature: t.temperature,
            change: e.change,
            cold: t.cold(),
            shelter: e.shelter,
            snow: e.snow,
            high: e.high,
            night: e.night,
            active: e.active,
            damage_in: if t.cold() == Cold::Severe {
                u16::from((DAMAGE_PERIOD - t.damage_ticks).div_ceil(SECOND))
            } else {
                0
            },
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
        let (tx, rx) = mpsc::channel(2048);
        w.register_profile(1, [1; 16], "Alice".into(), tx).unwrap();
        (w, rx)
    }

    fn second(t: &mut Thermal, exposure: Exposure, moving: bool, rest: bool) -> i32 {
        let mut e = Exposure::default();
        (0..SECOND)
            .map(|_| t.advance(moving, rest, &mut e, || exposure))
            .sum()
    }

    #[test]
    fn night_starts_at_nineteen_and_ends_at_six_even_under_cover() {
        let mut clock = WorldClock::default();
        let hour = 3600 * TICKS_PER_SECOND;
        for (ticks, night) in [
            (11 * hour - 1, false),
            (11 * hour, true),
            (16 * hour, true),
            (22 * hour - 1, true),
            (22 * hour, false),
        ] {
            while clock.elapsed_ticks() < ticks {
                clock.advance_tick();
            }
            for (roof, walls, shelter) in [
                (AIR, 3, Shelter::Open),
                (LEAVES, 3, Shelter::Covered),
                (PLANK, 2, Shelter::Covered),
                (PLANK, 3, Shelter::Enclosed),
            ] {
                let sides = [[-5, 71, 0], [5, 71, 0], [0, 71, -5]];
                let e = Exposure::sample([0., 70., 0.], clock, |cell| {
                    if cell == [0, 79, 0] {
                        roof
                    } else if sides[..walls].contains(&cell) {
                        PLANK
                    } else {
                        AIR
                    }
                });
                assert_eq!((e.night, e.shelter), (night, shelter));
                assert_eq!(e.exchange(true).0 == NORMAL, shelter == Shelter::Enclosed);
            }
        }
    }

    #[test]
    fn ordinary_night_plateau_cold_thresholds_and_time_to_rescue() {
        let mut clock = WorldClock::default();
        for _ in 0..11 * 3600 * TICKS_PER_SECOND {
            clock.advance_tick();
        }
        let night = Exposure::sample([0., 30., 0.], clock, |_| AIR);
        assert!(night.night);
        let mut t = Thermal::new(1);
        for _ in 0..600 {
            assert_eq!(second(&mut t, night, false, false), 0);
        }
        assert_eq!(t.temperature, 3550);
        assert_eq!(t.cold(), Cold::Chilly);
        for _ in 0..65 {
            second(&mut t, night, true, false);
        }
        assert_eq!(t.temperature, NORMAL);
        let cold = Exposure::sample(
            [0., 72., 0.],
            clock,
            |[_, y, _]| {
                if y < 72 {
                    ICE
                } else {
                    AIR
                }
            },
        );
        let mut moving = t;
        for i in 1..=96 {
            assert_eq!(second(&mut t, cold, false, false), 0);
            second(&mut moving, cold, true, false);
            assert_eq!(
                t.cold(),
                match i {
                    1..=20 => Cold::Normal,
                    21..=45 => Cold::Chilly,
                    46..=95 => Cold::Hypothermia,
                    _ => Cold::Severe,
                }
            );
        }
        assert!(moving.temperature > t.temperature);
        for _ in 0..4 {
            assert_eq!(second(&mut t, cold, false, false), 0);
        }
        assert_eq!(second(&mut t, cold, false, false), 2);
        let hut = Exposure {
            shelter: Shelter::Enclosed,
            ..cold
        };
        for _ in 0..90 {
            second(&mut t, hut, false, true);
        }
        assert_eq!(t, Thermal::new(1));
    }

    #[test]
    fn sixteen_players_sample_once_per_second_with_bounded_reads() {
        let mut calls = 0;
        let mut reads = 0;
        for mut t in [Thermal::new(1); 16] {
            for _ in 0..(2 * SECOND - 1) {
                t.advance(false, false, &mut Exposure::default(), || {
                    calls += 1;
                    Exposure::sample([0., 10., 0.], WorldClock::default(), |[_, y, _]| {
                        reads += 1;
                        if y == 19 {
                            STONE
                        } else {
                            AIR
                        }
                    })
                });
            }
        }
        assert_eq!(calls, 16);
        assert_eq!(reads, 16 * (15 + 8 + 4 * 5));
    }

    #[test]
    fn unknown_is_not_cover_and_signed_boundary_edits_refresh_next_second() {
        let mut g = Grid::unknown();
        let pos = [-0.5, 70., -16.5];
        let sample = |g: &Grid| Exposure::sample(pos, WorldClock::default(), |cell| g.get(cell));
        let e = sample(&g);
        assert_eq!(e.shelter, Shelter::Open);
        assert!(e.high && !e.snow && g.blocks.is_empty());
        for x in [-16, 0] {
            for z in [-32, -16] {
                assert!(g.apply_chunk([x, 64, z], &[AIR; 4096]));
            }
        }
        g.set([0, 69, -17], ICE);
        let roof = [-1, 73, -17];
        g.set(roof, PINE_LEAVES);
        assert!(sample(&g).snow);
        assert_eq!(sample(&g).shelter, Shelter::Covered);
        g.set(roof, STONE);
        assert_eq!(sample(&g).shelter, Shelter::Covered);
        for cell in [[1, 71, -17], [-1, 71, -15], [-3, 71, -17]] {
            g.set(cell, STONE);
        }
        assert_eq!(sample(&g).shelter, Shelter::Enclosed);
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.position = pos;
        p.character.thermal.temperature = 3480;
        p.start_rest(1).unwrap();
        for _ in 0..SECOND {
            p.regulate(&g, w.clock, false);
        }
        assert_eq!(p.thermal_view().change, 5);
        g.set(roof, AIR);
        for _ in 0..SECOND {
            p.regulate(&g, w.clock, false);
        }
        assert_eq!(p.thermal_view().change, -3);
        assert_eq!(g.blocks.len(), 4);
        w.chat(1, "/spawn".into()).unwrap();
        assert_eq!(w.players[&1].thermal_view().shelter, Shelter::Surveying);
        for _ in 0..SECOND {
            w.tick();
        }
        let view = w.players[&1].thermal_view();
        assert!(!view.high && !view.snow && view.change > 0);
    }

    #[test]
    fn cold_slows_then_blocks_healing_and_extends_melee_only_until_warm() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.hp = 88;
        p.character.thermal.temperature = 3530;
        p.start_rest(1).unwrap();
        for _ in 0..299 {
            w.tick();
        }
        let p = w.players.get_mut(&1).unwrap();
        assert_eq!(p.character.hp, 88);
        assert_eq!(p.rest_view().unwrap().heal_in, 1);
        w.tick();
        let p = w.players.get_mut(&1).unwrap();
        assert_eq!(p.character.hp, 89);
        p.character.thermal.temperature = 3460;
        assert_eq!(p.melee_ticks(), 18);
        assert!(p.rest_view().unwrap().healing_blocked);
        for _ in 0..150 {
            w.tick();
        }
        let p = w.players.get_mut(&1).unwrap();
        assert_eq!(p.character.hp, 89);
        p.character.thermal.temperature = 3500;
        assert_eq!(p.melee_ticks(), 12);
        assert!(!p.rest_view().unwrap().healing_blocked);
    }

    #[test]
    fn melee_cooldown_uses_the_same_penalty_as_the_private_snapshot() {
        let (mut w, _rx) = fixture();
        let attack = PlayerInput {
            attack: true,
            ..Default::default()
        };
        let p = w.players.get_mut(&1).unwrap();
        p.character.thermal.temperature = 3499;
        assert_eq!(w.needs_view(&w.players[&1]).melee_ticks, 18);
        w.tick = 17;
        w.action(1, attack);
        assert_eq!(w.players[&1].actions.attack_tick, 0);
        w.tick = 18;
        w.action(1, attack);
        assert_eq!(w.players[&1].actions.attack_tick, 18);
        w.players.get_mut(&1).unwrap().character.thermal.temperature = 3500;
        w.tick = 30;
        w.action(1, attack);
        assert_eq!(w.players[&1].actions.attack_tick, 30);
    }

    #[test]
    fn severe_cold_exhaustion_and_maximum_arm_injury_bound_melee_delay() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        p.character.thermal.temperature = MINIMUM;
        for _ in 0..2000 {
            p.character.recovery.hit();
        }
        p.character.injuries.wounds.fill(Wound {
            damage: 100,
            bleeding: 3,
            bandaged: false,
        });
        assert_eq!(p.melee_ticks(), 40);
        assert_eq!(p.character.thermal.heal_interval(true), 2);
        p.character.thermal.temperature = 3500;
        assert_eq!(p.character.thermal.heal_interval(true), 3);
        assert_eq!(p.melee_ticks(), 34);
    }

    #[test]
    fn simultaneous_cold_and_enemy_hits_interrupt_once_and_leave_one_bag() {
        for hp in [2, 6, 7] {
            let (mut w, _rx) = fixture();
            let p = w.players.get_mut(&1).unwrap();
            p.character.hp = hp;
            p.start_rest(1).unwrap();
            p.character.thermal.temperature = 3280;
            p.character.thermal.damage_ticks = DAMAGE_PERIOD - 1;
            p.character.thermal.ticks = SECOND - 1;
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
            let p = &w.players[&1];
            assert_eq!(p.character.hp, (hp - 6).max(0));
            assert_eq!(
                p.character.death_cause,
                match hp {
                    2 => Some(DeathCause::Hypothermia),
                    6 => Some(DeathCause::Combat),
                    _ => None,
                }
            );
            assert!(p.actions.rest.is_none());
            if hp == 7 {
                continue;
            }
            let frozen = p.character.thermal;
            for _ in 0..60 {
                w.tick();
            }
            let p = &w.players[&1];
            assert_eq!(p.character.thermal, frozen);
            assert_eq!(w.survival_view(p).unwrap().remains.len(), 1);
            w.new_character(1, 1);
            assert_eq!(w.players[&1].character.thermal, Thermal::new(2));
        }
    }

    #[test]
    fn sandbox_ignores_even_extreme_exposure() {
        let (mut w, _rx) = fixture();
        w.mode = GameMode::Sandbox;
        w.frontier.roster = None; // A sandbox has no survival roster.
        w.terrain.set([28, 6, 32], SNOW);
        for _ in 0..60 {
            w.tick();
        }
        let p = &w.players[&1];
        assert!(w.survival_view(p).is_none());
        assert_eq!(p.character.thermal, Thermal::new(1));
        assert_eq!(p.character.exposure.shelter, Shelter::Surveying);
    }

    fn prepare_shelter(w: &mut VoxelWorld) {
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.position = [28.5, 7., 32.5];
        p.character.hp = 81;
        p.character.thermal.temperature = 3490;
        p.character.inventory.slots[3] = Some(InventoryEntry {
            item_id: w.registry.block_item_id(PLANK).unwrap().into(),
            quantity: 1,
            instance: None,
        });
        w.terrain.set([28, 6, 32], SNOW);
        for y in 7..=10 {
            for i in 27..=30 {
                w.terrain.set([i, y, 30], PLANK);
            }
            for z in 31..=34 {
                for x in [26, 30] {
                    w.terrain.set([x, y, z], PLANK);
                }
            }
        }
        w.terrain.set([28, 10, 31], PLANK);
    }

    #[test]
    fn cold_shelter_graphics_fixture() {
        let (mut w, _rx) = fixture();
        prepare_shelter(&mut w);
        let p = &w.players[&1];
        let e = Exposure::sample(p.character.body.position, w.clock, |cell| {
            w.terrain.get(cell)
        });
        assert!(e.snow && e.shelter == Shelter::Open);
    }

    #[test]
    #[ignore = "Requires a fresh EXA_SHELTER_RUN for the native client"]
    fn prepare_native_shelter() -> Result<()> {
        use std::{fs, io::Write};

        let raw = std::env::var("EXA_SHELTER_RUN")?;
        let id = raw.parse::<i64>()?;
        anyhow::ensure!(id > 0 && raw == id.to_string());
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target");
        anyhow::ensure!(fs::symlink_metadata(&base)?.is_dir());
        let source = base.join("m9q-source");
        if !source.try_exists()? {
            fs::create_dir(&source)?;
        }
        anyhow::ensure!(fs::symlink_metadata(&source)?.is_dir());
        let run = source.join(format!("run-{id}"));
        fs::create_dir(&run)?;
        let dir = run.join("survival");
        fs::create_dir(&dir)?;
        let account = uuid::Uuid::new_v4();
        write!(fs::File::create_new(dir.join("1.uuid"))?, "{account}")?;
        // Keep the original shelter geometry, with the default seed for newly explored columns.
        let mut w = VoxelWorld::with_map(12345, test_fixture::generate(1))?;
        w.mode = GameMode::Survival;
        w.npcs.clear();
        let (tx, _rx) = mpsc::channel(2048);
        w.register_profile(1, *account.as_bytes(), "Alice".into(), tx)?;
        prepare_shelter(&mut w);
        let path = dir.join("world3d.bin");
        w.save(&path)?;
        let mut saved = VoxelWorld::load(&path)?;
        let (tx, _rx) = mpsc::channel(2048);
        saved.register_profile(1, *account.as_bytes(), "Alice".into(), tx)?;
        let p = &saved.players[&1];
        let exposure = Exposure::sample(p.character.body.position, saved.clock, |cell| {
            saved.terrain.get(cell)
        });
        anyhow::ensure!(p.character.hp == 81 && p.character.thermal.temperature == 3490);
        anyhow::ensure!(exposure.snow && exposure.shelter == Shelter::Open);
        anyhow::ensure!(saved.terrain.get([28, 10, 32]) == AIR);
        eprintln!("Snow shelter ready, HP 81, temperature 3490, open sky");
        Ok(())
    }

    #[test]
    fn reconnect_freezes_fractions_and_rejects_invalid_records() {
        let (mut w, _rx) = fixture();
        let p = w.players.get_mut(&1).unwrap();
        let original = Thermal {
            temperature: 3240,
            ticks: 29,
            moving: 14,
            damage_ticks: 149,
            generation: 1,
        };
        p.character.thermal = original;
        p.start_rest(1).unwrap();
        w.unregister_player(1);
        for _ in 0..90 {
            w.tick();
        }
        assert_eq!(w.clock, WorldClock::default());
        let (tx, _other) = mpsc::channel(1024);
        w.register_profile(3, [3; 16], "Bob".into(), tx).unwrap();
        for _ in 0..60 {
            w.tick();
        }
        assert_eq!(w.clock.elapsed_seconds(), 2);
        assert_eq!(w.survival.thermal.as_ref().unwrap()[&[1; 16]], original);
        w.unregister_player(3);
        let dir = crate::test_dir("thermal");
        let path = dir.path().join("world.bin");
        w.save(&path).unwrap();
        let mut loaded = VoxelWorld::load(&path).unwrap();
        let (tx, _rx) = mpsc::channel(1024);
        loaded
            .register_profile(2, [1; 16], "Alice".into(), tx)
            .unwrap();
        let p = &loaded.players[&2];
        assert_eq!(p.character.thermal, original);
        assert!(p.actions.rest.is_none() && p.character.exposure.shelter == Shelter::Surveying);
        loaded.tick();
        let p = &loaded.players[&2];
        assert_eq!(
            (
                p.character.hp,
                p.character.thermal.temperature,
                p.character.thermal.damage_ticks
            ),
            (98, 3242, 0)
        );
        let bytes = std::fs::read(&path).unwrap();
        for bad in [
            None,
            Some(Thermal {
                generation: 2,
                ..original
            }),
            Some(Thermal {
                temperature: 3199,
                ..original
            }),
            Some(Thermal {
                temperature: 3681,
                ..original
            }),
            Some(Thermal {
                ticks: 30,
                ..original
            }),
            Some(Thermal {
                moving: 30,
                ..original
            }),
            Some(Thermal {
                damage_ticks: 148,
                ..original
            }),
            Some(Thermal {
                damage_ticks: 150,
                ..original
            }),
            Some(Thermal {
                temperature: 3500,
                ..original
            }),
        ] {
            let mut save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
            let map = save.survival.as_mut().unwrap().thermal.as_mut().unwrap();
            map.remove(&[1; 16]);
            if let Some(b) = bad {
                map.insert([1; 16], b);
            }
            let mut broken = bytes[..8].to_vec();
            broken.extend(rmp_serde::to_vec(&save).unwrap());
            std::fs::write(&path, &broken).unwrap();
            assert!(VoxelWorld::open_or_create(&path, GameMode::Sandbox).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), broken);
        }
    }
}
