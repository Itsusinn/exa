//! World calendar advances only on simulated steps. No wall-clock or offline catch-up.
use serde::{Deserialize, Serialize};

pub const TICKS_PER_SECOND: u64 = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameMode {
    #[default]
    Sandbox,
    Survival,
}

/// Integer ticks preserve the fractional second through saves and reconnects.
/// Migrated worlds start a new calendar without resetting their simulation tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorldClock(u64);

impl WorldClock {
    pub fn advance_tick(&mut self) {
        self.0 += 1;
    }

    pub fn elapsed_ticks(self) -> u64 {
        self.0
    }

    pub fn elapsed_seconds(self) -> u64 {
        self.0 / TICKS_PER_SECOND
    }

    /// Day (one-based), hour and minute. The first day starts at 08:00.
    pub fn calendar(self) -> (u64, u8, u8) {
        let minutes = self.elapsed_seconds() / 60 + 8 * 60;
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
}
