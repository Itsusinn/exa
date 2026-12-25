//! CPU-side checks for the common B2 selection. No window or game runtime.
// The binary owns the raster's unit tests (they also exercise its probe matcher).
// CPU comparison examples link the same raster without the GPU binary.
#[cfg(all(feature = "compare", not(test)))]
pub mod reference;

use anyhow::{ensure, Result};
use exa_render_scene::{Coverage, Key, Level};
use glam::{Mat4, Vec3};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TerrainLayout {
    #[default]
    Split,
    Packed,
}

impl TerrainLayout {
    pub const FLAG: &'static str = "--packed-terrain";

    pub fn options(args: &[String]) -> (Self, &[String]) {
        match args {
            [flag, rest @ ..] if flag == Self::FLAG => (Self::Packed, rest),
            _ => (Self::Split, args),
        }
    }
}

pub fn camera(
    eye: [f32; 3],
    yaw: f32,
    pitch: f32,
    fov: f32,
    [near, far]: [f32; 2],
    [w, h]: [u32; 2],
) -> Mat4 {
    // Inverse of Godot's Y(-yaw) * X(pitch), then finite reverse Z in [0,1].
    let view = Mat4::from_rotation_x(-pitch)
        * Mat4::from_rotation_y(yaw)
        * Mat4::from_translation(-Vec3::from_array(eye));
    glam::camera::rh::proj::directx::perspective(fov.to_radians(), w as f32 / h as f32, far, near)
        * view
}

#[derive(Default)]
pub struct Samples {
    flight: Option<[i32; 2]>,
    roots: Option<usize>,
}

impl Samples {
    pub fn observe(&mut self, name: &str, center: [i32; 2], last: bool, roots: usize) -> bool {
        let partial =
            name.starts_with("forest") && (1..81).contains(&roots) && self.roots != Some(roots);
        self.roots = Some(roots);
        partial || last && (name != "flight" || self.flight.replace(center) != Some(center))
    }
}

#[derive(Default)]
pub struct Cut {
    sections: HashMap<[i32; 2], u8>,
    tiles: HashSet<(i32, i32, i32)>,
    edits: Vec<EditSection>,
}

#[derive(Serialize, Debug)]
pub struct EditSection {
    x: i32,
    id: usize,
    triangles: usize,
}

#[derive(Serialize, Debug, Default)]
pub struct CoverageReport {
    pub near_sections: usize,
    pub columns: usize,
    pub guard: usize,
    pub roots: usize,
    pub edit_sections: Vec<EditSection>,
}

fn within([x, z]: [i32; 2], center: [i32; 2], radius: i32) -> bool {
    (x - center[0]).abs().max((z - center[1]).abs()) <= radius
}

impl Cut {
    /// Coordinates below use 16 m columns. A receipt for an empty mesh counts too.
    pub fn add(&mut self, id: usize, key: &Key, triangles: usize) -> Result<()> {
        match *key {
            Key::Near {
                origin: [x, y, z], ..
            } => {
                ensure!((0..128).contains(&y) && y % 16 == 0);
                let mask = self.sections.entry([x / 16, z / 16]).or_default();
                let bit = 1 << (y / 16);
                ensure!(*mask & bit == 0, "duplicate section {id}");
                *mask |= bit;
                if y == 96 && z == 0 && matches!(x, 0 | 16) {
                    self.edits.push(EditSection { x, id, triangles });
                }
            }
            Key::Far {
                origin: [x, z],
                stride,
                ..
            } => {
                ensure!(stride.is_power_of_two() && stride <= 32);
                ensure!(
                    self.tiles.insert((x / 16, z / 16, stride.into())),
                    "duplicate tile {id}"
                );
            }
            Key::Gallery { .. } => {}
        }
        Ok(())
    }

    pub fn measure(mut self, center: [i32; 2]) -> Result<CoverageReport> {
        let mut near_sections = 0;
        for (&[x, z], &mask) in &self.sections {
            ensure!(
                within([x, z], center, 3) && !self.tiles.contains(&(x, z, 1)),
                "near tile conflict"
            );
            near_sections += mask.count_ones() as usize;
            if mask == u8::MAX {
                self.tiles.insert((x, z, 1));
            }
        }
        let mut by_root = HashMap::<_, usize>::new();
        let mut guard = 0;
        for &(x, z, s) in &self.tiles {
            let mut parent = s * 2;
            while parent <= 32 {
                ensure!(
                    !self.tiles.contains(&(
                        x.div_euclid(parent) * parent,
                        z.div_euclid(parent) * parent,
                        parent
                    )),
                    "overlapping LOD"
                );
                parent *= 2;
            }
            let root = [x >> 5, z >> 5];
            ensure!(within(root, center.map(|v| v >> 5), 4), "outside root grid");
            guard += usize::from(s == 1 && within([x, z], center, 4));
            *by_root.entry(root).or_default() += (s * s) as usize;
        }
        // B3 collects edit diagnostics in resident insertion order. B2 IDs increase
        // on every upload, including replacements whose spatial order differs.
        self.edits.sort_unstable_by_key(|entry| entry.id);
        Ok(CoverageReport {
            near_sections,
            columns: by_root.values().sum(),
            guard,
            roots: by_root.values().filter(|&&area| area == 1024).count(),
            edit_sections: self.edits,
        })
    }
}

