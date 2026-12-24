//! Compare the same camera, uniforms and resident set with only far draw calls disabled.
use super::*;
use crate::{gpu::Horizon, NEAR};

mod haze;
use exa_native_client::input::View;
use glam::Vec3;

const SIZE: [u32; 2] = [1280, 800];
const PLANE: usize = 1280 * 800 * 4;

#[derive(Debug, Default)]
struct Delta {
    color: usize,
    depth: usize,
    distant: usize,
    band: usize,
    horizon: usize,
    max_meters: f32,
}

fn difference(near: &[u8], far: &[u8], pitch: f32) -> Result<Delta> {
    ensure!(near.len() == 2 * PLANE && far.len() == near.len());
    let mut d = Delta::default();
    let focal = 400. / 36f32.to_radians().tan();
    let (sin, cos) = pitch.sin_cos();
    for (i, p) in (0..PLANE).step_by(4).enumerate() {
        let depth = |v: &[u8]| f32::from_le_bytes(v[p + PLANE..p + PLANE + 4].try_into().unwrap());
        let z = depth(far);
        let old = depth(near);
        ensure!(
            (0.0..=1.0).contains(&old) && (old..=1.0).contains(&z),
            "Opaque depth regressed at {i}"
        );
        d.color += usize::from(near[p..p + 3] != far[p..p + 3]);
        if z > old {
            d.depth += 1;
            // Infinite reverse Z gives axial distance. Account for the pixel's off-axis ray.
            let u = ((i % 1280) as f32 - 639.5) / focal;
            let v = (399.5 - (i / 1280) as f32) / focal;
            let distance = NEAR / z * (1. + u * u + v * v).sqrt();
            ensure!(distance.is_finite());
            d.max_meters = d.max_meters.max(distance);
            d.distant += usize::from(distance >= 128.);
            let horizontal = NEAR / z * u.hypot(cos - v * sin);
            d.band += usize::from(horizontal > 1536. && distance <= 2048.);
            d.horizon += usize::from(distance >= 2048.);
        }
    }
    Ok(d)
}

impl Trial {
    pub(super) fn photo(&mut self, name: &str, cam: Camera) -> Result<Vec<u8>> {
        let mut calls = 0;
        let mut waters = 0;
        let mut culled = 0;
        let mut far = 0;
        let projection = Projection::new(cam, SIZE)?;
        for s in self.renderer.terrain().surfaces() {
            let distant = matches!(s.ticket, Ticket::Far { .. });
            if distant && self.renderer.near_only {
                continue;
            }
            if !projection.intersects(s.bounds) {
                culled += 1;
                continue;
            }
            calls += usize::from(!s.solid.is_empty());
            waters += usize::from(!s.water.is_empty());
            far += usize::from(distant);
        }
        let bytes = self
            .reader
            .capture(&self.out, name, SIZE, |encoder, color, depth| {
                let draws = self.renderer.encode(encoder, color, depth, cam, SIZE)?;
                ensure!((draws.solid, draws.water, draws.culled) == (calls, waters, culled));
                ensure!(draws.photo == calls);
                Ok(())
            })?;
        writeln!(
            self.images,
            "{name},{calls},{waters},{culled},{far},{:?},{:?}",
            cam.eye, cam.view
        )?;
        Ok(bytes)
    }

    pub(super) fn compare(&mut self, name: &str, position: [f32; 3], aerial: bool) -> Result<()> {
        let mut cam = self.game.camera().context("No camera")?;
        let [x, y, z] = position;
        cam.eye = [x, y + if aerial { 110. } else { 1.58 }, z];
        let d = Vec3::new(0.35, if aerial { -0.035 } else { -0.28 }, -1.);
        cam.view = View {
            yaw: d.x.atan2(-d.z),
            pitch: d.y.atan2(d.x.hypot(d.z)),
        };
        ensure!(cam.fov_degrees == 72. && self.renderer.active_horizon() == Horizon::Layered);
        self.renderer.set_horizon(Horizon::Clear);
        let clear = self.pair(name, cam, aerial)?;
        // Clipping and cross-channel mixing prevent a unique inverse of the display transform.
        let radiance = aerial
            .then(|| self.renderer.tone.capture_linear(&self.reader))
            .transpose()?;
        self.renderer.set_horizon(Horizon::Layered);
        if name != "rejoin" {
            for (label, mode) in [
                ("layered", Horizon::Layered),
                ("standard", Horizon::Standard),
            ] {
                self.renderer.set_horizon(mode);
                let label = format!("{name}-{label}");
                let fogged = self.pair(&label, cam, aerial)?;
                haze::verify(&label, &clear, &fogged, mode, radiance.as_deref())?;
            }
            self.renderer.set_horizon(Horizon::Layered);
        }
        Ok(())
    }

    pub(super) fn pair(&mut self, name: &str, cam: Camera, aerial: bool) -> Result<Vec<u8>> {
        self.renderer.near_only = true;
        let near = self.photo(&format!("{name}-near"), cam);
        self.renderer.near_only = false;
        let near = near?;
        let full = self.photo(name, cam)?;
        let d = difference(&near, &full, cam.view.pitch)?;
        eprintln!("View {name} changes {d:?}");
        ensure!(
            d.color > 100 && d.depth > 100,
            "Missing far contribution for {name}"
        );
        if aerial {
            ensure!(
                d.band > 100 && d.horizon > 100 && d.distant > 1000,
                "Missing 2 km aerial evidence"
            );
        }
        Ok(full)
    }
}

#[test]
fn depth_requires_an_opaque_gain_and_accounts_for_oblique_rays() -> Result<()> {
    let empty = vec![0; 2 * PLANE];
    let mut far = empty.clone();
    let depth = (NEAR / 1600.).to_le_bytes();
    let center = PLANE + 4 * (400 * 1280 + 640);
    far[center..center + 4].copy_from_slice(&depth);
    far[PLANE..PLANE + 4].copy_from_slice(&depth);
    let d = difference(&empty, &far, 0.)?;
    assert_eq!(d.band, 1);
    assert_eq!(difference(&empty, &far, 1.0)?.band, 0);
    assert_eq!((d.depth, d.color, d.horizon, d.distant), (2, 0, 1, 2));
    assert!(difference(&far, &empty, 0.).is_err());
    far[PLANE..PLANE + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(difference(&empty, &far, 0.).is_err());
    Ok(())
}
