use super::*;

struct Sample {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

impl Sample {
    fn validate(&self, atlas: bool, limit: u64) -> Result<usize> {
        Batch {
            vertices: &self.vertices,
            indices: &self.indices,
        }
        .validate(atlas.then_some([1, 1]), limit)
    }
}

fn sample(count: usize) -> Sample {
    Sample {
        vertices: vec![[0.5; 10]; count * 4],
        indices: (0..count as u32)
            .flat_map(|i| [0, 2, 1, 1, 2, 3].map(|j| 4 * i + j))
            .collect(),
    }
}

#[test]
fn mesh_and_buffer_limits() {
    let batch = sample(MAX_QUADS);
    let bytes = (MAX_QUADS * 4 * size_of::<Vertex>()) as u64;
    assert_eq!(batch.validate(true, bytes).unwrap(), MAX_QUADS);
    assert!(batch.validate(true, bytes - 1).is_err());
    assert!(sample(MAX_QUADS + 1).validate(true, u64::MAX).is_err());
}

#[test]
fn invalid_geometry() {
    for (field, value) in [
        (0, f32::INFINITY),
        (3, f32::NAN),
        (4, -0.01),
        (5, 1.01),
        (6, f32::NAN),
        (9, -1.0),
    ] {
        let mut batch = sample(1);
        batch.vertices[2][field] = value;
        assert!(batch.validate(true, 1024).is_err());
    }
    let mut batch = sample(2);
    batch.indices[6] = 0;
    assert!(batch.validate(true, 1024).is_err());
    batch.indices.pop();
    assert!(batch.validate(true, 1024).is_err());
    batch.vertices.pop();
    assert!(batch.validate(true, 1024).is_err());
}

#[test]
fn missing_atlas_and_empty_frame() {
    let batch = sample(1);
    assert_eq!(batch.validate(true, 1024).unwrap(), 1);
    assert!(batch.validate(false, 1024).is_err());
    assert_eq!(sample(0).validate(false, 0).unwrap(), 0);
}

#[test]
fn winding_skips_degenerate_prefix() {
    let mut batch = sample(2);
    assert_eq!(winding(&batch.vertices, &batch.indices), None);
    batch.vertices[5][4] = 1.;
    batch.vertices[6][5] = 1.;
    assert_eq!(winding(&batch.vertices, &batch.indices), None);
    batch.vertices[5][0] = 1.;
    batch.vertices[6][1] = 1.;
    assert_eq!(winding(&batch.vertices, &batch.indices), Some(false));
    batch.indices.swap(7, 8);
    assert_eq!(winding(&batch.vertices, &batch.indices), Some(true));
}

#[test]
fn atlas_resize_patch_and_release() {
    use egui::{epaint::ImageDelta, Color32, ColorImage, TextureOptions};
    let mut delta = TexturesDelta::default();
    let image = |size| ColorImage::filled(size, Color32::WHITE);
    let patch = || ImageDelta::partial([0, 0], image([1, 1]), TextureOptions::LINEAR);
    let old = Some([2, 2]);
    delta.push(FONT, patch());
    assert_eq!(atlas_size(FONT, &delta, old), old);
    let mut data = sample(1);
    data.vertices[1][4] = 3.;
    let batch = Batch {
        vertices: &data.vertices,
        indices: &data.indices,
    };
    assert!(batch.validate(old, 1024).is_err());
    delta.push(
        FONT,
        ImageDelta::full(image([4, 4]), TextureOptions::LINEAR),
    );
    delta.push(FONT, patch());
    delta.free(FONT);
    let expanded = atlas_size(FONT, &delta, old);
    assert_eq!(expanded, Some([4, 4]));
    assert_eq!(batch.validate(expanded, 1024).unwrap(), 1);
    delta.clear();
    assert_eq!(atlas_size(FONT, &delta, None), None);
}
