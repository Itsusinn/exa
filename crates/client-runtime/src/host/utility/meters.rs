use super::{Equipment, Kind, Session, UtilityHints, UtilityInventory};
use crate::inspection::Instruments;
use exa_client_session::presentation::wiring;
use exa_protocol::GameMode;

/// Switches represent settings. Water machines, generators and cables lack flow meters. Check raw status for power or faults.
#[derive(Debug)]
pub struct Meters<'a> {
    pub kind: Kind,
    pub enabled: Option<bool>,
    /// Fuel millijoules or drinking water portions independent of reading availability.
    pub stock: Option<UtilityInventory>,
    /// Near contact bits in -X, +X, -Y, +Y, -Z, +Z order. Display both ends without implying power allocation.
    pub wire_faces: u8,
    /// Tank flow is net inflow. Volume and capacity use cubic metres. Display None as unmeasured.
    pub instruments: Instruments<'a>,
}

impl<'a> Meters<'a> {
    pub(super) fn read(s: &Session, d: &'a Equipment) -> Self {
        Self {
            kind: d.kind,
            enabled: (!matches!(d.kind, Kind::Tank | Kind::Cable)).then_some(d.enabled),
            stock: d.utility,
            wire_faces: Self::wire_faces(&s.model, d),
            instruments: Instruments::read(d),
        }
    }

    pub fn wire_faces(m: &exa_client_session::session::Model, d: &Equipment) -> u8 {
        wiring::faces(d.origin, d.kind, true, |p| {
            m.terrain
                .equipment
                .at_cell(p)
                .find(|other| other.origin == p)
                .map(|other| other.kind)
        })
    }
}

#[derive(PartialEq)]
struct Key {
    login: u64,
    mode: Option<GameMode>,
    terrain: u64,
    equipment: u64,
    id: u64,
    kind: Kind,
    origin: [i32; 3],
    axis: u8,
}

/// Cache inspection and construction separately because preview IDs may collide with installed IDs.
#[derive(Default)]
pub(super) struct Cache(Option<(Key, Option<UtilityHints>)>);

impl Cache {
    pub(super) fn get(
        &mut self,
        s: &Session,
        d: &Equipment,
        preview: bool,
    ) -> Option<&UtilityHints> {
        let m = &s.model;
        let key = Key {
            login: s.generation,
            mode: m.calendar.map(|v| v.0),
            terrain: m.revision,
            equipment: m.equipment_revision,
            id: d.id,
            kind: d.kind,
            origin: d.origin,
            axis: d.axis,
        };
        if self.0.as_ref().is_none_or(|(old, _)| *old != key) {
            let hints = if preview {
                s.utility_preview_hints(d)
            } else {
                s.utility_hints(d.id)
            };
            self.0 = Some((key, hints));
        }
        self.0.as_ref()?.1.as_ref()
    }
}
