//! Fixed orthographic comparison of terrain neighbour, contact and bevel switches.
use super::*;
use crate::{gpu::probe, Projection};
use glam::camera::rh::proj::directx;

const TILE: usize = 192;
const W: usize = 4 * TILE;
const H: usize = 3 * TILE;
const SIZE: [u32; 2] = [W as u32, H as u32];
const COLOR_BYTES: usize = W * H * 4;

fn wall(r: &Renderer, ice: bool) -> Result<Gallery> {
    // Match the R7 gallery. Local +Z faces have reversed horizontal UVs.
    let cells = [
        (GRASS, 1, 0, 0),
        (DIRT, 2 | 64, 0, 0),
        (SAND, 9 | 32, 0, 0),
        (SAND, 9, 0, 0),
        (STONE, 3 | 128, 0, 0),
        (MOSS_STONE, 15, 0, 0),
        (PINE_LEAVES, 20, 0, 0),
        (DIRT, 255, 255, 15),
        (STONE, 3, 0, 2),
        (STONE, 3, 0, 8),
        (STONE, 3, 170, 0),
        if ice {
            (ICE, 14 | 32, 255, 15)
        } else {
            (DIRT, 2, 0, 0)
        },
    ];
    let mut model = Model::default();
    ensure!(model.terrain.apply_chunk([0; 3], &[AIR; 4096]));
    for (i, &(id, _, _, _)) in cells.iter().enumerate() {
        model
            .terrain
            .set([(i % 4) as i32, 2 - (i / 4) as i32, 1], id);
    }
    let (mut solid, water, _) = terrain_surfaces(&model, [0; 3]);
    ensure!(water.vertices.is_empty());
    solid
        .faces
        .retain(|f| f.template()[0].normal == [0., 0., 1.]);
    ensure!(solid.faces.len() == 12);
    solid.tags.clear();
    for f in &mut solid.faces {
        let [x, y, _] = f.cell;
        let (id, tag, ao, bevel) = cells[(x + 4 * (2 - y)) as usize];
        ensure!(f.block == id);
        f.cell = [x - 2, y, -1];
        f.face_occlusion = ao;
        f.bevel_mask = bevel;
        solid.tags.push(tag);
    }
    let data = Geometry::Near {
        solid,
        water,
        anchors: vec![],
    };
    let buffer = Packet::upload(&data, |v| {
        Ok(r.device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("V4 material wall"),
            contents: bytemuck::cast_slice(v),
            usage: w::BufferUsages::VERTEX,
        }))
    })?
    .buffer
    .context("Empty wall")?;
    Ok(Gallery { buffer, count: 72 })
}

fn shot(
    r: &mut Renderer,
    out: &Path,
    g: &Gallery,
    name: &str,
    z: f32,
    opts: MaterialOptions,
) -> Result<Vec<u8>> {
    r.set_material_options(opts);
    let mut p = Projection::new(
        Camera {
            eye: [0., 1.5, z],
            view: View { yaw: 0., pitch: 0. },
            fov_degrees: 72.,
        },
        SIZE,
    )?;
    p.clip_from_relative = directx::orthographic(-2., 2., -1.5, 1.5, 100., 0.1);
    let raw = probe::Reader::new(r).capture(out, name, SIZE, |encoder, c, d| {
        g.draw(r, encoder, &p, c, d)
    })?;
    ensure!(
        raw[COLOR_BYTES..]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|b| f32::from_le_bytes(*b) > 0.),
        "Incomplete wall coverage"
    );
    Ok(raw)
}

struct Comparison(Vec<u8>, Vec<u8>);

impl Comparison {
    fn check(&self, label: &str, tile: usize, changed: bool) -> Result<()> {
        self.region(label, tile, changed, [2, 2, 188, 188])
    }
    fn region(
        &self,
        label: &str,
        tile: usize,
        changed: bool,
        [x, y, width, height]: [usize; 4],
    ) -> Result<()> {
        let left = tile % 4 * TILE + x;
        let top = tile / 4 * TILE + y;
        ensure!(
            left + width <= W
                && top + height <= H
                && self.0[COLOR_BYTES..] == self.1[COLOR_BYTES..]
        );
        let mut sum = 0usize;
        for row in top..top + height {
            for col in left..left + width {
                let start = (row * W + col) * 4;
                for i in start..start + 3 {
                    sum += self.0[i].abs_diff(self.1[i]) as usize;
                }
            }
        }
        let difference = sum as f64 / (width * height * 255) as f64;
        eprintln!("{label} RGB difference {difference:.8}");
        ensure!(
            if changed {
                difference > 0.001
            } else {
                difference < 0.0001
            },
            "Unexpected material difference at {label}"
        );
        Ok(())
    }
}

#[test]
#[ignore = "Requires exclusive Vulkan and EXA_M10M_DIR"]
fn tagged_wall() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M10M_DIR", "surface")?;
    ensure!(r.install_materials(&Maps::load()?)?);
    let tiles = wall(&r, false)?;
    let frozen = wall(&r, true)?;
    let mut pair = |g: &Gallery, label: &str, z: f32, opts: MaterialOptions| {
        let mut render = |suffix: &str, v4| {
            shot(
                &mut r,
                &out,
                g,
                &format!("{label}-{suffix}"),
                z,
                MaterialOptions { v4, ..opts },
            )
        };
        let old = render("v3", false)?;
        let new = render("v4", true)?;
        if label == "full" {
            ensure!(
                old == render("restored", false)?,
                "V3 did not restore all pixels"
            );
        }
        Ok::<_, anyhow::Error>(Comparison(old, new))
    };
    let full = pair(&tiles, "full", 4., MaterialOptions::default())?;
    full.check("untagged", 7, false)?;
    full.check("organic", 11, true)?;
    let isolated = MaterialOptions {
        organic_detiling: false,
        ..Default::default()
    };
    let near = pair(&tiles, "isolated", 4., isolated)?;
    near.region("grass rim", 0, true, [4, 4, 184, 36])?;
    near.region("lower soil", 0, false, [4, 150, 184, 32])?;
    near.region("grass above", 1, true, [4, 3, 184, 15])?;
    near.check("wet sand", 2, true)?;
    near.check("dry sand", 3, false)?;
    near.check("moss neighbour", 4, true)?;
    near.check("moss stone", 5, true)?;
    near.check("needles", 6, true)?;
    near.region("exposed bevel", 8, true, [1, 8, 7, 176])?;
    near.region("internal seam", 8, false, [182, 8, 20, 176])?;
    near.check("contact", 10, true)?;
    near.check("bare soil", 11, false)?;
    pair(&frozen, "ice", 4., isolated)?.check("ice beside water", 11, false)?;
    let far = pair(&frozen, "far", 42., isolated)?;
    far.check("distant bevel", 8, false)?;
    far.check("distant contact", 10, false)?;
    let disabled = pair(
        &frozen,
        "controls",
        4.,
        MaterialOptions {
            bevel: false,
            contact_ao: false,
            ..isolated
        },
    )?;
    disabled.check("disabled bevel", 8, false)?;
    disabled.check("disabled contact", 10, false)?;
    r.faults.check()
}
