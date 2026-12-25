use super::*;
use exa_native_client::industry::{Anchor, Preview, Request, Route};

#[derive(Default, PartialEq)]
pub struct Overlay {
    pub placement: Option<Ghost>,
    pub route: Option<Trail>,
    /// Cancel hides both endpoints immediately even if an acknowledgement is outstanding.
    pub pending: Option<Request>,
}

#[derive(PartialEq)]
pub struct Ghost {
    geometry: exa_protocol::EquipmentShape,
    pub shape: Shape,
    pub origin: Cell,
    pub blocked: Option<&'static str>,
    pub leads: Leads,
    pub pump_reversed: Option<bool>,
}

#[derive(PartialEq)]
pub struct Trail {
    pub start: Option<Anchor>,
    pub target: Option<Anchor>,
    pub segments: Vec<Segment>,
    /// R7 colours routes by material availability. Keep the colour while pending and prevent resubmission.
    pub valid: bool,
    pub can_submit: bool,
    pub revision: u64,
}

#[derive(PartialEq)]
pub struct Segment {
    pub origin: Cell,
    pub ends: [u8; 2],
    pub shape: Shape,
}

// The planner supplies joints. Describe local segments without persistent IDs or process state.
fn pipe(ends: [u8; 2]) -> Result<Shape> {
    Shape::from_device(&Equipment {
        id: 0,
        revision: 0,
        origin: [0; 3],
        kind: Kind::Pipe,
        pipe_ends: Some(ends),
        axis: 0,
        tank_size: None,
        column_design: None,
        contents: Vec::new(),
        internal_energy_j: 0.,
        utility: None,
        enabled: false,
        unit_enabled: false,
        opening: 1.,
        pump_reversed: false,
        thermal: None,
        reading: None,
    })
}

impl Facility {
    pub(super) fn preview(
        &mut self,
        m: EquipmentView<'_>,
        build: Option<industry::Build<'_>>,
    ) -> Result<bool> {
        match build {
            Some(b) => self.project(m, b.preview, &b.route),
            None => Ok(self.hide()),
        }
    }

    pub(super) fn hide(&mut self) -> bool {
        std::mem::take(&mut self.overlay) != Overlay::default()
    }

    pub(super) fn project(
        &mut self,
        m: EquipmentView<'_>,
        preview: Option<Preview>,
        route: &Route<'_>,
    ) -> Result<bool> {
        let mut next = Overlay {
            pending: route.pending,
            ..Overlay::default()
        };
        if route.active {
            let visible = |a: &Anchor| {
                self.devices
                    .get(&a.key.id)
                    .is_some_and(|i| i.device.revision == a.key.revision)
            };
            let start = route.start.filter(visible);
            let target = route.target.filter(visible);
            let cells = if start.is_some()
                && target.is_some()
                && route.cells.iter().all(|&(p, _)| {
                    let origin = p.map(|v| v.div_euclid(CHUNK_EDGE) * CHUNK_EDGE);
                    m.has_section(origin)
                }) {
                route.cells
            } else {
                &[]
            };
            let valid = !cells.is_empty() && route.held as usize >= cells.len();
            let can_submit = !cells.is_empty() && route.can_submit();
            if self.overlay.pending == route.pending
                && self.overlay.route.as_ref().is_some_and(|old| {
                    old.start == start
                        && old.target == target
                        && old.valid == valid
                        && old.can_submit == can_submit
                        && old.revision == route.revision
                        && old
                            .segments
                            .iter()
                            .map(|s| (s.origin, s.ends))
                            .eq(cells.iter().copied())
                })
            {
                return Ok(false);
            }
            let mut segments = Vec::with_capacity(cells.len());
            for &(origin, ends) in cells {
                segments.push(Segment {
                    origin,
                    ends,
                    shape: pipe(ends)?,
                });
            }
            next.route = Some(Trail {
                start,
                target,
                segments,
                valid,
                can_submit,
                revision: route.revision,
            });
        } else if let Some(p) = preview {
            let d = &p.device;
            let geometry = d.geometry().shape;
            let leads = Leads {
                faces: if p.blocked.is_none() {
                    p.wire_faces & contacts(m, d, true)
                } else {
                    0
                },
                clearance: self.clearance.get(&d.origin).copied().unwrap_or_default(),
            };
            if self.overlay.pending == route.pending
                && self.overlay.placement.as_ref().is_some_and(|old| {
                    old.geometry == geometry
                        && old.origin == d.origin
                        && old.blocked == p.blocked
                        && old.pump_reversed == pump(d)
                        && old.leads == leads
                })
            {
                return Ok(false);
            }
            next.placement = Some(Ghost {
                geometry,
                shape: Shape::from_device(d)?,
                origin: d.origin,
                blocked: p.blocked,
                pump_reversed: pump(d),
                leads,
            });
        }
        if next == self.overlay {
            return Ok(false);
        }
        self.overlay = next;
        Ok(true)
    }
}
