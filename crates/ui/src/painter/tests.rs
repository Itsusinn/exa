use super::{geometry::Geometry, textures::validate};
use egui::epaint::{ImageDelta, Primitive};
use egui::{
    pos2, ClippedPrimitive, Color32, ColorImage, Mesh, PaintCallback, Rect, TextureId,
    TextureOptions, TexturesDelta,
};
use std::sync::Arc;

fn quad(clip_rect: Rect) -> ClippedPrimitive {
    let mut mesh = Mesh::default();
    mesh.add_colored_rect(
        Rect::from_min_max(pos2(0., 0.), pos2(40., 20.)),
        Color32::WHITE,
    );
    ClippedPrimitive {
        clip_rect,
        primitive: Primitive::Mesh(mesh),
    }
}

#[test]
fn clip_and_transform_share_the_physical_scale() {
    let mut g = Geometry::default();
    let left = quad(Rect::from_min_max(pos2(-2., 1.), pos2(11., 50.)));
    let right = quad(Rect::from_min_max(pos2(11., 1.), pos2(80., 50.)));
    g.prepare(
        vec![left, quad(Rect::NOTHING), right],
        [60, 30],
        1.5,
        1024,
        |_| true,
    )
    .unwrap();
    assert_eq!(g.draws.len(), 2);
    assert_eq!(g.draws[0].clip, [0, 2, 17, 28]);
    assert_eq!(g.draws[1].clip, [17, 2, 43, 28]);
    assert_eq!(g.vertices[0].pos, pos2(-1., 1.));
    assert_eq!(g.vertices[3].pos, pos2(1., -1.));
    assert_eq!(g.draws[1].base, 4);
    assert_eq!(g.draws[1].indices, 6..12);
    g.prepare(Vec::new(), [30, 15], 1., 1024, |_| false)
        .unwrap();
    assert!(g.draws.is_empty() && g.vertices.is_empty() && g.indices.is_empty());
}

#[test]
fn invalid_or_unsupported_draws_are_reported() {
    let mut g = Geometry::default();
    let mut fails = |item, scale, limit, available| {
        g.prepare(vec![item], [64, 32], scale, limit, |_| available)
            .is_err()
    };
    let good = quad(Rect::EVERYTHING);
    assert!(fails(good.clone(), f32::NAN, 1024, true));
    assert!(fails(good.clone(), 1., 64, true));
    assert!(fails(good.clone(), 1., 1024, false));
    let mut bad = good;
    if let Primitive::Mesh(mesh) = &mut bad.primitive {
        mesh.indices[0] = u32::MAX;
    }
    assert!(fails(bad, 1., 1024, true));
    let callback = ClippedPrimitive {
        clip_rect: Rect::EVERYTHING,
        primitive: Primitive::Callback(PaintCallback {
            rect: Rect::EVERYTHING,
            callback: Arc::new(()),
        }),
    };
    assert!(fails(callback, 1., 1024, true));
}

#[test]
fn ordered_atlas_patches_use_replacement_dimensions() {
    let id = TextureId::Managed(0);
    let patch = |pos| {
        ImageDelta::partial(
            pos,
            ColorImage::filled([2, 1], Color32::WHITE),
            TextureOptions::LINEAR,
        )
    };
    let mut d = TexturesDelta::default();
    d.push(id, patch([6, 3]));
    assert!(validate(&d, 8, |_| None).is_err());
    assert!(validate(&d, 8, |_| Some([8, 4])).is_ok());
    d.push(
        id,
        ImageDelta::full(
            ColorImage::filled([4, 4], Color32::BLACK),
            TextureOptions::NEAREST,
        ),
    );
    d.push(id, patch([2, 3]));
    d.free(id);
    assert!(validate(&d, 4, |_| None).is_ok());
    assert!(validate(&d, 3, |_| None).is_err());
    d.push(id, patch([6, 3]));
    assert!(validate(&d, 8, |_| Some([8, 4])).is_err());
    d.clear();
    d.push(id, patch([usize::MAX, 0]));
    assert!(validate(&d, 8, |_| Some([8, 4])).is_err());
    d.clear();
}

#[test]
fn malformed_image_is_rejected_before_upload() {
    let mut image = ColorImage::filled([2, 1], Color32::WHITE);
    image.pixels.pop();
    let mut d = TexturesDelta::default();
    d.push(
        TextureId::Managed(1),
        ImageDelta::full(image, TextureOptions::LINEAR),
    );
    assert!(validate(&d, 8, |_| None).is_err());
    d.clear();
}
