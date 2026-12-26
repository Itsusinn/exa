//! Owned checkpoint facts, independent of the eventual archive layout.
//! No motion, driver connection, column membership or tool index survives.
use super::{
    check_item, Cargo, DriveState, Fleet, FleetError, Grid, Vehicle, VehicleAssembly, VehicleId,
    VehiclePose, MAX_ID, MAX_VEHICLES,
};
use exa_model::vehicle::{AssemblyFields, VehicleError, VehicleTarget};

#[derive(Clone, Debug, PartialEq)]
pub struct ParkedVehicle {
    pub id: u64,
    pub revision: u64,
    pub position: [f32; 3],
    pub yaw: f32,
    pub assembly: AssemblyFields,
    pub cargo: Cargo,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FleetSnapshot {
    /// MAX_ID + 1 is the sole exhausted sentinel. Never derive from live IDs.
    pub next_id: u64,
    pub vehicles: Vec<ParkedVehicle>,
}

impl Fleet {
    /// The world must separately save and revalidate safe dismounted player
    /// positions. Capturing a moving vehicle does not stop the live session.
    pub fn snapshot(&self) -> FleetSnapshot {
        FleetSnapshot {
            next_id: self.next_id,
            vehicles: self
                .all()
                .map(|v| ParkedVehicle {
                    id: v.id.get(),
                    revision: v.revision,
                    position: v.state.pose.position(),
                    yaw: v.state.pose.yaw(),
                    assembly: v.assembly.fields(),
                    cargo: v.cargo.clone(),
                })
                .collect(),
        }
    }

    /// Build privately against fully restored terrain/equipment. Supply a
    /// read-only lookup covering other inventories, people and reserved UUIDs.
    /// Publish only after checking other actors against the rebuilt occupancy.
    /// Later loaders can consult tool_owner() or merge tools after success.
    pub fn restore(
        snapshot: FleetSnapshot,
        map: &Grid,
        taken: impl Fn(&[u8; 16]) -> bool,
    ) -> Result<Self, FleetError> {
        use FleetError::*;
        if snapshot.vehicles.len() > MAX_VEHICLES {
            return Err(Full);
        }
        if !(1..=MAX_ID + 1).contains(&snapshot.next_id) {
            return Err(InvalidCounter);
        }
        let mut fleet = Self {
            next_id: snapshot.next_id,
            ..Self::default()
        };
        for v in snapshot.vehicles {
            let id = VehicleId::new(v.id)?;
            if v.id >= fleet.next_id {
                return Err(InvalidCounter);
            }
            if fleet.records.contains_key(&id) {
                return Err(DuplicateId);
            }
            if !VehicleTarget::valid_revision(v.revision) {
                return Err(InvalidRevision);
            }
            let pose = VehiclePose::new(v.position, v.yaw).map_err(Blocked)?;
            let assembly = VehicleAssembly::from_fields(v.assembly)?;
            if v.cargo[assembly.cargo_slots()..]
                .iter()
                .any(Option::is_some)
            {
                return Err(Assembly(VehicleError::CargoNotEmpty));
            }
            for item in v.cargo.iter().flatten() {
                check_item(item)?;
                if let Some(tool) = item.instance {
                    if taken(&tool.uuid) || fleet.tools.insert(tool.uuid, id).is_some() {
                        return Err(DuplicateTool);
                    }
                }
            }
            fleet.check_space(map, &[], None, pose, false)?;
            fleet.spatial.insert(id, pose);
            fleet.records.insert(
                id,
                Vehicle {
                    id,
                    revision: v.revision,
                    state: DriveState::parked(pose),
                    assembly,
                    cargo: v.cargo,
                    driver: None,
                },
            );
        }
        Ok(fleet)
    }
}
