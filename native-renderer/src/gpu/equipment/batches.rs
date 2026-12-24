use super::*;
use fittings::Group;
use std::collections::BTreeSet;

mod guides;

// Separate origin and offset to subtract the camera before adding millimetre details.
pub(super) type Row = [[f32; 4]; 9];
type Owner = (u64, Option<Group>);
const GROUPS: [Group; 3] = [Group::Arrow, Group::Wire, Group::Instrument];
type Entry = (Mesh, Row);

#[derive(Default)]
pub(super) struct Batch {
    pub rows: Vec<Row>,
    owners: Vec<(Owner, usize)>,
    pub dirty: BTreeSet<usize>,
    pub buffer: Option<w::Buffer>,
}

#[derive(Default)]
pub(super) struct Layer {
    pub batches: HashMap<Mesh, Batch>,
    pub order: Vec<Mesh>,
    slots: HashMap<Owner, Vec<(Mesh, usize)>>,
}

impl Layer {
    fn remove(&mut self, owner: Owner) {
        while let Some((key, index)) = self.slots.get_mut(&owner).and_then(Vec::pop) {
            let batch = self.batches.get_mut(&key).unwrap();
            batch.rows.swap_remove(index);
            batch.owners.swap_remove(index);
            batch.dirty.remove(&batch.rows.len());
            if let Some(&(moved, slot)) = batch.owners.get(index) {
                self.slots.get_mut(&moved).unwrap()[slot].1 = index;
                batch.dirty.insert(index);
            }
        }
        self.slots.remove(&owner);
    }

    fn set(&mut self, owner: Owner, rows: &[Entry]) {
        if let Some(slots) = self.slots.get(&owner) {
            if slots.iter().map(|s| s.0).eq(rows.iter().map(|r| r.0)) {
                for (&(key, i), &(_, row)) in slots.iter().zip(rows) {
                    let batch = self.batches.get_mut(&key).unwrap();
                    if batch.rows[i] != row {
                        batch.rows[i] = row;
                        batch.dirty.insert(i);
                    }
                }
                return;
            }
            self.remove(owner);
        }
        let slots = self.slots.entry(owner).or_default();
        for &(key, row) in rows {
            let b = self.batches.entry(key).or_default();
            slots.push((key, b.rows.len()));
            b.dirty.insert(b.rows.len());
            b.owners.push((owner, slots.len() - 1));
            b.rows.push(row);
        }
    }

    fn prune(&mut self) {
        self.batches.retain(|_, b| !b.rows.is_empty());
        // Preserve alpha blend order across quality changes and draw outlines last.
        self.order.clear();
        self.order.extend(self.batches.keys().copied());
        self.order.sort_unstable_by_key(|&key| match key {
            Mesh::Part(name, index) => (0, name, index),
            Mesh::Cylinder(n) => (1, "", usize::from(n)),
            Mesh::Block => (2, "", 0),
        });
    }
}

// Keep the backing, bars and all text on the same side of the distance threshold.
// No glyphs or device facts are carried between installations.
struct Meter {
    at: Vec3,
    mount: Vec3,
    labels: Vec<Label>,
    parts: Vec<Entry>,
    visible: bool,
}

impl Meter {
    fn in_range(&self, eye: Option<Vec3>, previous: Option<bool>) -> bool {
        let Some(eye) = eye else { return true };
        let limit = match previous {
            None => 14.,
            Some(true) => 15.,
            Some(false) => 13.,
        };
        (self.at - eye + self.mount).length_squared() <= limit * limit
    }

    fn publish(&self, solid: &mut Layer, id: u64) {
        let owner = (id, Some(Group::Instrument));
        if self.visible {
            solid.set(owner, &self.parts);
        } else {
            solid.remove(owner);
        }
    }
}

#[derive(Default)]
pub(super) struct Scene {
    installed: Option<(Revision, bool)>,
    pub(super) models: HashMap<Shape, Arc<Model>>,
    active: HashMap<u64, Arc<Model>>,
    ghosts: Vec<Arc<Model>>,
    meters: HashMap<u64, Meter>,
    eye: Option<Vec3>,
    pub solid: Layer,
    pub preview: Layer,
}

fn origin(cell: [i32; 3]) -> Vec3 {
    Vec3::from_array(cell.map(|c| c as f32))
}

