//! Read-only projection for building and aiming. Session::edit_block decides equipment and block priority.
//! Project after opening B and retain each button's Action. Preview and specification consume nothing.
use super::{CommandError, Flow, Host, Scope};
use crate::input::{Command as Key, Panel, View};
use exa_client::{presentation, session::Session};
use exa_protocol::{ColumnDesign, Equipment, EquipmentKind as Kind, TankSize};

mod blocks;
mod route;
#[cfg(test)]
mod tests;

pub use blocks::{narrow_pit, BlockHint, Blocked, Crosshair, Harvest, Placement};
pub use exa_client::presentation::{equipment_ports, process_capacity_m3, ActorHint};
pub(super) use route::State;
pub use route::{Anchor, Operation, Receipt, Request, Route};

#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    scope: Scope,
    view: View,
    inventory_revision: u64,
    slot: u8,
    kind: Option<Kind>,
    target: Option<(u64, u64)>,
    tank: TankSize,
    column: Option<ColumnDesign>,
}

#[derive(Clone, Debug, PartialEq)]
enum Spec {
    Tank(TankSize),
    Column(ColumnDesign),
}

/// Apply specifications only in this panel. Rebuild on page, slot, view, target generation or inventory changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    stamp: Stamp,
    spec: Spec,
}

impl Action {
    pub(crate) fn accepts(&self, panel: Panel) -> bool {
        match self.spec {
            Spec::Tank(_) => panel == Panel::Build,
            Spec::Column(_) => {
                panel == Panel::Design
                    || panel == Panel::Build && self.stamp.kind.is_some_and(Kind::is_column)
            }
        }
    }
}

/// Local preflight only. Draw outlines from device dimensions, pose and ports without indexing real equipment by preview ID.
#[derive(Debug)]
pub struct Preview {
    pub device: Equipment,
    pub blocked: Option<&'static str>,
    /// Temporary preview cable connections in -X, +X, -Y, +Y, -Z, +Z order.
    pub wire_faces: u8,
}

#[derive(Debug)]
pub struct Build<'a> {
    stamp: Stamp,
    pub selected: Option<Kind>,
    pub axis: u8,
    pub quantity: u32,
    pub tank: Option<TankSize>,
    pub column: Option<&'a ColumnDesign>,
    pub target: Option<&'a Equipment>,
    pub preview: Option<Preview>,
    pub equipment_revision: u64,
    pub geometry_revision: u64,
    pub route: Route<'a>,
    pub error: &'a str,
}

pub fn capacity_m3(size: TankSize) -> Option<f64> {
    size.valid()
        .then(|| presentation::tank_capacity_for_size(size))
}

fn tank(kind: Option<Kind>) -> bool {
    matches!(kind, Some(Kind::Tank | Kind::Vessel))
}

fn axis(kind: Kind, raw: u8) -> u8 {
    if kind == Kind::PipeRack && raw != 2 {
        0
    } else {
        raw % kind.axis_count()
    }
}

fn rotate(session: &mut Session) {
    let Some(kind) = session.selected_equipment() else {
        return;
    };
    if kind.axis_count() > 1 {
        let current = axis(kind, session.equipment_axis);
        session.equipment_axis = if kind == Kind::PipeRack {
            2 - current
        } else {
            (current + 1) % kind.axis_count()
        };
    }
}

impl Build<'_> {
    pub fn scope(&self) -> Scope {
        self.stamp.scope
    }

    pub fn slot(&self) -> u8 {
        self.stamp.slot
    }

    pub fn inventory_revision(&self) -> u64 {
        self.stamp.inventory_revision
    }

    pub fn set_tank(&self, size: TankSize) -> Option<Action> {
        (tank(self.stamp.kind) && size.valid()).then(|| Action {
            stamp: self.stamp.clone(),
            spec: Spec::Tank(size),
        })
    }

    /// Freeze structure on J before selecting a column. Structural validity does not imply solver success.
    pub fn use_column(&self, design: ColumnDesign) -> Option<Action> {
        design.valid().then(|| Action {
            stamp: self.stamp.clone(),
            spec: Spec::Column(design),
        })
    }
}

