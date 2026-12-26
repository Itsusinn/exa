//! Validate received, restored, or newly placed equipment before use.
use super::{
    Equipment, EquipmentKind, EquipmentReading, MaterialAmount, UtilityInventory,
    MAX_MATERIAL_COMPONENTS,
};

impl Equipment {
    pub fn valid(&self) -> bool {
        (1..=i64::MAX as u64).contains(&self.id)
            && self.revision <= i64::MAX as u64
            && self.valid_installation()
            && self.valid_controls()
            && self.valid_inventory()
            && self
                .reading
                .as_ref()
                .is_none_or(|r| r.valid() && (!self.kind.is_utility() || r.valid_utility_fields()))
    }

    fn valid_installation(&self) -> bool {
        use EquipmentKind as K;
        if self.axis >= self.kind.axis_count() || (self.kind == K::PipeRack && self.axis == 1) {
            return false;
        }
        if self
            .pipe_ends
            .is_some_and(|[a, b]| self.kind != K::Pipe || a >= b || b >= 6)
        {
            return false;
        }
        if self
            .tank_size
            .is_some_and(|size| !matches!(self.kind, K::Tank | K::Vessel) || !size.valid())
        {
            return false;
        }
        match &self.column_design {
            Some(design) if !self.kind.is_column() || !design.valid() => return false,
            None if self.kind.is_column() => return false,
            _ => {}
        }

        // The world bounds and validated dimensions bound the inclusive far corner
        // well within i32. Both endpoints must fit on all three axes.
        if self.origin[1] <= 0 || !crate::valid_voxel(self.origin) {
            return false;
        }
        let size = self.size();
        crate::valid_voxel(std::array::from_fn(|i| self.origin[i] + size[i] - 1))
    }

    fn valid_controls(&self) -> bool {
        (!self.unit_enabled || self.kind.is_process_unit())
            && (0.0..=1.0).contains(&self.opening)
            && (!self.kind.is_utility()
                || (self.opening == 1.0
                    && !self.pump_reversed
                    && (self.kind != EquipmentKind::Cable || !self.enabled)))
            && match &self.thermal {
                Some(settings) => self.kind.has_thermal_control() && settings.valid(),
                None => !self.kind.has_thermal_control(),
            }
    }

    fn valid_inventory(&self) -> bool {
        if !UtilityInventory::valid_for(self.utility, self.kind) {
            return false;
        }
        if self.kind.is_utility()
            || self.kind.is_planning()
            || matches!(self.kind, EquipmentKind::Condenser | EquipmentKind::Tee)
        {
            return self.contents.is_empty() && self.internal_energy_j == 0.0;
        }
        self.internal_energy_j.abs() <= 1e18
            && self.contents.len() <= MAX_MATERIAL_COMPONENTS
            && self.contents.iter().enumerate().all(|(i, component)| {
                component.valid()
                    && !self.contents[..i]
                        .iter()
                        .any(|old| old.material == component.material)
            })
    }
}

impl MaterialAmount {
    fn valid(&self) -> bool {
        !self.material.is_empty()
            && self.material.len() <= 64
            && self
                .material
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b":_./-".contains(&c))
            && self.moles > 0.0
            && self.moles <= 1e12
    }
}

impl EquipmentReading {
    fn valid_utility_fields(&self) -> bool {
        self.thermal.is_none()
            && self.temperature_k.is_none()
            && self.pressure_pa.is_none()
            && self.volume_m3 == 0.0
            && self.capacity_m3 == 0.0
            && self.flow_m3_s == 0.0
    }
}