fn transform(at: Vec3, offset: Vec3, basis: Mat3, normal: Mat3, color: [f32; 4]) -> Row {
    [
        at.extend(0.).to_array(),
        offset.extend(0.).to_array(),
        basis.x_axis.extend(0.).to_array(),
        basis.y_axis.extend(0.5).to_array(),
        basis.z_axis.extend(0.).to_array(),
        normal.x_axis.extend(0.).to_array(),
        normal.y_axis.extend(0.).to_array(),
        normal.z_axis.extend(0.).to_array(),
        color,
    ]
}

fn part(at: Vec3, p: fittings::Part) -> Entry {
    let mut row = transform(at, p.offset, p.basis, p.normal_matrix, p.color);
    row[0][3] = p.emissive;
    (p.mesh, row)
}

fn body(
    lib: &Library,
    model: &Model,
    at: Vec3,
    v5: bool,
    valid: Option<bool>,
) -> Result<Vec<Entry>> {
    model
        .instances
        .iter()
        .map(|i| {
            let s = i.finish.surface(lib)?;
            let mut color = s.color;
            if let Some(ok) = valid {
                let tint = if ok {
                    [0.025, 0.85, 0.32]
                } else {
                    [1., 0.04, 0.025]
                };
                for (c, t) in color.iter_mut().zip(tint) {
                    *c = 0.28 * *c + 0.72 * t;
                }
                color[3] = 0.62;
            }
            let mut r = transform(at, i.offset, i.basis, i.normal_matrix, color);
            // Only the six original surfaces receive textures. Keep exported parameters for porcelain and others.
            r[1][3] = match (s.name, v5) {
                ("Brushed_stainless" | "Brushed stainless", true) => 1.,
                ("Safety_brass" | "Safety brass", true) => 2.,
                ("Cast_graphite" | "Cast graphite", true) => 3.,
                (
                    "Brushed_stainless" | "Brushed stainless" | "Safety_brass" | "Safety brass",
                    false,
                ) => 5.,
                (
                    "Cast_graphite" | "Cast graphite" | "Cool_process" | "Cool process"
                    | "Warm_process" | "Warm process" | "Marine_enamel" | "Marine enamel",
                    _,
                ) => {
                    if v5 {
                        4.
                    } else {
                        6.
                    }
                }
                _ => 7.,
            };
            r[2][3] = s.metallic;
            r[3][3] = s.roughness;
            r[4][3] = s.coat[0];
            r[5][3] = s.coat[1];
            Ok((i.mesh, r))
        })
        .collect()
}

impl Scene {
    fn model(
        &mut self,
        lib: &Library,
        shape: &Shape,
        v5: bool,
        stats: &mut EquipmentUploads,
    ) -> Result<Arc<Model>> {
        if let Some(m) = self.models.get(shape) {
            return Ok(m.clone());
        }
        let m = Arc::new(machinery::build_with_v5(lib, shape, v5)?);
        stats.models_built += 1;
        self.models.insert(shape.clone(), m.clone());
        Ok(m)
    }

    pub fn labels(&self) -> impl Iterator<Item = (u64, Vec3, &[Label])> {
        self.meters
            .iter()
            .filter(|(_, m)| m.visible)
            .map(|(&id, m)| (id, m.at, m.labels.as_slice()))
    }

    fn move_eye(&mut self, eye: Option<Vec3>) -> bool {
        if self.eye == eye {
            return false;
        }
        self.eye = eye;
        let mut changed = false;
        for (&id, meter) in &mut self.meters {
            let visible = meter.in_range(eye, Some(meter.visible));
            if visible != meter.visible {
                meter.visible = visible;
                meter.publish(&mut self.solid, id);
                changed = true;
            }
        }
        changed
    }

    #[cfg(test)]
    pub fn sync(
        &mut self,
        f: &Facility,
        lib: &Library,
        v5: bool,
        stats: &mut EquipmentUploads,
    ) -> Result<bool> {
        self.sync_at(f, lib, v5, None, stats)
    }

    pub fn sync_at(
        &mut self,
        f: &Facility,
        lib: &Library,
        v5: bool,
        eye: Option<Vec3>,
        stats: &mut EquipmentUploads,
    ) -> Result<bool> {
        match self.apply(f, lib, v5, eye, stats) {
            Ok(updated) => {
                let moved = self.move_eye(eye);
                if updated || moved {
                    self.solid.prune();
                }
                Ok(updated || moved)
            }
            Err(error) => {
                *self = Self::default();
                Err(error)
            }
        }
    }

