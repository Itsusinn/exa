use super::{
    distillation::parse_column_design,
    equipment::{equipment_dictionary, equipment_kind, is_tank},
    terrain::geometry,
    vector, GameBridge,
};
use exa_client::presentation;
use godot::prelude::*;

#[godot_api(secondary)]
impl GameBridge {
    #[func]
    fn rotate_equipment(&mut self) {
        if self.session.selected_equipment() == Some(exa_protocol::EquipmentKind::PipeRack) {
            self.session.equipment_axis = if self.session.equipment_axis == 0 {
                2
            } else {
                0
            };
            return;
        }
        if let Some(kind) = self
            .session
            .selected_equipment()
            .filter(|kind| kind.axis_count() > 1)
        {
            self.session.equipment_axis = (self.session.equipment_axis + 1) % kind.axis_count();
        }
    }

    #[func]
    fn toggle_pipe_mode(&mut self) {
        self.session.toggle_pipe_mode();
    }

    #[func]
    fn cancel_pipe_route(&mut self) {
        self.session.cancel_pipe_route();
    }

    #[func]
    fn click_pipe_route(&mut self, yaw: f32, pitch: f32) {
        self.session.click_pipe_route(yaw, pitch);
    }

    #[func]
    fn pipe_route_state(&mut self, yaw: f32, pitch: f32) -> VarDictionary {
        self.session.update_pipe_route(yaw, pitch);
        let s = &self.session;
        let anchor = |a: Option<exa_protocol::PipeAnchor>| -> VarDictionary {
            a.and_then(|a| s.model.terrain.equipment.get(&a.id).and_then(|d| presentation::equipment_ports(d).get(usize::from(a.port)).copied().map(|port| (a,port))))
                .map_or_else(VarDictionary::new, |(a,p)| vdict! {"id"=>a.id as i64,"revision"=>a.revision as i64,"port"=>i64::from(a.port),"position"=>vector(p.position)})
        };
        let cells: VarArray = s.pipe_plan.iter().map(|(cell,ends)| vdict! {"origin"=>Vector3i::new(cell[0],cell[1],cell[2]),"first"=>i32::from(ends[0]),"second"=>i32::from(ends[1])}.to_variant()).collect();
        let held: u32 = s
            .model
            .inventory
            .slots
            .iter()
            .flatten()
            .filter(|item| item.item_id == exa_protocol::PIPE_ITEM)
            .map(|item| item.quantity)
            .sum();
        let enough = held as usize >= s.pipe_plan.len();
        let status = if !s.pipe_plan.is_empty() && !enough {
            format!(
                "管道不足：需要 {} 件，背包有 {} 件",
                s.pipe_plan.len(),
                held
            )
        } else {
            s.pipe_status.clone()
        };
        vdict! {"active"=>s.pipe_mode(),"pending"=>s.pipe_pending().is_some(),"revision"=>s.pipe_plan_revision as i64,
        "start"=>&anchor(s.pipe_start()),"target"=>&anchor(s.pipe_target),"cells"=>&cells,
        "length"=>s.pipe_plan.len() as i64,"elbows"=>s.pipe_plan.iter().filter(|(_,ends)|ends[0]/2!=ends[1]/2).count() as i64,
        "materials"=>s.pipe_plan.len() as i64,"held"=>held as i64,"valid"=>!s.pipe_plan.is_empty() && enough,"message"=>status}
    }

    #[func]
    #[allow(clippy::too_many_arguments)] // Explicit scalar bridge boundary, with no gameplay rules.
    fn configure_equipment(
        &mut self,
        id: i64,
        revision: i64,
        enabled: bool,
        opening: f64,
        pump_reversed: bool,
        yaw: f32,
        pitch: f32,
    ) -> bool {
        if id <= 0 || revision < 0 || !opening.is_finite() || !(0.0..=1.0).contains(&opening) {
            return false;
        }
        self.session
            .configure_equipment(exa_protocol::EquipmentCommand::Configure {
                id: id as u64,
                revision: revision as u64,
                enabled,
                opening,
                pump_reversed,
                yaw,
                pitch,
            })
    }

    /// Pure rendering query. Dictionary keys are exact near-snapshot cell
    /// origins. A nonempty preview queries just six neighbors of the ghost.
    #[func]
    fn equipment_wire_faces(
        &self,
        origins: VarDictionary,
        preview: VarDictionary,
    ) -> VarDictionary {
        let mut masks = VarDictionary::new();
        if origins.len() > exa_protocol::MAX_EQUIPMENT {
            return masks;
        }
        let at = |[x, y, z]: [i32; 3]| {
            equipment_kind(origins.get(Vector3i::new(x, y, z))?.try_to::<i32>().ok()?)
        };
        let ghost = !preview.is_empty();
        let mut append = |position: Variant, id: Variant| {
            let Ok(p) = position.try_to::<Vector3i>() else {
                return;
            };
            let Some(kind) = id.try_to::<i32>().ok().and_then(equipment_kind) else {
                return;
            };
            let mask = presentation::wiring::faces([p.x, p.y, p.z], kind, ghost, at);
            if mask != 0 {
                masks.set(p, i32::from(mask));
            }
        };
        if ghost {
            if let (Some(position), Some(kind)) = (preview.get("origin"), preview.get("kind")) {
                append(position, kind);
            }
        } else {
            for (position, kind) in origins.iter_shared() {
                append(position, kind);
            }
        }
        masks
    }

