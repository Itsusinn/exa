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

pub(super) fn inspect(pixels: &[u8], name: &str, owner: bool, total: u64) -> Result<()> {
    ensure!(pixels.len() == 1280 * 800 * 4);
    // Bright white wrapping, blue-grey granite, and ochre trim on the player's helmet.
    let white = |r, g, b| r > 226 && g > 226 && b > 210;
    let granite = |r: u8, g: u8, b: u8| {
        (65..=185).contains(&r)
            && (6..=24).contains(&(g.saturating_sub(r)))
            && (3..=22).contains(&(b.saturating_sub(g)))
    };
    let trim = |r, g, b| r > 190 && g > 110 && g < 200 && b < 95;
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
                    count(pixels, [451, y, 115, 24], granite) > 80,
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
    let region = if owner {
        [442, 291, 409, 279]
    } else {
        [550, 315, 184, 220]
    };
    let wrap = count(pixels, region, white);
    // The shaded bandage wrap is also blue-grey. Use the stone's own projected footprint.
    let stone = count(
        pixels,
        if owner {
            [650, 290, 186, 260]
        } else {
            [608, 435, 96, 75]
        },
        granite,
    );
    if name == "before.png" {
        ensure!(
            wrap > if owner { 750 } else { 100 },
            "Missing bandage: {wrap}"
        );
    } else {
        ensure!(wrap < 50, "Residual bandage: {wrap}");
    }
    if total == 1026 && name != "inline.png" {
        ensure!(
            stone > if owner { 7200 } else { 1900 },
            "Missing stone: {stone}"
        );
    } else {
        ensure!(stone < 60, "Residual stone: {stone}");
    }
    if !owner {
        ensure!(
            count(pixels, [320, 148, 201, 205], trim) > 550,
            "Missing remote player"
        );
    }
    Ok(())
}

#[test]
fn flat_patches_do_not_prove_a_pickup() {
    let pixels = [132, 143, 151, 255].repeat(1280 * 800);
    for role in [true, false] {
        for name in ["before.png", "inline.png"] {
            assert!(inspect(&pixels, name, role, 1026).is_err());
        }
    }
}
