//! Production screenshots only. Check the objects away from the HUD and the crosshair.
use super::*;

fn count(pixels: &[u8], rect: [usize; 4], accept: impl Fn(u8, u8, u8) -> bool) -> usize {
    let [x, y, w, h] = rect;
    (y..y + h)
        .map(|row| {
            let start = (row * 1280 + x) * 4;
            pixels[start..start + w * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|&&[r, g, b, _]| accept(r, g, b))
                .count()
        })
        .sum()
}

// Indoor shadows give the stone a blue cast. Sunlit faces become nearly
// neutral under the filmic curve. Exclude the white wrap and warm boards.
fn granite(r: u8, g: u8, b: u8) -> bool {
    let rg = i16::from(g) - i16::from(r);
    let gb = i16::from(b) - i16::from(g);
    ((65..=185).contains(&r) && (2..=24).contains(&rg) && (2..=22).contains(&gb) && rg + gb >= 8)
        || ((130..=220).contains(&r)
            && (-5..=10).contains(&rg)
            && (-5..=12).contains(&gb)
            && rg + gb >= -6)
}

#[test]
fn sunlit_and_shaded_faces_stay_distinct_from_floor_and_wrapping() {
    for [r, g, b] in [
        [171, 174, 175],
        [208, 209, 209],
        [120, 136, 154],
        [103, 108, 118],
        [77, 82, 90],
        [203, 201, 197],
    ] {
        assert!(granite(r, g, b));
    }
    for [r, g, b] in [
        [107, 77, 53],
        [255, 255, 245],
        [231, 234, 233],
        [60, 171, 166],
        [255, 230, 153],
    ] {
        assert!(!granite(r, g, b));
    }
}

pub(super) fn inspect(pixels: &[u8], name: &str, owner: bool, total: u64) -> Result<()> {
    ensure!(pixels.len() == 1280 * 800 * 4);
    let white = |r, g, b| r > 226 && g > 226 && b > 210;
    let trim =
        |r: u8, g: u8, b: u8| r > 150 && g > 85 && g < 213 && b < 104 && r.saturating_sub(g) > 32;
    if matches!(name, "overview.png" | "rejoin.png") {
        // Check all four elevations, leaving the right side for the remote player.
        if total == 1026 {
            if name == "rejoin.png" {
                let cave = if owner {
                    [880, 357, 14, 4]
                } else {
                    [937, 354, 16, 2]
                };
                let sky = count(pixels, cave, |r, g, b| {
                    r > 170 && g > 200 && b > 225 && b > r
                });
                ensure!(sky == 0, "Sky behind the stone wall: {sky} pixels");
            }
            let bands = if owner {
                [335, 370, 401, 430]
            } else {
                [325, 366, 399, 432]
            };
            for y in bands {
                ensure!(
                    (160..1800).contains(&count(pixels, [451, y, 115, 24], granite)),
                    "Missing granite at y={y}"
                );
            }
        } else {
            let y = if owner { 465 } else { 511 };
            ensure!(count(pixels, [120, y, 300, 50], white) > 250);
            ensure!(count(pixels, [120, 401, 300, 60], granite) > 2200);
        }
        return Ok(());
    }
    // The bandage is left of the reticle. The moving crowbar tip can
    // briefly enter the right side of the owner's view during pickup.
    let region = if owner {
        [442, 291, 185, 279]
    } else {
        [550, 315, 184, 220]
    };
    let wrap = count(pixels, region, white);
    let strap = count(pixels, region, |r, g, b| {
        g > 105 && g.saturating_sub(r) > 44 && g.abs_diff(b) < 24
    });
    // The shaded bandage wrap is also blue-grey. Use the stone's own projected footprint.
    let stone = count(
        pixels,
        if owner {
            [662, 290, 164, 260]
        } else {
            // Stay below the bandage even when its whole bottom face is in shadow.
            [608, 456, 96, 54]
        },
        granite,
    );
    if name == "before.png" {
        ensure!(
            wrap > if owner { 750 } else { 100 } && strap > 80,
            "Missing bandage: {wrap}"
        );
    } else {
        ensure!(
            wrap < 50 && strap < 40,
            "Residual bandage: {wrap}, strap: {strap}"
        );
    }
    if total == 1026 && name != "inline.png" {
        ensure!(
            if owner {
                (7201..36000).contains(&stone)
            } else {
                (1901..4800).contains(&stone)
            },
            "Missing stone: {stone}"
        );
    } else {
        ensure!(stone < 60, "Residual stone: {stone}");
    }
    if !owner {
        ensure!(
            (550..12000).contains(&count(pixels, [320, 148, 201, 205], trim)),
            "Missing remote player"
        );
    }
    Ok(())
}

#[test]
fn shaded_wrapping_and_moving_tool_do_not_count_as_drops() -> Result<()> {
    let mut pixels = [109, 76, 54, 255].repeat(1280 * 800);
    let paint = |pixels: &mut [u8], x: usize, y: usize, w: usize, h: usize, color: [u8; 4]| {
        for row in y..y + h {
            for col in x..x + w {
                let i = (row * 1280 + col) * 4;
                pixels[i..i + 4].copy_from_slice(&color);
            }
        }
    };
    paint(&mut pixels, 806, 394, 20, 16, [255, 255, 255, 255]);
    inspect(&pixels, "inline.png", true, 1026)?;
    paint(&mut pixels, 360, 180, 50, 24, [200, 138, 47, 255]);
    paint(&mut pixels, 610, 410, 30, 15, [255, 255, 245, 255]);
    paint(&mut pixels, 610, 425, 30, 6, [60, 171, 166, 255]);
    paint(&mut pixels, 610, 431, 30, 14, [154, 166, 175, 255]);
    inspect(&pixels, "before.png", false, 100_000)?;
    ensure!(inspect(&pixels, "before.png", false, 1026).is_err());
    paint(&mut pixels, 620, 456, 65, 42, [103, 108, 118, 255]);
    inspect(&pixels, "before.png", false, 1026)?;
    ensure!(inspect(&pixels, "before.png", false, 100_000).is_err());
    ensure!(inspect(&pixels, "after.png", false, 1026).is_err());
    Ok(())
}

#[test]
fn flat_patches_do_not_prove_a_pickup() {
    let pixels = [132, 143, 151, 255].repeat(1280 * 800);
    for role in [true, false] {
        for name in ["before.png", "after.png", "inline.png", "overview.png"] {
            assert!(inspect(&pixels, name, role, 1026).is_err());
        }
    }
}
