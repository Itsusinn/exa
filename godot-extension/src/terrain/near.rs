//! See client/src/presentation/near/scheduler.rs for scheduling, snapshots, invalidation and tests.
//! Expand valid solid faces to Godot vertices in the background. The main thread owns uploads.
use super::{write_terrain, Solid};
use exa_client::presentation::near::SolidFaces;
use godot::prelude::*;

pub(crate) type Near = exa_client::presentation::near::Near<Solid>;

impl From<SolidFaces> for Solid {
    fn from(SolidFaces { faces, tags }: SolidFaces) -> Self {
        let count = faces.len();
        let mut out = Self {
            vertices: vec![[Vector3::ZERO; 6]; count],
            normals: vec![[Vector3::ZERO; 6]; count],
            colors: vec![[Color::from_rgba(0., 0., 0., 0.); 6]; count],
            uv: vec![[Vector2::ZERO; 6]; count],
            patterns: vec![[Vector2::ZERO; 6]; count],
        };
        write_terrain(
            &faces,
            &tags,
            &mut out.vertices,
            &mut out.normals,
            &mut out.colors,
            &mut out.uv,
            &mut out.patterns,
        );
        out
    }
}