    fn apply(
        &mut self,
        f: &Facility,
        lib: &Library,
        v5: bool,
        eye: Option<Vec3>,
        stats: &mut EquipmentUploads,
    ) -> Result<bool> {
        stats.devices = f.devices().len();
        ensure!(stats.devices <= MAX_EQUIPMENT, "too many devices");
        // Update details, meters and preview cables together for each Shape.
        if self.installed.is_some_and(|(_, old)| old != v5) {
            *self = Self::default();
        }
        let ticket = self.installed.map(|t| t.0);
        let changes = f.changes(ticket);
        stats.overlay_changed = changes.replace_overlay;
        let mut updates = Vec::new();
        match changes.devices {
            Devices::Keep if !changes.replace_overlay => return Ok(false),
            Devices::Keep => {}
            Devices::Replace => {
                self.active.clear();
                self.meters.clear();
                self.solid = Layer::default();
                updates.extend(f.devices().keys().map(|&id| (id, true)));
            }
            Devices::Patch(patches) => {
                for p in patches {
                    if p.removed {
                        self.active.remove(&p.id);
                        self.meters.remove(&p.id);
                        self.solid.remove((p.id, None));
                        for group in GROUPS {
                            self.solid.remove((p.id, Some(group)));
                        }
                    } else if p.position || p.shape || p.signals || p.arrow || p.leads || p.record {
                        updates.push((p.id, p.position || p.shape));
                    }
                }
            }
        }
        stats.devices_changed = updates.len();
        for (id, rebuild) in updates {
            let i = f
                .devices()
                .get(&id)
                .context("device patch missing instance")?;
            let at = origin(i.origin);
            if rebuild {
                let m = self.model(lib, &i.shape, v5, stats)?;
                self.solid.set((id, None), &body(lib, &m, at, v5, None)?);
                self.active.insert(id, m);
            }
            let m = self
                .active
                .get(&id)
                .context("device patch missing original model")?;
            let visual = fittings::device(m, i, v5)?;
            for group in [Group::Arrow, Group::Wire] {
                let rows: Vec<_> = visual
                    .parts
                    .iter()
                    .filter(|p| p.group == group)
                    .map(|&p| part(at, p))
                    .collect();
                self.solid.set((id, Some(group)), &rows);
            }
            let previous = self
                .meters
                .remove(&id)
                .filter(|_| !rebuild)
                .map(|m| m.visible);
            if visual.labels.is_empty() {
                self.solid.remove((id, Some(Group::Instrument)));
            } else {
                let mut meter = Meter {
                    at,
                    mount: m
                        .instrument
                        .as_ref()
                        .context("Missing instrument mount")?
                        .position,
                    labels: visual.labels,
                    parts: visual
                        .parts
                        .into_iter()
                        .filter(|p| p.group == Group::Instrument)
                        .map(|p| part(at, p))
                        .collect(),
                    visible: false,
                };
                meter.visible = meter.in_range(eye, previous);
                meter.publish(&mut self.solid, id);
                self.meters.insert(id, meter);
            }
        }
        if changes.replace_overlay {
            self.overlay(f.overlay(), lib, v5, stats)?;
        }
        self.models.retain(|_, m| Arc::strong_count(m) > 1);
        self.installed = Some((f.revision(), v5));
        Ok(true)
    }

    fn overlay(
        &mut self,
        o: &Overlay,
        lib: &Library,
        v5: bool,
        stats: &mut EquipmentUploads,
    ) -> Result<()> {
        let mut rows = Vec::new();
        self.ghosts.clear();
        if let Some(g) = &o.placement {
            let m = self.model(lib, &g.shape, v5, stats)?;
            let at = origin(g.origin);
            rows.extend(body(lib, &m, at, v5, Some(g.blocked.is_none()))?);
            let size = (m.bounds.max - Vec3::splat(1e-5)).ceil().max(Vec3::ONE);
            guides::guides(&mut rows, at, &g.shape, Some(size), g.blocked.is_none());
            rows.extend(
                fittings::preview_with_v5(&m, g, v5)?
                    .parts
                    .into_iter()
                    .map(|p| part(at, p)),
            );
            self.ghosts.push(m);
        }
        if let Some(t) = &o.route {
            ensure!(t.segments.len() <= 32, "pipe preview too large");
            for s in &t.segments {
                let m = self.model(lib, &s.shape, v5, stats)?;
                rows.extend(body(lib, &m, origin(s.origin), v5, Some(t.valid))?);
                guides::guides(&mut rows, origin(s.origin), &s.shape, None, t.valid);
                self.ghosts.push(m);
            }
            rows.extend(
                fittings::markers(t)?
                    .into_iter()
                    .map(|p| part(Vec3::ZERO, p)),
            );
        }
        self.preview.set((0, None), &rows);
        self.preview.prune();
        Ok(())
    }
}
