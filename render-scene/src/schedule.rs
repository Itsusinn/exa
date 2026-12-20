//! Validate B1's recorded decisions without running a second LOD selector.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

fn decimal(s: &str) -> Result<u64> {
    let v = s.parse::<u64>()?;
    ensure!(v.to_string() == s, "noncanonical u64");
    Ok(v)
}

fn tour_name(tick: usize) -> &'static str {
    match tick {
        0 => "forest-near",
        1 => "forest",
        2 => "aerial",
        3 => "takeoff",
        4..=123 => "flight",
        124 => "landing",
        125 => "mountain",
        126 => "cave",
        127 => "castle",
        128 => "gallery",
        129 => "targets",
        130 | 131 => "mine",
        132 => "reconnected",
        _ => unreachable!(),
    }
}

impl Coverage {
    fn check(&self) -> Result<()> {
        ensure!(
            self.near_total == 392
                && self.near_current <= 392
                && self.guard_total == 81
                && self.guard_current <= 81
                && self.roots_total == 81
                && self.roots_covered <= 81
                && self.columns_total == 82944
                && self.covered_columns <= 82944
                && self.covered_columns >= self.roots_covered * 1024
                && self.wanted == 581
                && self.received <= 581
                && self.uploaded <= 581
                && self.uploaded <= self.nodes
                && self.outdated <= self.received
                && self.nodes <= 1536
                && self.vertices <= 1536 * 24576
                && self.fallback_sections <= 96
                && self.fallback_vertices <= 300000
                && self.staged <= 973
                && self.expired <= 16384,
            "invalid coverage counts"
        );
        let expected = if self.near_current < 392 {
            None
        } else if self.guard_current < 81 {
            Some(Level::Near)
        } else if self.received == 581
            && self.uploaded == 581
            && self.roots_covered == 81
            && self.outdated == 0
            && self.staged == 0
            && self.fallback_sections == 0
        {
            Some(Level::Full)
        } else {
            Some(Level::Guard)
        };
        ensure!(self.level == expected, "invalid level");
        Ok(())
    }
}

