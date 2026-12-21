//! Check color transfer independently of the shader using the two rendered images.
use super::*;

fn linear(byte: u8) -> f32 {
    let value = f32::from(byte) / 255.;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn factor(distance: f32, mode: Horizon) -> f32 {
    let (start, gain, curve) = match mode {
        Horizon::Layered => (52., 0.68, 0.58),
        Horizon::Standard => (320., 1., 2.),
        Horizon::Clear => return 0.,
    };
    let x = ((distance - start) / (1950. - start)).clamp(0., 1.);
    gain * (x * x * (3. - 2. * x)).powf(curve)
}

pub(super) fn verify(
    name: &str,
    clear: &[u8],
    fogged: &[u8],
    mode: Horizon,
    aerial: bool,
) -> Result<()> {
    ensure!(clear.len() == 2 * PLANE && clear.len() == fogged.len());
    ensure!(
        clear[PLANE..] == fogged[PLANE..],
        "Atmosphere changed depth at {name}"
    );
    let mut changed = 0;
    let mut preserved = 0;
    let mut checked = [0; 2];
    let mut matches = [0; 2];
    let mut sky = [0.72, 0.84, 0.92];
    if mode == Horizon::Layered {
        for (c, byte) in sky.iter_mut().zip([191, 203, 209]) {
            *c = 0.74 * *c + 0.26 * linear(byte);
        }
    }
    let focal = 400. / 36f32.to_radians().tan();
    for (i, p) in (0..PLANE).step_by(4).enumerate() {
        let depth = f32::from_le_bytes(clear[PLANE + p..PLANE + p + 4].try_into()?);
        let a = &clear[p..p + 3];
        let b = &fogged[p..p + 3];
        if depth == 0. {
            continue;
        }
        let x = (i % 1280) as f32 - 639.5;
        let y = (i / 1280) as f32 - 399.5;
        let meters = NEAR / depth * (1. + (x * x + y * y) / (focal * focal)).sqrt();
        if factor(meters + 0.01, mode) == 0. {
            ensure!(a == b, "Local color changed at {name} pixel {i}");
            preserved += 1;
        } else if a != b {
            changed += 1;
        }
        // Downward rays use the constant horizon color apart from a weak sun lobe.
        // Ignore saturated input. Transparent water can differ from the solid depth.
        if !aerial || y < 0. || a.contains(&255) {
            continue;
        }
        let band = if (600.0..1200.0).contains(&meters) {
            0
        } else if meters >= 1950. {
            1
        } else {
            continue;
        };
        checked[band] += 1;
        let amount = factor(meters, mode);
        if (0..3).all(|j| {
            let expected = linear(a[j]) * (1. - amount) + sky[j] * amount;
            (linear(b[j]) - expected).abs() < 0.016
        }) {
            matches[band] += 1;
        }
    }
    eprintln!(
        "Haze {name} preserved {preserved} changed {changed} matched {matches:?} / {checked:?}"
    );
    ensure!(changed > 100, "No measurable haze for {name}");
    if aerial {
        for i in 0..2 {
            ensure!(
                checked[i] > 100 && matches[i] * 10 >= checked[i] * 9,
                "Unexpected haze at {name} band {i}"
            );
        }
    } else {
        ensure!(preserved > 100, "Missing clear foreground at {name}");
    }
    Ok(())
}

#[test]
fn radial_reference_preserves_the_foreground_and_caps_at_the_horizon() {
    for (mode, clear, cap) in [(Horizon::Standard, 320., 1.), (Horizon::Layered, 52., 0.68)] {
        assert_eq!(factor(clear, mode), 0.);
        let middle = factor(1000., mode);
        assert!(middle > 0. && middle < cap);
        assert_eq!(factor(1950., mode), cap);
        assert_eq!(factor(4096., mode), cap);
    }
    assert!(factor(1000., Horizon::Layered) > factor(1000., Horizon::Standard));
    assert_eq!(factor(4096., Horizon::Clear), 0.);
}

#[test]
fn reject_translated_depth_and_one_modified_foreground_pixel() {
    let mut clear = vec![0; 2 * PLANE];
    clear[PLANE..PLANE + 4].copy_from_slice(&(NEAR / 10.).to_le_bytes());
    let mut bad = clear.clone();
    bad[PLANE] = bad[PLANE].wrapping_add(1);
    let check = |bad: &[u8]| {
        verify("negative", &clear, bad, Horizon::Layered, false)
            .unwrap_err()
            .to_string()
    };
    assert!(check(&bad).contains("changed depth"));
    bad.copy_from_slice(&clear);
    bad[1] = 1;
    assert!(check(&bad).contains("Local color changed"));
}
