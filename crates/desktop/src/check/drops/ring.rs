//! Fixed camera centers for the two multiplayer ground fixtures are in column (1, 1).
use anyhow::{ensure, Result};
use exa_client_runtime::terrain::{Coverage, Frame, Ticket};
use serde_json::{json, Value};

#[derive(Default)]
pub(crate) struct Ring {
    current: usize,
    bits: u32,
    wall: usize,
    ready: bool,
}

impl Ring {
    pub(crate) fn sample(frame: &Frame<'_>) -> Result<Self> {
        let Some(report) = frame.coverage() else {
            return Ok(Self::default());
        };
        let mut ring = Self {
            current: report.guard_current,
            ready: matches!(report.level, Some(Coverage::Guard | Coverage::Full)),
            ..Self::default()
        };
        for r in frame.visible() {
            if let Ticket::Far { tile, .. } = r.ticket {
                if tile.stride == 1 {
                    ring.record(tile.origin, r.vertices)?;
                }
            }
        }
        Ok(ring)
    }

    fn record(&mut self, origin: [i32; 2], vertices: usize) -> Result<()> {
        let [x, z] = origin.map(|n| n.div_euclid(16) - 1);
        // North and south edges, then west and east without corners.
        let index = match (x, z) {
            (-4..=4, -4) => x + 4,
            (-4..=4, 4) => x + 13,
            (-4, -3..=3) => z + 21,
            (4, -3..=3) => z + 28,
            _ => return Ok(()),
        };
        ensure!(self.bits & (1 << index) == 0, "Duplicate guard tile");
        self.bits |= 1 << index;
        // The right wall is visible through a cave ending one column beyond the loaded terrain.
        if origin == [80, 0] {
            self.wall = vertices;
        }
        Ok(())
    }

    pub(super) fn complete(&self) -> bool {
        self.ready && self.current == 81 && self.bits == u32::MAX && self.wall > 0
    }

    pub(super) fn event(&self) -> Value {
        json!({"current":self.current,"mask":self.bits,"wall":self.wall,"ready":self.ready})
    }
}

#[test]
fn wall_and_all_four_corners_are_required() -> Result<()> {
    let mut ring = Ring {
        current: 81,
        ready: true,
        ..Ring::default()
    };
    for x in -4..=6 {
        for z in -4..=6 {
            let origin = [x * 16, z * 16];
            if origin != [80, 0] {
                ring.record(origin, 0)?;
            }
        }
    }
    assert_eq!(ring.bits, u32::MAX ^ (1 << 27));
    assert!(!ring.complete());
    ring.record([80, 0], 0)?;
    assert!(!ring.complete());
    assert!(ring.record([80, 0], 6).is_err());
    ring.wall = 6;
    assert!(ring.complete());
    for bit in [0, 8, 9, 17] {
        ring.bits = u32::MAX ^ (1 << bit);
        assert!(!ring.complete());
    }
    Ok(())
}