impl CoverageReport {
    pub fn check(&self, plan: &Coverage, gate: Option<Level>, far_resources: usize) -> Result<()> {
        ensure!(
            self.columns == plan.covered_columns
                && self.roots == plan.roots_covered
                && self.guard >= plan.guard_current
                && far_resources == plan.nodes,
            "coverage mismatch"
        );
        if let Some(level) = gate {
            ensure!(
                self.near_sections == 392
                    && plan.near_current == 392
                    && plan.level >= gate
                    && plan.staged == 0
                    && plan.outdated == 0,
                "near gate"
            );
            if level >= Level::Guard {
                ensure!(self.guard == 81, "guard gate");
            }
            if level == Level::Full {
                ensure!(
                    self.roots == 81
                        && plan.uploaded == plan.wanted
                        && plan.received == plan.wanted
                        && far_resources >= plan.wanted,
                    "forest gate"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_and_clip_planes() {
        let project = camera([0.; 3], 0., 0., 72., [0.05, 2048.], [1280, 800]);
        for (d, z) in [(0.05, 1.), (2048., 0.)] {
            let y = d * 36f32.to_radians().tan();
            assert!(project
                .project_point3(Vec3::new(1.6 * y, y, -d))
                .abs_diff_eq(Vec3::new(1., 1., z), 1e-5));
        }
        let (yaw, pitch) = (0.8_f32, -0.4_f32);
        let forward = Vec3::new(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        );
        let eye = Vec3::new(2., -3., 5.);
        let p = camera(eye.to_array(), yaw, pitch, 72., [0.05, 2048.], [1280, 800])
            .project_point3(eye + forward);
        assert!(p.x.abs() + p.y.abs() < 1e-5 && p.z > 0.);
    }

    #[test]
    fn sample_transitions_only() {
        let mut samples = Samples::default();
        for (n, last, want) in [
            (0, false, false),
            (3, false, true),
            (3, false, false),
            (81, false, false),
            (81, true, true),
        ] {
            assert_eq!(samples.observe("forest", [0, 0], last, n), want);
        }
        assert!(samples.observe("flight", [0, 0], true, 81));
        assert!(!samples.observe("flight", [0, 0], true, 81));
        assert!(!samples.observe("flight", [-1, 0], false, 81));
        assert!(samples.observe("flight", [-1, 0], true, 81));
    }

    #[test]
    fn eight_distinct_empty_sections_take_one_column() -> Result<()> {
        for n in [7, 8] {
            let mut cut = Cut::default();
            for i in 0..n {
                let key = Key::Near {
                    origin: [-16, 16 * i, 0],
                    serial: i.to_string(),
                };
                cut.add(i as usize, &key, 0)?;
                assert!(cut.add(99, &key, 0).is_err());
            }
            let c = cut.measure([-1, 0])?;
            assert_eq!(c.near_sections, n as usize);
            assert_eq!(c.columns, usize::from(n == 8));
            assert_eq!(c.guard, c.columns);
        }
        Ok(())
    }

    #[test]
    fn edit_report_uses_resident_order() -> Result<()> {
        let mut cut = Cut::default();
        for (id, x) in [(10, 0), (3, 16)] {
            cut.add(
                id,
                &Key::Near {
                    origin: [x, 96, 0],
                    serial: id.to_string(),
                },
                id * 2,
            )?;
        }
        let report = cut.measure([0, 0])?;
        let entries = report.edit_sections;
        assert_eq!(
            (entries[0].id, entries[0].triangles, entries[1].id),
            (3, 6, 10)
        );
        Ok(())
    }

    #[test]
    fn full_gate_needs_residents_and_actual_guard() -> Result<()> {
        let mut report = CoverageReport {
            near_sections: 392,
            columns: 82944,
            roots: 81,
            guard: 80,
            ..Default::default()
        };
        let plan = Coverage {
            near_current: 392,
            covered_columns: 82944,
            roots_covered: 81,
            nodes: 581,
            wanted: 581,
            uploaded: 581,
            received: 581,
            level: Some(Level::Full),
            ..Default::default()
        };
        report.check(&plan, Some(Level::Near), 581)?;
        assert!(report.check(&plan, Some(Level::Full), 581).is_err());
        report.guard = 81;
        assert!(report.check(&plan, Some(Level::Full), 580).is_err());
        report.check(&plan, Some(Level::Full), 581)
    }

    #[test]
    fn negative_parent_and_four_children() -> Result<()> {
        let mut cut = Cut::default();
        for x in [-32, -16] {
            for z in [0, 16] {
                cut.tiles.insert((x, z, 16));
            }
        }
        cut.tiles.insert((-32, 0, 32));
        assert!(cut.measure([-1, 0]).is_err());
        let mut cut = Cut::default();
        cut.tiles
            .extend([(-32, 0, 16), (-32, 16, 16), (-16, 0, 16), (-16, 16, 16)]);
        let c = cut.measure([-1, 0])?;
        assert_eq!((c.roots, c.columns), (1, 1024));
        let plan = Coverage {
            roots_covered: 1,
            covered_columns: 1024,
            nodes: 4,
            ..Default::default()
        };
        c.check(&plan, None, 4)?;
        assert!(c.check(&plan, Some(Level::Near), 4).is_err());
        Ok(())
    }
}
