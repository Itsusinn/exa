//! World calendar advances only on simulated steps. No wall-clock or offline catch-up.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(not(verus_keep_ghost))]
use serde::{Deserialize, Serialize};

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const TICKS_PER_SECOND: u64 = 30;

#[cfg(not(verus_keep_ghost))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameMode {
    #[default]
    Sandbox,
    Survival,
}

/// Integer ticks preserve the fractional second through saves and reconnects.
/// Migrated worlds start a new calendar without resetting their simulation tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(
    not(verus_keep_ghost),
    derive(Serialize, Deserialize),
    serde(transparent)
)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct WorldClock(u64);

#[cfg(verus_keep_ghost)]
verus! {
    impl WorldClock {
        pub closed spec fn ticks(&self) -> int { self.0 as int }
    }
}

impl WorldClock {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        requires old(self).ticks() < u64::MAX,
        ensures final(self).ticks() == old(self).ticks() + 1,
    ))]
    pub fn advance_tick(&mut self) {
        self.0 += 1;
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == self.ticks()))]
    pub fn elapsed_ticks(self) -> u64 {
        self.0
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == self.ticks() / 30))]
    pub fn elapsed_seconds(self) -> u64 {
        self.0 / TICKS_PER_SECOND
    }

    /// Day (one-based), hour and minute. The first day starts at 08:00.
    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        ensures
            r.0 >= 1, r.1 < 24, r.2 < 60,
            (r.0 - 1) * 1440 + r.1 * 60 + r.2 == self.ticks() / 1800 + 480,
    ))]
    pub fn calendar(self) -> (u64, u8, u8) {
        let minutes = self.elapsed_seconds() / 60 + 8 * 60;
        #[cfg(verus_keep_ghost)]
        proof! {
            vstd::arithmetic::div_mod::lemma_div_denominator(self.ticks(), 30, 60);
            vstd::arithmetic::div_mod::lemma_div_denominator(minutes as int, 60, 24);
        }
        (
            minutes / 1440 + 1,
            (minutes / 60 % 24) as u8,
            (minutes % 60) as u8,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_steps_and_midnight() {
        let mut clock = WorldClock::default();
        assert_eq!(clock.calendar(), (1, 8, 0));
        for _ in 0..29 {
            clock.advance_tick();
        }
        assert_eq!(clock.elapsed_seconds(), 0);
        clock.advance_tick();
        assert_eq!(clock.elapsed_seconds(), 1);
        let mut midnight = WorldClock(57_600 * TICKS_PER_SECOND - 1);
        assert_eq!(midnight.calendar(), (1, 23, 59));
        midnight.advance_tick();
        assert_eq!(midnight.calendar(), (2, 0, 0));
        assert_eq!(WorldClock(86_400 * TICKS_PER_SECOND).calendar(), (2, 8, 0));
    }

    #[test]
    fn final_representable_tick_preserves_elapsed_minutes() {
        let mut clock = WorldClock(u64::MAX - 1);
        clock.advance_tick();
        assert_eq!(clock.elapsed_ticks(), u64::MAX);
        let (day, hour, minute) = clock.calendar();
        assert!(day >= 1 && hour < 24 && minute < 60);
        let total = (u128::from(day) - 1) * 1440 + u128::from(hour) * 60 + u128::from(minute);
        assert_eq!(total, u128::from(u64::MAX) / 1800 + 480);
    }
}
