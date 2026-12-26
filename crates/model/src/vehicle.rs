//! One fixed frame with five independent mounts. Identity, motion, driver,
//! cargo and item transfers belong to the caller. For an inventory operation,
//! try the change on a copy and commit it together with the exact item and
//! energy deltas only after rechecking the authoritative inputs.

use crate::utility::fuel_millijoules;

mod interaction;
pub use interaction::{VehicleAction, VehicleInteraction, VehicleOperation, VehicleTarget};

/// One coal ore, four logs or sixteen planks. Independent of generator stock.
pub const FUEL_CAPACITY_MILLIJOULES: u64 = 960_000_000;
/// World capacity, including vehicles outside the current view.
pub const MAX_VEHICLES: usize = 4096;
pub const CARGO_SLOTS: usize = 9;
pub const MAX_DURABILITY: u8 = 100;
pub const REPAIR_POINTS: u8 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VehiclePart {
    Frame,
    Axle,
    /// Includes handlebars and pedals.
    Seat,
    Engine,
    CargoBox,
}

impl VehiclePart {
    pub const ALL: [Self; 5] = [
        Self::Frame,
        Self::Axle,
        Self::Seat,
        Self::Engine,
        Self::CargoBox,
    ];

    pub const fn item_id(self) -> &'static str {
        match self {
            Self::Frame => "exa:vehicle/frame",
            Self::Axle => "exa:vehicle/axle",
            Self::Seat => "exa:vehicle/seat",
            Self::Engine => "exa:vehicle/engine",
            Self::CargoBox => "exa:vehicle/cargo_box",
        }
    }

    pub fn from_item(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|part| part.item_id() == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VehicleSlot {
    FrontAxle,
    RearAxle,
    Seat,
    Engine,
    CargoBox,
}

impl VehicleSlot {
    pub const ALL: [Self; 5] = [
        Self::FrontAxle,
        Self::RearAxle,
        Self::Seat,
        Self::Engine,
        Self::CargoBox,
    ];

    pub const fn part(self) -> VehiclePart {
        match self {
            Self::FrontAxle | Self::RearAxle => VehiclePart::Axle,
            Self::Seat => VehiclePart::Seat,
            Self::Engine => VehiclePart::Engine,
            Self::CargoBox => VehiclePart::CargoBox,
        }
    }

    /// One unit per successful repair, including the last partial repair.
    pub const fn repair_item(self) -> &'static str {
        match self {
            Self::FrontAxle | Self::RearAxle | Self::Engine => "exa:craft/scrap",
            Self::Seat | Self::CargoBox => "exa:plank",
        }
    }
}

/// Live facts from the same authoritative snapshot as the assembly.
/// The caller must also validate external cargo against the installed capacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceContext {
    pub occupied: bool,
    pub moving: bool,
    pub cargo_nonempty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleError {
    Occupied,
    Moving,
    CargoNotEmpty,
    PartsInstalled,
    WrongPart,
    AlreadyInstalled(VehicleSlot),
    Missing(VehicleSlot),
    Broken(VehicleSlot),
    NeedsRepair(VehicleSlot),
    Undamaged,
    WrongMaterial,
    InvalidDurability(VehicleSlot),
    InvalidFuel,
    FuelCapacityExceeded,
    FuelRemaining,
    InsufficientFuel,
    ZeroLoad,
}

/// Raw boundary values only. Each named mount fixes its part type.
/// None means absent, Some(0) means installed but broken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AssemblyFields {
    pub front_axle: Option<u8>,
    pub rear_axle: Option<u8>,
    pub seat: Option<u8>,
    pub engine: Option<u8>,
    pub cargo_box: Option<u8>,
    pub fuel_millijoules: u64,
}

/// The default assembly is a bare frame. All restoration goes through
/// [`Self::from_fields`], including assemblies with a broken, fueled engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VehicleAssembly(AssemblyFields);

