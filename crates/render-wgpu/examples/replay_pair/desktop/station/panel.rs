//! Inspect a 42 by 30 pixel crop around a projected station tank display.
#[derive(Debug, Default)]
pub(super) struct Panel {
    pub dark: usize,
    pub ink: usize,
    pub steel: usize,
}

impl Panel {
    pub fn measure<'a>(rows: impl Iterator<Item = &'a [[u8; 4]]>) -> Self {
        let mut panel = Self::default();
        for (j, row) in rows.enumerate() {
            for (i, &[r, g, b, _]) in row.iter().enumerate() {
                if (14..=28).contains(&i) && (4..=26).contains(&j) {
                    panel.dark += usize::from(r < 55 && g < 70 && b < 80);
                    // White text has a slight green tint. Neither the gold
                    // pressure bar nor a highlight on steel counts as ink.
                    panel.ink += usize::from(r > 185 && g > r && g > b && r.abs_diff(b) <= 8);
                }
                // Look outside the lettering for the cool grey-blue shell.
                // Tone mapping compresses its blue/red spread in daylight.
                if !(6..=36).contains(&i) {
                    panel.steel += usize::from(
                        (121..230).contains(&r)
                            && (14..=50).contains(&b.saturating_sub(r))
                            && g >= r.saturating_add(7)
                            && b >= g.saturating_add(4),
                    );
                }
            }
        }
        panel
    }

    pub fn complete(&self) -> bool {
        self.dark >= 140 && self.ink >= 2 && self.steel >= 30
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_backing_letters_and_outer_steel_separately() {
        let dark = [12, 25, 33, 255];
        let white = [238, 244, 237, 255];
        let steel = [192, 204, 212, 255];
        let gold = [239, 195, 116, 255];
        let check = |backing, text, outer| {
            let mut rows = [[outer; 43]; 31];
            for row in &mut rows {
                row[6..37].fill(backing);
            }
            rows[10][18..22].fill(text);
            Panel::measure(rows.iter().map(|row| row.as_slice())).complete()
        };
        assert!(check(dark, white, steel));
        assert!(check(dark, white, [204, 219, 230, 255]));
        for missing in [dark, gold, steel, [200, 200, 200, 255]] {
            assert!(!check(dark, missing, steel));
        }
        assert!(!check(steel, white, steel));
        for wrong in [
            dark,
            white,
            gold,
            [190, 190, 190, 255],
            [121, 180, 230, 255],
        ] {
            assert!(!check(dark, white, wrong));
        }
    }
}
