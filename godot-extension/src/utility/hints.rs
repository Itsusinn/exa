use exa_client::session::{Session, UtilityHints};
use exa_protocol::{Equipment, EquipmentKind, GameMode};
use godot::prelude::*;

// One entry per surface. Retain plain data so writes to a returned Godot
// dictionary never modify the next view, even on a cache hit.
#[derive(PartialEq)]
struct Key {
    login: u64,
    mode: Option<GameMode>,
    terrain: u64,
    equipment: u64,
    id: u64,
    kind: EquipmentKind,
    origin: [i32; 3],
    axis: u8,
}

#[derive(Default)]
pub(super) struct Cache(Option<(Key, Option<UtilityHints>)>);

impl Cache {
    pub fn get(&mut self, s: &Session, device: &Equipment, preview: bool) -> VarDictionary {
        let m = &s.model;
        let key = Key {
            login: s.generation,
            mode: m.calendar.map(|v| v.0),
            terrain: m.revision,
            equipment: m.equipment_revision,
            id: device.id,
            kind: device.kind,
            origin: device.origin,
            axis: device.axis,
        };
        if self.0.as_ref().is_none_or(|(old, _)| *old != key) {
            let hints = if preview {
                s.utility_preview_hints(device)
            } else {
                s.utility_hints(device.id)
            };
            self.0 = Some((key, hints));
        }
        let Some((_, Some(hints))) = &self.0 else {
            return VarDictionary::new();
        };
        vdict! { "server_status"=>hints.server_status.as_deref().unwrap_or_default(),
        "power"=>hints.power.as_str(), "water"=>hints.water.as_deref().unwrap_or_default() }
    }
}