impl VehicleAssembly {
    pub fn from_fields(fields: AssemblyFields) -> Result<Self, VehicleError> {
        let assembly = Self(fields);
        for slot in VehicleSlot::ALL {
            if assembly
                .durability(slot)
                .is_some_and(|hp| hp > MAX_DURABILITY)
            {
                return Err(VehicleError::InvalidDurability(slot));
            }
        }
        if fields.fuel_millijoules > FUEL_CAPACITY_MILLIJOULES {
            return Err(VehicleError::FuelCapacityExceeded);
        }
        if fields.fuel_millijoules != 0 && fields.engine.is_none() {
            return Err(VehicleError::Missing(VehicleSlot::Engine));
        }
        Ok(assembly)
    }

    pub fn fields(&self) -> AssemblyFields {
        self.0
    }

    pub fn durability(&self, slot: VehicleSlot) -> Option<u8> {
        match slot {
            VehicleSlot::FrontAxle => self.0.front_axle,
            VehicleSlot::RearAxle => self.0.rear_axle,
            VehicleSlot::Seat => self.0.seat,
            VehicleSlot::Engine => self.0.engine,
            VehicleSlot::CargoBox => self.0.cargo_box,
        }
    }

    fn set_durability(&mut self, slot: VehicleSlot, value: Option<u8>) {
        match slot {
            VehicleSlot::FrontAxle => self.0.front_axle = value,
            VehicleSlot::RearAxle => self.0.rear_axle = value,
            VehicleSlot::Seat => self.0.seat = value,
            VehicleSlot::Engine => self.0.engine = value,
            VehicleSlot::CargoBox => self.0.cargo_box = value,
        }
    }

    fn installed(&self, slot: VehicleSlot) -> Result<u8, VehicleError> {
        self.durability(slot).ok_or(VehicleError::Missing(slot))
    }

    fn working(&self, slot: VehicleSlot) -> Result<(), VehicleError> {
        if self.installed(slot)? == 0 {
            return Err(VehicleError::Broken(slot));
        }
        Ok(())
    }

    /// A worn part works until it reaches zero. A failed engine never locks the pedals.
    pub fn check_pedal(&self) -> Result<(), VehicleError> {
        self.working(VehicleSlot::FrontAxle)?;
        self.working(VehicleSlot::RearAxle)?;
        self.working(VehicleSlot::Seat)
    }

    /// At least one mJ available. Check the exact load with [`Self::consume_drive`].
    pub fn check_boost(&self) -> Result<(), VehicleError> {
        self.check_pedal()?;
        self.working(VehicleSlot::Engine)?;
        if self.0.fuel_millijoules == 0 {
            return Err(VehicleError::InsufficientFuel);
        }
        Ok(())
    }

    /// A broken box retains every slot for retrieval. Check [`Self::check_deposit`]
    /// before adding cargo, including adding to an existing stack.
    pub fn cargo_slots(&self) -> usize {
        if self.0.cargo_box.is_some() {
            CARGO_SLOTS
        } else {
            0
        }
    }

    pub fn check_deposit(&self) -> Result<(), VehicleError> {
        self.working(VehicleSlot::CargoBox)
    }

    fn check_service(&self, ctx: ServiceContext) -> Result<(), VehicleError> {
        if ctx.occupied {
            return Err(VehicleError::Occupied);
        }
        if ctx.moving {
            return Err(VehicleError::Moving);
        }
        if ctx.cargo_nonempty && self.0.cargo_box.is_none() {
            return Err(VehicleError::CargoNotEmpty);
        }
        Ok(())
    }

    /// Caller must remove this world assembly atomically with returning one frame.
    pub fn check_recovery(&self, ctx: ServiceContext) -> Result<(), VehicleError> {
        self.check_service(ctx)?;
        if VehicleSlot::ALL
            .into_iter()
            .any(|slot| self.durability(slot).is_some())
        {
            return Err(VehicleError::PartsInstalled);
        }
        Ok(())
    }