#[derive(Default)]
struct State {
    live: BTreeSet<usize>,
    next: usize,
    serial: u64,
    versions: BTreeMap<([i32; 2], u8), u64>,
}
impl State {
    fn retire(&mut self, ids: &[usize]) -> Result<()> {
        for id in ids {
            ensure!(self.live.remove(id), "unknown or duplicate release {id}");
        }
        Ok(())
    }
    fn apply(&mut self, m: &Manifest, f: &Frame, b: &Batch) -> Result<()> {
        ensure!(b.upload.len() <= LIMIT);
        for &id in &b.upload {
            let r = m.resources.get(id).context("missing upload")?;
            ensure!(
                id == self.next && self.live.insert(id),
                "duplicate or unordered upload"
            );
            self.next += 1;
            ensure!(
                r.session == f.session && r.network_epoch == f.network_epoch,
                "stale upload"
            );
            match &r.key {
                Key::Near { serial, .. } => {
                    let n = decimal(serial)?;
                    ensure!(n > self.serial, "stale near serial");
                    self.serial = n;
                }
                Key::Far {
                    origin,
                    stride,
                    mesh_revision,
                    ..
                } => {
                    let n = decimal(mesh_revision)?;
                    if let Some(old) = self.versions.insert((*origin, *stride), n) {
                        ensure!(n >= old, "stale distant mesh")
                    }
                }
                Key::Gallery { .. } => ensure!(f.tick == 128),
            }
        }
        ensure!(
            b.upload.iter().all(|id| !b.release.contains(id)),
            "release during upload"
        );
        self.retire(&b.release)?;
        let mut far = 0;
        let mut vertices = 0;
        let mut gallery = 0;
        for &id in &self.live {
            let r = &m.resources[id];
            ensure!(r.session == f.session, "previous session retained");
            match r.key {
                Key::Far { .. } => {
                    far += 1;
                    vertices += m.triangles(id).context("bad geometry")? * 3;
                }
                Key::Gallery { .. } => gallery += 1,
                Key::Near { .. } => {}
            }
        }
        let visible = b.visible.iter().copied().collect::<BTreeSet<_>>();
        let fallback = b.fallback.iter().copied().collect::<BTreeSet<_>>();
        ensure!(
            visible.len() == b.visible.len() && visible.is_subset(&self.live),
            "duplicate or missing visible ID"
        );
        ensure!(
            fallback.len() == b.fallback.len()
                && fallback.is_subset(&visible)
                && fallback
                    .iter()
                    .all(|&i| matches!(m.resources[i].key, Key::Near { .. })
                        && !m.resources[i].surfaces.is_empty()),
            "bad fallback"
        );
        ensure!(
            gallery == 0
                || (f.tick == 128
                    && gallery == 6
                    && visible
                        .iter()
                        .filter(|&&id| matches!(m.resources[id].key, Key::Gallery { .. }))
                        .count()
                        == 6)
        );
        let c = &b.coverage;
        c.check()?;
        ensure!(
            c.nodes == far
                && c.vertices == vertices
                && c.fallback_sections == fallback.len()
                && c.fallback_vertices == m.count(&b.fallback, false)? * 3,
            "resident count mismatch"
        );
        ensure!(
            b.upload_triangles == m.count(&b.upload, false)?
                && b.visible_triangles == m.count(&b.visible, true)?,
            "triangle count mismatch"
        );
        Ok(())
    }
}
impl Manifest {
    fn references(&self) -> Result<()> {
        ensure!(self.resources.len() <= 16384 && self.surfaces.len() <= 32768);
        let mut used = BTreeSet::new();
        let mut gallery_ids = Vec::new();
        for (id, r) in self.resources.iter().enumerate() {
            let gallery = matches!(r.key, Key::Gallery { .. });
            ensure!(r.surfaces.len() <= if gallery { 16 } else { 2 });
            for &sid in &r.surfaces {
                let s = self.surfaces.get(sid).context("invalid surface")?;
                ensure!(
                    gallery == matches!(s.material, Material::Industrial { .. }),
                    "wrong material"
                );
                used.insert(sid);
            }
            match &r.key {
                Key::Near { origin, .. } => ensure!(
                    origin
                        .iter()
                        .all(|v| (-32768..32768).contains(v) && v % 16 == 0)
                        && (0..128).contains(&origin[1])
                ),
                Key::Far {
                    origin,
                    stride,
                    effective_stride,
                    revision,
                    ..
                } => {
                    ensure!(
                        [1, 2, 4, 8, 16, 32].contains(stride)
                            && origin.iter().all(|v| (-32768..32768).contains(v)
                                && v % (16 * i32::from(*stride)) == 0)
                    );
                    let step = u16::from(*stride);
                    ensure!(
                        effective_stride.is_power_of_two()
                            && (step..=step * 16).contains(effective_stride)
                    );
                    decimal(revision)?;
                    ensure!(self.count(&[id], false)? * 3 <= if step == 1 { 24576 } else { 4096 });
                }
                Key::Gallery {
                    device,
                    translations,
                } => {
                    let col = gallery_ids.len();
                    ensure!([0, 4, 5, 9, 10, 2].get(col) == Some(device) && !r.surfaces.is_empty());
                    for (row, t) in translations.iter().enumerate() {
                        ensure!(
                            *t == [
                                56. + col as f32 * 3.,
                                109. + row as f32 * 1.5,
                                24.5 - row as f32 * 4.
                            ],
                            "gallery layout"
                        );
                    }
                    gallery_ids.push(id);
                }
            }
        }
        ensure!(
            used.len() == self.surfaces.len()
                && gallery_ids.len() == 6
                && self.count(&gallery_ids, true)? == 129280
        );
        Ok(())
    }
    pub(super) fn schedule(&self) -> Result<()> {
        self.references()?;
        ensure!(self.frames.len() == 133);
        let mut state = State::default();
        let mut epoch = 1;
        let mut previous = self.frames[0].center;
        let start = decimal(&self.frames[0].authority_tick)?;
        let mut previous_authority = start;
        let mut partial = false;
        for (tick, f) in self.frames.iter().enumerate() {
            if tick == 132 {
                state.versions.clear();
                state.serial = 0;
                epoch = 1;
            } else if previous != f.center {
                epoch += 1;
            }
            previous = f.center;
            ensure!(
                f.tick as usize == tick
                    && f.name == tour_name(tick)
                    && f.logical_ms == f.tick * 1000 / 30
                    && f.fov_y_deg == 72.
                    && f.cut == !(4..124).contains(&tick)
                    && f.center.iter().all(|v| (-2048..2048).contains(v))
                    && f.eye.iter().all(|v| v.abs() <= 32768.)
                    && f.yaw.abs() <= std::f32::consts::TAU
                    && f.pitch.abs() <= 1.45
            );
            ensure!(
                f.session == if tick == 132 { 2 } else { 1 }
                    && f.replay_epoch == epoch
                    && f.network_epoch == if tick == 132 { 1 } else { epoch + 1 },
                "epoch mismatch"
            );
            let authority = decimal(&f.authority_tick)?;
            ensure!(
                decimal(&f.sim_tick)?
                    == start
                        .checked_add(tick as u64)
                        .context("replay clock overflow")?
                    && f.clock_tick == f.sim_tick
                    && authority >= previous_authority
                    && authority >= decimal(&f.clock_sync)?,
                "invalid clock at {tick}"
            );
            previous_authority = authority;
            decimal(&f.terrain_revision)?;
            let gate = match tick {
                1 | 2 => Some(Level::Full),
                0 | 124..=132 => Some(Level::Near),
                _ => None,
            };
            ensure!(
                f.gate == gate && (1..=64).contains(&f.batches.len()),
                "missing batch or gate"
            );
            let edit = match tick {
                130 | 131 => Some(Edit {
                    voxel: [if tick == 130 { 15 } else { 16 }, 108, 8],
                    before: 7,
                    after: 0,
                }),
                _ => None,
            };
            ensure!(f.edit == edit);
            let mut remaining = f.batches.iter().map(|b| b.upload.len()).sum::<usize>();
            if tick == 128 {
                let gallery = &f.batches.last().unwrap().upload;
                ensure!(
                    gallery.len() == 6
                        && gallery.iter().all(|&id| self
                            .resources
                            .get(id)
                            .is_some_and(|r| matches!(r.key, Key::Gallery { .. })))
                );
                remaining = remaining.checked_sub(6).context("gallery missing")?;
            }
            for (i, b) in f.batches.iter().enumerate() {
                state
                    .apply(self, f, b)
                    .with_context(|| format!("batch {tick}.{i}"))?;
                if tick != 128 || i + 1 != f.batches.len() {
                    remaining = remaining
                        .checked_sub(b.upload.len())
                        .context("upload underflow")?;
                }
                ensure!(b.coverage.staged == remaining);
                if tick <= 1 && (1..81).contains(&b.coverage.roots_covered) {
                    partial = true;
                }
            }
            let last = &f.batches.last().unwrap().coverage;
            ensure!(
                last.level >= gate && last.staged == 0 && last.outdated == 0,
                "unmet gate {tick}"
            );
        }
        state.retire(&self.close)?;
        ensure!(
            partial && state.next == self.resources.len() && state.live.is_empty(),
            "incomplete plan or leaked resources"
        );
        for (tick, x) in [(130, 0), (131, 16)] {
            let section = |index: usize| {
                self.frames[index]
                    .batches
                    .last()
                    .unwrap()
                    .visible
                    .iter()
                    .map(|&id| &self.resources[id])
                    .find(|r| matches!(r.key,Key::Near{origin,..} if origin==[x,96,0]))
                    .context("edit section not visible")
            };
            ensure!(
                section(tick - 1)?.surfaces != section(tick)?.surfaces,
                "unchanged edit"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_results_require_receipts_and_retirement() -> Result<()> {
        let mut m = crate::tests::empty();
        for serial in ["1", "2"] {
            m.resources.push(Resource {
                session: 1,
                network_epoch: 2,
                key: Key::Near {
                    origin: [0, 0, 0],
                    serial: serial.into(),
                },
                surfaces: vec![],
            });
        }
        let f = Frame {
            tick: 0,
            logical_ms: 0,
            sim_tick: "111".into(),
            clock_tick: "111".into(),
            authority_tick: "111".into(),
            clock_sync: "111".into(),
            terrain_revision: "0".into(),
            name: "forest-near".into(),
            eye: [0.; 3],
            yaw: 0.,
            pitch: 0.,
            fov_y_deg: 72.,
            cut: true,
            center: [0; 2],
            session: 1,
            replay_epoch: 1,
            network_epoch: 2,
            gate: Some(Level::Near),
            edit: None,
            batches: Vec::new(),
        };
        let mut b = Batch {
            upload: vec![0, 1],
            visible: vec![1],
            fallback: vec![],
            release: vec![],
            coverage: Coverage {
                near_total: 392,
                guard_total: 81,
                roots_total: 81,
                columns_total: 82944,
                wanted: 581,
                ..Default::default()
            },
            upload_triangles: 0,
            visible_triangles: 0,
        };
        assert!(b.accepts(&[1, 0]));
        for invalid in [&[0][..], &[1, 1], &[0, 2], &[0, 1, 1]] {
            assert!(!b.accepts(invalid));
        }
        let mut state = State::default();
        state.apply(&m, &f, &b)?;
        assert!(state.apply(&m, &f, &b).is_err());
        state.retire(&[0, 1])?;
        assert!(state.retire(&[0]).is_err());
        b.upload.clear();
        assert!(state.apply(&m, &f, &b).is_err());
        b.visible.clear();
        state.apply(&m, &f, &b)?;
        b.coverage.level = Some(Level::Full);
        assert!(state.apply(&m, &f, &b).is_err());
        m.resources[0].surfaces.push(usize::MAX);
        assert!(m.count(&[0], false).is_err());
        Ok(())
    }
    #[test]
    fn versions_are_decimal_strings() {
        assert_eq!(decimal("18446744073709551615").unwrap(), u64::MAX);
        for v in ["01", "+1", "-1", "18446744073709551616"] {
            assert!(decimal(v).is_err());
        }
    }
}
