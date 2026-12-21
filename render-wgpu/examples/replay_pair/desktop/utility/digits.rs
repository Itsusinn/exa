//! Synthetic stroke tests require no installed font or screenshot.
use super::*;

fn draw(n: u8, offset: [usize; 2], omit: impl Fn(usize, usize) -> bool) -> Vec<u8> {
    let mut bytes = vec![0; 1280 * 800 * 4];
    for y in 0..14 {
        for x in 0..10 {
            let cap = !(2..12).contains(&y) && (1..9).contains(&x);
            let bar = n != 0 && (6..8).contains(&y) && (2..9).contains(&x);
            let left = n != 3 && x < 3 && (1..13).contains(&y);
            let right = x >= 7 && (1..13).contains(&y) && (n != 6 || y >= 6);
            if (cap || bar || left || right) && !omit(x, y) {
                let p = (offset[1] + y) * 1280 + offset[0] + x;
                bytes[p * 4..p * 4 + 4].fill(240);
            }
        }
    }
    bytes
}

#[test]
fn independent_servings_and_all_six_substitutions() -> Result<()> {
    for [x, y] in [[0, 0], [304, 137]] {
        let bounds = json!([x, y, x + 148, y + 23]);
        for n in [0, 3, 6] {
            let image = draw(n, [x + 114, y + 4], |_, _| false);
            let read = digit(&image, &bounds)?;
            for expected in [0, 3, 6] {
                assert_eq!(read == expected, n == expected);
            }
        }
    }
    Ok(())
}

#[test]
fn reject_shifted_faint_incomplete_or_ambiguous_digits() {
    let bounds = json!([0, 0, 148, 23]);
    for n in [0, 3, 6] {
        for offset in [[118, 4], [114, 7]] {
            assert!(digit(&draw(n, offset, |_, _| false), &bounds).is_err());
        }
        let mut faint = draw(n, [114, 4], |_, _| false);
        faint.iter_mut().for_each(|v| *v = (*v).min(150));
        assert!(digit(&faint, &bounds).is_err());
        let broken = draw(n, [114, 4], |x, y| x >= 7 && (9..11).contains(&y));
        assert!(digit(&broken, &bounds).is_err());
    }
    for n in [3, 6] {
        let missing = draw(n, [114, 4], |_, y| (6..8).contains(&y));
        assert!(digit(&missing, &bounds).is_err());
    }
    let mut speck = draw(0, [114, 4], |_, _| false);
    let center = (10 * 1280 + 119) * 4;
    speck[center..center + 4].fill(255);
    assert!(digit(&speck, &bounds).is_err());
}