    pub fn install(
        &mut self,
        ctx: ServiceContext,
        slot: VehicleSlot,
        part: VehiclePart,
    ) -> Result<(), VehicleError> {
        self.check_service(ctx)?;
        if slot.part() != part {
            return Err(VehicleError::WrongPart);
        }
        if self.durability(slot).is_some() {
            return Err(VehicleError::AlreadyInstalled(slot));
        }
        self.set_durability(slot, Some(MAX_DURABILITY));
        Ok(())
    }

    /// Only pristine parts can return to the ordinary stackable item pool.
    pub fn remove(
        &mut self,
        ctx: ServiceContext,
        slot: VehicleSlot,
    ) -> Result<VehiclePart, VehicleError> {
        self.check_service(ctx)?;
        if self.installed(slot)? != MAX_DURABILITY {
            return Err(VehicleError::NeedsRepair(slot));
        }
        if slot == VehicleSlot::CargoBox && ctx.cargo_nonempty {
            return Err(VehicleError::CargoNotEmpty);
        }
        if slot == VehicleSlot::Engine && self.0.fuel_millijoules != 0 {
            return Err(VehicleError::FuelRemaining);
        }
        self.set_durability(slot, None);
        Ok(slot.part())
    }

    /// Apply once per impact to the struck mount. The caller supplies the
    /// closing speed along the contact normal in mm/s. Ignore parking taps
    /// through 2 m/s, then lose one point per started 0.1 m/s above that.
    /// Return actual damage, preserving the mounted part and all contents.
    pub fn impact(&mut self, slot: VehicleSlot, closing_mm_s: u32) -> Result<u8, VehicleError> {
        let before = self.installed(slot)?;
        let damage = closing_mm_s
            .saturating_sub(2_000)
            .div_ceil(100)
            .min(u32::from(before)) as u8;
        self.set_durability(slot, Some(before - damage));
        Ok(damage)
    }

    /// Return points restored. Commit with the debit of one matching material.
    pub fn repair(
        &mut self,
        ctx: ServiceContext,
        slot: VehicleSlot,
        material: &str,
    ) -> Result<u8, VehicleError> {
        self.check_service(ctx)?;
        let before = self.installed(slot)?;
        if before == MAX_DURABILITY {
            return Err(VehicleError::Undamaged);
        }
        if material != slot.repair_item() {
            return Err(VehicleError::WrongMaterial);
        }
        let restored = REPAIR_POINTS.min(MAX_DURABILITY - before);
        self.set_durability(slot, Some(before + restored));
        Ok(restored)
    }

    pub fn fuel_millijoules(&self) -> u64 {
        self.0.fuel_millijoules
    }

    /// Credit one whole item and return the actual mJ for vehicle accounting.
    pub fn load_one(&mut self, ctx: ServiceContext, item_id: &str) -> Result<u64, VehicleError> {
        self.check_service(ctx)?;
        self.working(VehicleSlot::Engine)?;
        let credit = fuel_millijoules(item_id).ok_or(VehicleError::InvalidFuel)?;
        if credit > FUEL_CAPACITY_MILLIJOULES - self.0.fuel_millijoules {
            return Err(VehicleError::FuelCapacityExceeded);
        }
        self.0.fuel_millijoules += credit;
        Ok(credit)
    }

    /// Commit exactly one positive propulsion load. Coasting and pedaling
    /// require no call. On failure the caller must withhold powered motion.
    pub fn consume_drive(&mut self, millijoules: u64) -> Result<(), VehicleError> {
        self.check_boost()?;
        if millijoules == 0 {
            return Err(VehicleError::ZeroLoad);
        }
        self.0.fuel_millijoules = self
            .0
            .fuel_millijoules
            .checked_sub(millijoules)
            .ok_or(VehicleError::InsufficientFuel)?;
        Ok(())
    }

    /// Explicitly discard all remaining work, even from a broken engine.
    /// Record the returned mJ once, without refunding items.
    pub fn discard_fuel(&mut self, ctx: ServiceContext) -> Result<u64, VehicleError> {
        self.check_service(ctx)?;
        self.installed(VehicleSlot::Engine)?;
        Ok(std::mem::take(&mut self.0.fuel_millijoules))
    }
}

#[cfg(test)]
mod tests;