    #[func]
    fn equipment_state(&self) -> VarArray {
        self.session
            .model
            .terrain
            .equipment
            .values()
            .map(|device| equipment_dictionary(&self.session.model, device).to_variant())
            .collect()
    }

    #[func]
    fn set_unit_enabled(
        &mut self,
        id: i64,
        revision: i64,
        enabled: bool,
        yaw: f32,
        pitch: f32,
    ) -> bool {
        id > 0
            && revision >= 0
            && self
                .session
                .set_unit_enabled(id as u64, revision as u64, enabled, yaw, pitch)
    }

    /// Local-space anchors for authored models. No Godot-side collision or port rules.
    #[func]
    fn equipment_model_layout(&self, input: VarDictionary) -> VarDictionary {
        let integer = |key: &str| input.get(key).and_then(|v| v.try_to::<i32>().ok());
        let Some(kind) = integer("kind").and_then(equipment_kind) else {
            return VarDictionary::new();
        };
        let Some(axis) = integer("axis").and_then(|v| u8::try_from(v).ok()) else {
            return VarDictionary::new();
        };
        if axis >= kind.axis_count() {
            return VarDictionary::new();
        }
        let tank_size = if is_tank(kind) {
            let Some(diameter) = integer("diameter").and_then(|v| u8::try_from(v).ok()) else {
                return VarDictionary::new();
            };
            let Some(height) = integer("height").and_then(|v| u8::try_from(v).ok()) else {
                return VarDictionary::new();
            };
            let size = exa_protocol::TankSize { diameter, height };
            if !size.valid() {
                return VarDictionary::new();
            }
            Some(size)
        } else {
            None
        };
        let column_design = if kind.is_column() {
            let Some(design) = input
                .get("column_design")
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .and_then(|v| parse_column_design(&v))
            else {
                return VarDictionary::new();
            };
            Some(design)
        } else {
            None
        };
        let mut pipe_ends = None;
        if kind == exa_protocol::EquipmentKind::Pipe {
            if let Some(ends) = input
                .get("pipe_ends")
                .and_then(|v| v.try_to::<VarArray>().ok())
            {
                if !ends.is_empty() {
                    if ends.len() != 2 {
                        return VarDictionary::new();
                    }
                    let faces: Option<Vec<u8>> = ends
                        .iter_shared()
                        .map(|v| v.try_to::<i32>().ok().and_then(|n| u8::try_from(n).ok()))
                        .collect();
                    let Some(faces) = faces else {
                        return VarDictionary::new();
                    };
                    if faces[0] >= faces[1] || faces[1] >= 6 {
                        return VarDictionary::new();
                    }
                    pipe_ends = Some([faces[0], faces[1]]);
                }
            }
        }
        let device = exa_protocol::Equipment {
            id: 0,
            revision: 0,
            kind,
            origin: [0; 3],
            axis,
            tank_size,
            column_design,
            pipe_ends,
            contents: vec![],
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            utility: kind.initial_utility(),
            opening: 1.0,
            pump_reversed: false,
            thermal: None,
            reading: None,
        };
        let mut result = equipment_dictionary(&self.session.model, &device);
        let boxes: VarArray = presentation::equipment_collision_boxes(&device)
            .iter()
            .map(|b| vdict! { "min" => vector(b.min), "max" => vector(b.max) }.to_variant())
            .collect();
        result.set("collision_boxes", &boxes);
        result.set("nozzle_length", presentation::tank_nozzle_length_m(&device));
        result
    }

    #[func]
    #[allow(clippy::too_many_arguments)]
    fn configure_thermal(
        &mut self,
        id: i64,
        revision: i64,
        mode: i32,
        duty_fraction: f64,
        target_temperature_k: f64,
        yaw: f32,
        pitch: f32,
    ) -> bool {
        let mode = match mode {
            0 => exa_protocol::HeatControlMode::Off,
            1 => exa_protocol::HeatControlMode::Manual,
            2 => exa_protocol::HeatControlMode::OutletTemperature,
            _ => return false,
        };
        if id <= 0
            || revision < 0
            || !duty_fraction.is_finite()
            || !(0.0..=1.0).contains(&duty_fraction)
            || !target_temperature_k.is_finite()
            || !(250.0..=600.0).contains(&target_temperature_k)
        {
            return false;
        }
        self.session
            .configure_equipment(exa_protocol::EquipmentCommand::ConfigureThermal {
                id: id as u64,
                revision: revision as u64,
                yaw,
                pitch,
                settings: exa_protocol::ThermalSettings {
                    mode,
                    duty_fraction,
                    target_temperature_k,
                },
            })
    }

