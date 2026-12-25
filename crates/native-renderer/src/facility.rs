//! Synchronize after each tick, including disconnect and menu return. Save the ticket after all changes install.
//! Index devices by ID. Replace temporary outlines independently and exclude previews from connectivity.
use crate::machinery::Shape;
use anyhow::Result;
use exa_client::presentation::{wiring, EquipmentView};
use exa_native_client::{
    industry,
    input::Capture,
    render::{Source, View},
    Controller,
};
use exa_protocol::{Equipment, EquipmentKind as Kind, CHUNK_EDGE};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(all(test, feature = "gpu"))]
#[path = "gpu/equipment/fixture.rs"]
mod equipment_fixture;
mod overlay;
#[cfg(test)]
mod tests;

pub use overlay::{Ghost, Overlay, Segment, Trail};

type Cell = [i32; 3];

/// Cable contact faces and pump meter clearance. With V5 off the renderer ignores meters and clearance.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Leads {
    pub faces: u8,
    pub clearance: u8,
}

pub struct Instance {
    pub shape: Shape,
    pub origin: Cell,
    pub leads: Leads,
    pub pump_reversed: Option<bool>,
    device: Equipment,
}

impl Instance {
    /// Published settings, utility inventory and diagnostics. Contact geometry does not imply running state.
    pub fn device(&self) -> &Equipment {
        &self.device
    }

    /// Reuse inspection semantics for paused devices, missing readings and dual streams in V5.
    pub fn instruments(&self) -> exa_native_client::inspection::Instruments<'_> {
        exa_native_client::inspection::Instruments::read(&self.device)
    }
}

fn pump(d: &Equipment) -> Option<bool> {
    (d.kind == Kind::Pump).then_some(d.pump_reversed)
}

/// One ID may update several channels. Only shape changes require another static model lookup.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Patch {
    pub id: u64,
    pub removed: bool,
    pub shape: bool,
    pub position: bool,
    pub record: bool,
    pub signals: bool,
    pub arrow: bool,
    pub leads: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub examined: usize,
    pub shapes: usize,
    pub positions: usize,
    pub records: usize,
    pub signals: usize,
    pub arrows: usize,
    pub leads: usize,
    pub removed: usize,
    pub overlay: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revision {
    devices: u64,
    overlay: u64,
}

fn serial() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub enum Devices<'a> {
    Keep,
    Replace,
    Patch(&'a [Patch]),
}

pub struct Changes<'a> {
    pub devices: Devices<'a>,
    pub replace_overlay: bool,
}

#[derive(Default)]
pub struct Facility {
    source: Option<Source>,
    observed: (u64, u64, u64),
    devices: BTreeMap<u64, Instance>,
    clearance: BTreeMap<Cell, u8>,
    overlay: Overlay,
    revision: Revision,
    previous: Option<u64>,
    patches: Vec<Patch>,
}

impl Facility {
    pub fn devices(&self) -> &BTreeMap<u64, Instance> {
        &self.devices
    }

    pub fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    pub fn published(&self) -> bool {
        self.source.is_some()
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// Pass None initially and after device recreation. Reinstall skipped changes and handle previews separately.
    pub fn changes(&self, installed: Option<Revision>) -> Changes<'_> {
        let devices = match installed {
            Some(r) if r.devices == self.revision.devices => Devices::Keep,
            Some(r) if Some(r.devices) == self.previous => Devices::Patch(&self.patches),
            _ => Devices::Replace,
        };
        Changes {
            devices,
            replace_overlay: installed.is_none_or(|r| r.overlay != self.revision.overlay),
        }
    }

    pub fn update(&mut self, game: &Controller) -> Result<Work> {
        let build = match game.capture() {
            Capture::Captured => game.industry(),
            _ => None,
        };
        self.sync(&game.render(), build)
    }

    fn clear(&mut self) {
        *self = Self {
            revision: Revision {
                devices: serial(),
                overlay: serial(),
            },
            ..Self::default()
        };
    }

    fn sync(&mut self, frame: &View<'_>, build: Option<industry::Build<'_>>) -> Result<Work> {
        let mut work = Work::default();
        let source = frame.facility.as_ref().map(|v| v.source);
        let reset = self.source != source;
        if reset {
            work.removed = self.devices.len();
            work.overlay = self.overlay != Overlay::default();
            self.clear();
            self.source = source;
        }
        let Some(facility) = &frame.facility else {
            return Ok(work);
        };
        let m = facility.equipment;
        let stamp = (facility.records, facility.geometry, facility.terrain);
        let result = (|| {
            if reset || stamp != self.observed {
                let layout = reset || stamp.1 != self.observed.1 || stamp.2 != self.observed.2;
                self.refresh(m, layout, &mut work)?;
                self.observed = stamp;
            }
            if self.preview(m, build)? {
                self.revision.overlay = serial();
                work.overlay = true;
            }
            Ok(work)
        })();
        if result.is_err() {
            // Invalid geometry must not leave mixed instances or usable stale tickets.
            self.clear();
        }
        result
    }
}

