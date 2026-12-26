//! Cross-check the depth attachment against known voxels at the R7 survey poses.
use super::*;
use crate::{
    terrain::sites::{BIOMES, SETTLEMENTS},
    NEAR,
};
use exa_client_runtime::input::View;
use exa_protocol::{block_parts, column_at, AIR, WATER};
use glam::Vec3;

const WIDTH: usize = 1280;
const HEIGHT: usize = 800;

// Walk only known cells. Water does not write depth and furniture has sub-cell geometry.
// Skip grazing edges where pixel coverage depends on rasterization precision.
fn hit(eye: Vec3, ray: Vec3, cell: impl Fn([i32; 3]) -> Option<u8>) -> Option<f32> {
    let mut pos = eye.floor().as_ivec3();
    let step = ray.signum().as_ivec3();
    let delta = ray.abs().recip();
    let boundary = pos + step.max(glam::IVec3::ZERO);
    let mut next = Vec3::select(
        ray.cmpeq(Vec3::ZERO),
        Vec3::splat(f32::INFINITY),
        (boundary.as_vec3() - eye).abs() * delta,
    );
    if cell(pos.to_array())? != AIR {
        return None;
    }
    for _ in 0..256 {
        let axis = next.min_position();
        let distance = next[axis];
        pos[axis] += step[axis];
        next[axis] += delta[axis];
        let id = cell(pos.to_array())?;
        if matches!(id, AIR | WATER) {
            continue;
        }
        if block_parts(id).is_some() || distance < NEAR || next.min_element() - distance < 0.003 {
            return None;
        }
        return Some(NEAR / distance);
    }
    None
}

#[test]
fn depth_reference_skips_water_and_stops_at_unknown_negative_cells() {
    use exa_protocol::STONE;
    let eye = Vec3::new(-15.5, 7., 0.);
    let ray = Vec3::new(-1., 0., -0.);
    let water = |[x, _, _]: [i32; 3]| match x {
        -16 => Some(AIR),
        -17 => Some(WATER),
        _ => Some(STONE),
    };
    assert_eq!(hit(eye, ray, water), Some(NEAR / 1.5));
    assert_eq!(
        hit(eye, ray, |p| if p[0] == -17 { None } else { water(p) }),
        None
    );
    assert_eq!(hit(eye, ray, |_| Some(STONE)), None);
    assert_eq!(hit(eye, ray, |_| Some(AIR)), None);
}

pub(super) fn check_depth(bytes: &[u8], camera: Camera, game: &Controller) -> Result<usize> {
    let grid = &game.frame().world.terrain;
    let (color, depth) = bytes.split_at(WIDTH * HEIGHT * 4);
    let (depths, tail) = depth.as_chunks::<4>();
    ensure!(tail.is_empty() && depths.len() == WIDTH * HEIGHT);
    ensure!(depths
        .iter()
        .all(|&d| (0.0..=1.).contains(&f32::from_le_bytes(d))));
    let (sy, cy) = camera.view.yaw.sin_cos();
    let (sp, cp) = camera.view.pitch.sin_cos();
    let forward = Vec3::new(sy * cp, sp, -cy * cp);
    let right = Vec3::new(cy, 0., sy);
    let up = right.cross(forward);
    let focal = HEIGHT as f32 * 0.5 / (camera.fov_degrees.to_radians() * 0.5).tan();
    let mut checked = 0;
    let mut colors = std::collections::BTreeSet::new();
    for y in (10..HEIGHT).step_by(20) {
        for x in (10..WIDTH).step_by(20) {
            let u = (x as f32 + 0.5 - WIDTH as f32 * 0.5) / focal;
            let v = (HEIGHT as f32 * 0.5 - y as f32 - 0.5) / focal;
            let ray = forward + u * right + v * up;
            let Some(expected) = hit(camera.eye.into(), ray, |p| {
                let origin = p.map(|a| a.div_euclid(16) * 16);
                grid.blocks.contains_key(&origin).then(|| grid.get(p))
            }) else {
                continue;
            };
            let i = x + y * WIDTH;
            let actual = f32::from_le_bytes(depths[i]);
            ensure!(
                actual > 0. && (actual - expected).abs() < 0.000002,
                "Unexpected depth at ({x},{y}): {actual}, expected {expected}"
            );
            colors.insert(&color[4 * i..4 * i + 3]);
            checked += 1;
        }
    }
    ensure!(
        checked >= 200 && colors.len() >= 16,
        "Only {checked} terrain samples, {} colors",
        colors.len()
    );
    Ok(checked)
}