    #[func]
    fn equipment_target(&self, yaw: f32, pitch: f32) -> VarDictionary {
        self.session
            .equipment_target(yaw, pitch)
            .map_or_else(VarDictionary::new, |device| {
                equipment_dictionary(&self.session.model, device)
            })
    }

    #[func]
    fn equipment_preview(&self, yaw: f32, pitch: f32) -> VarDictionary {
        self.session.equipment_preview(yaw, pitch).map_or_else(
            VarDictionary::new,
            |(device, reason)| {
                let mut result = equipment_dictionary(&self.session.model, &device);
                result.set("valid", reason.is_empty());
                result.set("reason", reason);
                result
            },
        )
    }

    #[func]
    fn tank_build_spec(&self) -> VarDictionary {
        let Some(kind) = self
            .session
            .selected_equipment()
            .filter(|kind| is_tank(*kind))
        else {
            return VarDictionary::new();
        };
        let size = self.session.tank_size;
        vdict! { "name" => self.session.model.item_label(kind.item_id()), "diameter" => i32::from(size.diameter), "height" => i32::from(size.height) }
    }

    #[func]
    fn set_tank_build_spec(&mut self, diameter: i32, height: i32) -> bool {
        let (Ok(diameter), Ok(height)) = (u8::try_from(diameter), u8::try_from(height)) else {
            return false;
        };
        let size = exa_protocol::TankSize { diameter, height };
        if !size.valid() || self.tank_build_spec().is_empty() {
            return false;
        }
        self.session.tank_size = size;
        true
    }

    #[func]
    fn tank_build_capacity(&self, diameter: i32, height: i32) -> f64 {
        let (Ok(diameter), Ok(height)) = (u8::try_from(diameter), u8::try_from(height)) else {
            return 0.0;
        };
        let size = exa_protocol::TankSize { diameter, height };
        if size.valid() {
            presentation::tank_capacity_for_size(size)
        } else {
            0.0
        }
    }

    #[func]
    fn tank_geometry(&self, kind: i32, diameter: i32, height: i32) -> VarDictionary {
        let (Ok(diameter), Ok(height)) = (u8::try_from(diameter), u8::try_from(height)) else {
            return VarDictionary::new();
        };
        let size = exa_protocol::TankSize { diameter, height };
        let Some(kind) = equipment_kind(kind).filter(|kind| is_tank(*kind)) else {
            return VarDictionary::new();
        };
        if !size.valid() {
            return VarDictionary::new();
        }
        geometry(presentation::equipment_shape_sized(kind, 0, Some(size)))
    }

    #[func]
    fn check_assembly(&mut self, id: i64, revision: i64, yaw: f32, pitch: f32) {
        if id > 0 && revision >= 0 {
            self.session
                .check_assembly(id as u64, revision as u64, yaw, pitch);
        }
    }

    #[func]
    fn clear_assembly(&mut self) {
        self.session.clear_assembly();
    }

    #[func]
    fn assembly_report(&self) -> VarDictionary {
        let Some(report) = self.session.assembly_report() else {
            return vdict! { "pending" => self.session.assembly_pending() };
        };
        let lines: VarArray = report.lines.iter().map(|line| vdict! {
            "port" => i32::from(line.port), "tank_id" => line.tank_id.unwrap_or(0) as i64,
            "pump_id" => line.pump_id.unwrap_or(0) as i64, "valve_id" => line.valve_id.unwrap_or(0) as i64,
            "valid" => line.valid, "message" => line.message.as_str()
        }.to_variant()).collect();
        vdict! { "pending" => false, "request_id" => report.request_id as i64, "master_id" => report.master_id as i64,
        "status" => match report.status { exa_protocol::AssemblyStatus::Complete => "complete", exa_protocol::AssemblyStatus::Incomplete => "incomplete", exa_protocol::AssemblyStatus::Stale => "stale", exa_protocol::AssemblyStatus::Rejected => "rejected" },
        "message" => report.message.as_str(), "lines" => &lines }
    }

    #[func]
    fn equipment_geometry(&self, kind: i32, axis: i32) -> VarDictionary {
        let Some(kind) = equipment_kind(kind) else {
            return VarDictionary::new();
        };
        if !(0..i32::from(kind.axis_count())).contains(&axis) {
            return VarDictionary::new();
        }
        geometry(presentation::equipment_shape(kind, axis as u8))
    }

    #[func]
    fn pipe_geometry(&self, axis: i32, first: i32, second: i32) -> VarDictionary {
        if !(0..=2).contains(&axis)
            || !(0..6).contains(&first)
            || !(0..6).contains(&second)
            || first >= second
        {
            return VarDictionary::new();
        }
        geometry(presentation::equipment_shape_with_ends(
            exa_protocol::EquipmentKind::Pipe,
            axis as u8,
            Some([first as u8, second as u8]),
        ))
    }
}