// Keep a cross-boundary device if its bounds intersect any published section.
fn resident(m: EquipmentView<'_>, d: &Equipment) -> bool {
    let size = d.size();
    let first = d.origin.map(|v| v.div_euclid(CHUNK_EDGE));
    let last: Cell = std::array::from_fn(|i| (d.origin[i] + size[i] - 1).div_euclid(CHUNK_EDGE));
    (first[0]..=last[0]).any(|x| {
        (first[1]..=last[1])
            .any(|y| (first[2]..=last[2]).any(|z| m.has_section([x, y, z].map(|v| v * CHUNK_EDGE))))
    })
}

fn contacts(m: EquipmentView<'_>, d: &Equipment, preview: bool) -> u8 {
    wiring::faces(d.origin, d.kind, preview, |p| {
        m.at_cell(p)
            .find(|other| other.origin == p && resident(m, other))
            .map(|other| other.kind)
    })
}

impl Facility {
    fn refresh(&mut self, m: EquipmentView<'_>, layout: bool, work: &mut Work) -> Result<()> {
        let rows = m.rows();
        let mut patches = Vec::new();
        if layout {
            self.devices.retain(|&id, _| {
                if rows.get(&id).is_some_and(|d| resident(m, d)) {
                    return true;
                }
                patches.push(Patch {
                    id,
                    removed: true,
                    ..Patch::default()
                });
                work.removed += 1;
                false
            });
            self.clearance.clear();
            for d in rows
                .values()
                .filter(|d| d.kind == Kind::Pump && resident(m, d))
            {
                // Meters face -Z on X-axis pumps and -X otherwise. Route the opposite face around the meter.
                let mut cell = d.origin;
                let axis = if d.axis == 0 { 2 } else { 0 };
                cell[axis] -= 1;
                *self.clearance.entry(cell).or_default() |= 1 << (2 * axis + 1);
            }
        }
        for (&id, d) in rows.iter() {
            work.examined += 1;
            let old = self.devices.get(&id);
            if layout && !resident(m, d) || !layout && old.is_none() {
                continue;
            }
            let leads = if layout {
                Leads {
                    faces: contacts(m, d, false),
                    clearance: self.clearance.get(&d.origin).copied().unwrap_or_default(),
                }
            } else {
                old.unwrap().leads
            };
            let arrow = pump(d);
            let candidate = if old.is_none_or(|i| i.device.geometry().shape != d.geometry().shape) {
                Some(Shape::from_device(d)?)
            } else {
                None
            };
            let shape = candidate
                .as_ref()
                .is_some_and(|s| old.is_none_or(|i| i.shape != *s));
            let position = old.is_none_or(|i| i.origin != d.origin);
            let record = old.is_none_or(|i| &i.device != d);
            let signals = shape
                || old.is_none_or(|i| {
                    let a = &i.device;
                    a.enabled != d.enabled
                        || a.unit_enabled != d.unit_enabled
                        || a.opening != d.opening
                        || a.utility != d.utility
                        || a.thermal != d.thermal
                        || a.reading != d.reading
                });
            let patch = Patch {
                id,
                shape,
                position,
                record,
                signals,
                arrow: old.and_then(|i| i.pump_reversed) != arrow,
                leads: old.map(|i| i.leads).unwrap_or_default() != leads,
                removed: false,
            };
            if !record && !patch.leads {
                continue;
            }
            work.shapes += usize::from(shape);
            work.positions += usize::from(position);
            work.records += usize::from(record);
            work.signals += usize::from(signals);
            work.arrows += usize::from(patch.arrow);
            work.leads += usize::from(patch.leads);
            patches.push(patch);
            if let Some(i) = self.devices.get_mut(&id) {
                if let Some(shape) = candidate {
                    i.shape = shape;
                }
                i.origin = d.origin;
                i.leads = leads;
                i.pump_reversed = arrow;
                if record {
                    i.device.clone_from(d);
                }
            } else {
                self.devices.insert(
                    id,
                    Instance {
                        shape: candidate.expect("new device requires a geometry key"),
                        origin: d.origin,
                        leads,
                        pump_reversed: arrow,
                        device: d.clone(),
                    },
                );
            }
        }
        if !patches.is_empty() {
            self.previous = Some(self.revision.devices);
            self.revision.devices = serial();
            self.patches = patches;
        }
        Ok(())
    }
}
