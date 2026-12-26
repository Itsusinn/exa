//! The camera axes follow the same projection as the rest of the world.
use super::Label;

// Eight dark copies form a narrow outline without sampling adjacent atlas glyphs.
// Draw the face last. All nine copies use the same read-only depth.
const R: f32 = 0.0075;
const D: f32 = R * std::f32::consts::FRAC_1_SQRT_2;
pub(super) const LAYERS: [[f32; 2]; 9] = [
    [R, 0.],
    [-R, 0.],
    [0., R],
    [0., -R],
    [D, D],
    [D, -D],
    [-D, D],
    [-D, -D],
    [0., 0.],
];

pub(super) fn captions(
    matrix: [[f32; 4]; 4],
    bags: impl IntoIterator<Item = [f32; 3]>,
) -> impl Iterator<Item = Label<'static>> {
    let axis = |row: usize| {
        let v: [f32; 3] = std::array::from_fn(|i| matrix[i][row]);
        let length = v.iter().map(|n| n * n).sum::<f32>().sqrt();
        v.map(|n| n / length)
    };
    let basis = [axis(0), axis(1), axis(3).map(|n| -n)];
    bags.into_iter().take(32).filter_map(move |[x, y, z]| {
        let center = [x, y + 0.62, z];
        (center.iter().map(|n| n * n).sum::<f32>() <= 49.).then_some(Label {
            center,
            basis,
            height: 0.084,
            max_width: 0.48,
            color: [0.7913, 0.7758, 0.7084, 1.],
            text: "公共遗物包",
        })
    })
}