impl Host {
    pub(crate) fn crosshair(&self, view: View) -> Option<Crosshair> {
        let items = self.inventory(view)?;
        let m = &self.session.model;
        if !m.ready || m.hp <= 0 {
            return None;
        }
        let preview = self.building_allowed()
            && self.session.selected_equipment().is_none()
            && !self.session.pipe_mode()
            && self.session.pipe_pending().is_none();
        let mut aim = Crosshair::read(m, view, preview)?;
        if m.survival.is_none() || items.provision_pending() {
            aim.gather = None;
        }
        Some(aim)
    }

    fn building_allowed(&self) -> bool {
        self.flow == Flow::World
            && self.session.connected()
            && self.session.model.ready
            && !self.session.model.dead()
            && self.session.model.hp > 0
            && !self.seat_pending()
            && self.industry.selection_ready(&self.session)
    }

    pub fn industry(&self, view: View) -> Option<Build<'_>> {
        self.building_allowed().then(|| self.build_view(view))
    }

    pub(crate) fn industry_aim(&self, view: View, aim: Crosshair) -> Option<Build<'_>> {
        self.building_allowed()
            .then(|| self.build_at(view, aim.static_surface))
    }

    fn build_view(&self, view: View) -> Build<'_> {
        let m = &self.session.model;
        let hit = presentation::InteractionObstacles::default().target(
            &m.terrain,
            m.body.position,
            view.yaw,
            view.pitch,
        );
        self.build_at(view, hit)
    }

    fn build_at(&self, view: View, hit: Option<presentation::WorldHit>) -> Build<'_> {
        let s = &self.session;
        let m = &s.model;
        let slot = m.inventory.selected;
        let selected = s.selected_equipment();
        let target = hit.and_then(|h| m.terrain.equipment.get(&h.equipment?));
        let preview = if s.pipe_mode() {
            None
        } else {
            hit.and_then(|h| s.equipment_preview_at(h))
                .map(|(device, reason)| Preview {
                    wire_faces: presentation::wiring::faces(
                        device.origin,
                        device.kind,
                        true,
                        |p| {
                            m.terrain
                                .equipment
                                .at_cell(p)
                                .find(|d| d.origin == p)
                                .map(|d| d.kind)
                        },
                    ),
                    device,
                    blocked: (!reason.is_empty()).then_some(reason),
                })
        };
        Build {
            stamp: Stamp {
                scope: self.scope,
                view,
                inventory_revision: m.inventory.revision,
                slot,
                kind: selected,
                target: target.map(|d| (d.id, d.revision)),
                tank: s.tank_size,
                column: s.column_design.clone(),
            },
            selected,
            axis: selected.map_or(0, |kind| axis(kind, s.equipment_axis)),
            quantity: m.inventory.slots[usize::from(slot)]
                .as_ref()
                .map_or(0, |entry| entry.quantity),
            tank: tank(selected).then_some(s.tank_size),
            column: s.column_design.as_ref(),
            target,
            preview,
            equipment_revision: m.equipment_revision,
            geometry_revision: m.equipment_geometry_revision,
            route: self.industry.route(s),
            error: &m.container_error,
        }
    }

    pub(crate) fn apply_build(&mut self, view: View, action: Action) -> Result<(), CommandError> {
        let current = self.industry(view).ok_or(CommandError::Unavailable)?;
        if current.route.active {
            return Err(CommandError::Unavailable);
        }
        let stamp = current.stamp;
        action.apply(&stamp, &mut self.session)
    }

    pub(crate) fn industry_key(&mut self, view: View, key: Key<'_>) -> Result<(), CommandError> {
        self.session
            .flush_container_close()
            .map_err(CommandError::NotSent)?;
        if !self.building_allowed() {
            return Err(CommandError::Unavailable);
        }
        let s = &mut self.session;
        match key {
            Key::Rotate => rotate(s),
            Key::TogglePipe => self.industry.toggle(s),
            Key::PipePoint if s.pipe_mode() && s.pipe_pending().is_none() => {
                s.click_pipe_route(view.yaw, view.pitch);
                if !s.pipe_mode() || s.pipe_pending().is_none() {
                    return Err(CommandError::Unavailable);
                }
            }
            _ => return Err(CommandError::Unavailable),
        }
        Ok(())
    }
}

impl Action {
    fn apply(self, current: &Stamp, s: &mut Session) -> Result<(), CommandError> {
        if self.stamp != *current {
            return Err(CommandError::Stale);
        }
        match self.spec {
            Spec::Tank(size) => s.tank_size = size,
            Spec::Column(design) => s.column_design = Some(design),
        }
        Ok(())
    }
}