impl Trial {
    fn site(&mut self, name: &str, pos: [f32; 3], view: View, hold: usize) -> Result<Camera> {
        if hold > 0 {
            thread::sleep(Duration::from_millis(620));
            let [x, y, z] = pos;
            self.command(&format!("/tp {x} {y} {z}"))?;
        }
        let settled = |g: &Controller, r: &Report| {
            let w = g.frame().world;
            at(w.authoritative_body().position, pos)
                && w.distant.center == column_at(pos)
                && w.terrain.blocks.len() == 392
                && r.near_current == 392
                && r.fallback_sections == 0
        };
        self.wait(name, 60, settled)?;
        for _ in 0..hold {
            thread::sleep(Duration::from_millis(8));
            self.step(name, 0.)?.context("Missing site report")?;
            let w = self.game.frame().world;
            ensure!(at(w.authoritative_body().position, pos) && w.terrain.blocks.len() == 392);
        }
        // Fine neighbors can invalidate boundary meshes after the first complete near upload.
        self.wait(&format!("{name}-guard"), 60, |g, r| {
            settled(g, r) && guard(r)
        })?;
        let mut cam = self.game.camera().context("Missing site camera")?;
        ensure!(at(cam.eye, [pos[0], pos[1] + 1.58, pos[2]]));
        cam.view = view;
        let bytes = self.photo(name, cam)?;
        let checked =
            check_depth(&bytes, cam, &self.game).with_context(|| format!("Site {name}"))?;
        eprintln!("Site {name}: verified {checked} opaque samples");
        Ok(cam)
    }

    fn survey(&mut self, start: &Startup) -> Result<()> {
        self.login()?;
        let id = std::fs::read(self.out.join("client.uuid"))?;
        let source = self
            .game
            .frame()
            .frontier_source
            .context("Missing session")?;
        let spawn = self.game.frame().world.authoritative_body().position;
        ensure!(
            at(spawn, [35.5, 25.002, 28.5]),
            "Unexpected spawn {spawn:?}"
        );
        self.site(
            "ground",
            spawn,
            View {
                yaw: 2.4,
                pitch: -0.2,
            },
            0,
        )?;
        self.command("/fly on")?;
        self.wait("flight", 10, |g, _| g.frame().world.flying)?;
        self.site(
            "overview",
            [spawn[0] + 12., spawn[1] + 25., spawn[2] + 24.],
            View {
                yaw: -0.46,
                pitch: -0.7,
            },
            40,
        )?;
        for (name, pos, _, yaw) in SETTLEMENTS {
            let cam = self.site(&name.replace(' ', "-"), pos, View { yaw, pitch: -0.58 }, 90)?;
            if name == "east keep" {
                self.wait("keep-full", 160, |_, r| r.level == Some(Coverage::Full))?;
                let full = self.pair("keep-full", cam, false)?;
                let checked = check_depth(&full, cam, &self.game)?;
                eprintln!("Site keep-full: verified {checked} opaque samples");
            }
        }
        let cave = View {
            yaw: 0.4,
            pitch: -0.15,
        };
        for (name, pos) in BIOMES {
            let view = if name == "cave" {
                cave
            } else {
                View {
                    yaw: 0.4,
                    pitch: -0.6,
                }
            };
            self.site(name, pos, view, 75)?;
        }
        self.stop(false)?;
        let _ = self.game.start(start, settings::Mode::Sandbox)?;
        self.site("reopened-cave", BIOMES[7].1, cave, 0)?;
        let f = self.game.frame();
        ensure!(
            f.frontier_source.is_some_and(|s| s != source)
                && !f.world.flying
                && f.world.authoritative_body().grounded
                && std::fs::read(self.out.join("client.uuid"))? == id
        );
        Ok(())
    }
}

#[test]
#[ignore = "Requires a fresh EXA_SITE_DIR, exclusive loopback and named Vulkan hardware"]
fn survey_views() -> Result<()> {
    run_sandbox(probe::open_images("EXA_SITE_DIR", "survey")?, Trial::survey)
}
