use super::{Equipment, Kind, Session, UtilityHints, UtilityInventory};
use crate::inspection::Instruments;
use exa_client::presentation::wiring;
use exa_protocol::GameMode;

/// 开关是设定值。水机、发电机和电缆没有流量表，供电或故障看仪表原始状态。
#[derive(Debug)]
pub struct Meters<'a> {
    pub kind: Kind,
    pub enabled: Option<bool>,
    /// 燃料毫焦或饮用水份数，独立于仪表是否有读数。
    pub stock: Option<UtilityInventory>,
    /// -X、+X、-Y、+Y、-Z、+Z 的近区接触位。两端都显示，不表示实际分配到电力。
    pub wire_faces: u8,
    /// 罐流量为净流入，液量与容量同为 m³。None 一律显示「未测」。
    pub instruments: Instruments<'a>,
}

impl<'a> Meters<'a> {
    pub(super) fn read(s: &Session, d: &'a Equipment) -> Self {
        Self {
            kind: d.kind,
            enabled: (!matches!(d.kind, Kind::Tank | Kind::Cable)).then_some(d.enabled),
            stock: d.utility,
            wire_faces: wiring::faces(d.origin, d.kind, true, |p| {
                s.model
                    .terrain
                    .equipment
                    .at_cell(p)
                    .find(|other| other.origin == p)
                    .map(|other| other.kind)
            }),
            instruments: Instruments::read(d),
        }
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

/// 检查和建造各保留一项。预览占位 ID 可能与实物相同，不能混用两份结果。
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
