use super::{Result, Value, LARGE};
use anyhow::ensure;
use serde_json::json;

// Require filled text buttons on the left. Ignore scenery, logo, focus outlines and footer.
pub(super) fn controls(rgba: &[u8], [w, h]: [u32; 2], name: &str) -> Result<Value> {
    let width = w as usize;
    let left = width * 8 / 100;
    // Regular and quiet buttons share the hover fill. The primary button becomes lighter.
    let colors = [
        [226, 183, 114],
        [35, 46, 48],
        [20, 28, 29],
        [49, 65, 63],
        [241, 240, 233],
    ];
    let mut bands = [const { Vec::new() }; 5];
    let mut runs = [(0, 0); 5];
    for (y, row) in rgba.chunks_exact(width * 4).enumerate() {
        let pixels = row[left * 4..width * 45 / 100 * 4].as_chunks::<4>().0;
        for (i, rgb) in colors.into_iter().enumerate() {
            let (length, ink) = &mut runs[i];
            let fill = pixels
                .iter()
                .filter(|p| (0..3).all(|c| p[c].abs_diff(rgb[c]) <= 1))
                .count();
            // Require pale hover fill across the button centre to exclude hollow logos.
            if fill >= 120 && (i != 4 || pixels[120..180].iter().all(|p| p[..3] == rgb)) {
                *length += 1;
                *ink += pixels[7..120]
                    .iter()
                    .filter(|p| {
                        if matches!(i, 0 | 4) {
                            p[0] < 80 && p[1] < 80
                        } else {
                            p[0] > 130 && p[1] > 130 && p[2] > 130
                        }
                    })
                    .count();
            } else {
                if *length >= 14 && *ink >= 30 {
                    bands[i].push(y - *length / 2);
                }
                (*length, *ink) = (0, 0);
            }
        }
    }
    let [primary, rows, dark, hover, light] = &bands;
    let mut buttons: Vec<_> = rows.iter().chain(dark).chain(hover).copied().collect();
    buttons.sort_unstable();
    let mut main = primary.clone();
    main.extend(light);
    let middle = h as usize / 2;
    let notes = |from: usize, to: usize, danger: bool| {
        // Sample only between buttons so a white focus border cannot impersonate body text.
        let gap = (to - from) / 3;
        rgba.chunks_exact(width * 4)
            .take(to - gap)
            .skip(from + gap)
            .flat_map(|row| row[(left + 110) * 4..(left + 340) * 4].as_chunks::<4>().0)
            .filter(|p| {
                if danger {
                    p[0] > 170 && p[0] > p[1].saturating_add(48) && p[1] > p[2]
                } else {
                    p[0] > 165 && p[1] > 165 && p[2] > 165
                }
            })
            .count()
    };
    let valid = match (name, main.as_slice(), buttons.as_slice()) {
        ("home.png" | "river.png" | "small.png", &[a], &[b, c, d]) => {
            a < middle
                && middle < b
                && b < c
                && c < d
                && (rows.contains(&b) || hover.contains(&b))
                && (rows.contains(&c) || hover.contains(&c))
                && (dark.contains(&d) || hover.contains(&d))
        }
        ("single.png", &[a], &[b, c]) => {
            // Expect long instructions and an orange permanent-death warning between the three actions.
            a + 50 < middle
                && a < b
                && b < c
                && (rows.contains(&b) || hover.contains(&b))
                && (dark.contains(&c) || hover.contains(&c))
                && notes(a, b, false) > 100
                && notes(b, c, true) > 100
        }
        ("multiplayer.png", &[connect], &[a, b, c, back]) => {
            middle < connect
                && a < b
                && b < c
                && c < connect
                && connect < back
                && [a, b, c].iter().all(|y| dark.contains(y))
                && (dark.contains(&back) || hover.contains(&back))
        }
        ("settings.png", [], _) => {
            rows.len() + hover.len() >= 7
                && rows.iter().chain(hover).all(|y| {
                    rgba.chunks_exact(width * 4)
                        .skip(y.saturating_sub(10))
                        .take(20)
                        .flat_map(|row| row[(left + 245) * 4..width / 2 * 4].as_chunks::<4>().0)
                        .filter(|p| p[0] > 185 && p[1] > 145 && p[2] < 140)
                        .count()
                        > 30
                })
        }
        _ => false,
    };
    ensure!(valid, "insufficient control bands or text {bands:?}");
    // Sample the right tank away from the sidebar and water. Its upper wall should be brighter.
    let green = |y: u32| {
        let start = y * h / 800;
        let x = 1020 * w / 1280;
        (start..start + 6)
            .flat_map(|row| (x..x + 6).map(move |col| rgba[((row * w + col) * 4 + 1) as usize]))
            .map(u32::from)
            .sum::<u32>()
            / 36
    };
    let sun = green(420);
    let shadow = green(472);
    ensure!(sun > shadow + 30, "unexpected tank shading {sun}/{shadow}");
    Ok(json!({"primary":main,"rows":rows,"dark":dark,"hover":hover,"sun":sun,"shadow":shadow}))
}

// Compare both home frames away from text. Use M5d channel differences and the stationary tower as a control.
pub(super) fn motion(a: &[u8], b: &[u8]) -> Result<Value> {
    let changed = |[x, y, right, bottom]: [usize; 4]| {
        (y..bottom)
            .flat_map(|row| (x..right).map(move |col| (row * LARGE[0] as usize + col) * 4))
            .filter(|&i| (0..3).any(|k| a[i + k].abs_diff(b[i + k]) > 3))
            .count()
    };
    let river = changed([450, 640, 650, 708]);
    let plants = changed([900, 730, 1280, 800]);
    let tower = changed([800, 0, 975, 320]);
    ensure!(
        river > 100 && plants > 100 && tower == 0,
        "unexpected motion in river {river}, plants {plants} or tower {tower}"
    );
    Ok(json!({"river":river,"plants":plants,"tower":tower}))
}
