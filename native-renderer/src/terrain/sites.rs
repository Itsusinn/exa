//! Shared R7 inspection poses from the seed 12345 ecology and settlement fixtures.
pub(crate) const BIOMES: [(&str, [f32; 3]); 8] = [
    ("grassland", [-191.5, 54., 16.5]),
    ("forest", [-191.5, 53., 0.5]),
    ("taiga", [0.5, 64., 192.5]),
    ("desert", [192.5, 88., 16.5]),
    ("wetland", [-127.5, 43., 192.5]),
    ("snow", [192.5, 91., 0.5]),
    ("ice", [-383.5, 42., -591.5]),
    ("cave", [328.5, 14., 327.5]),
];

type Settlement = (&'static str, [f32; 3], [i32; 3], f32);

pub(crate) const SETTLEMENTS: [Settlement; 4] = [
    ("east keep", [66., 57., -520.], [40, 28, -552], -0.68),
    ("west keep", [-344., 62., 174.], [-376, 33, 200], 4.032_389),
    (
        "east village",
        [904., 64., -1422.],
        [936, 35, -1448],
        0.890_796_36,
    ),
    (
        "west village",
        [-562., 66., 936.],
        [-536, 37, 968],
        2.461_592_7,
    ),
];
