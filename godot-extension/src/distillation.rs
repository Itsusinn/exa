use super::{
    equipment::{equipment_kind, equipment_kind_id},
    terrain::geometry,
    GameBridge,
};
use exa_client::presentation;
use godot::prelude::*;

#[godot_api(secondary)]
impl GameBridge {
    #[func]
    fn open_distillation(&mut self) -> bool {
        self.session.open_distillation()
    }

    #[func]
    fn validate_column_design(&self, input: VarDictionary) -> bool {
        parse_column_design(&input).is_some()
    }

    #[func]
    fn use_column_design(&mut self, input: VarDictionary) -> bool {
        let Some(design) = parse_column_design(&input) else {
            return false;
        };
        self.session.column_design = Some(design);
        true
    }

    #[func]
    fn column_build_design(&self) -> VarDictionary {
        self.session
            .column_design
            .as_ref()
            .map_or_else(VarDictionary::new, column_design_dictionary)
    }

    #[func]
    fn column_selected(&self) -> bool {
        self.session
            .selected_equipment()
            .is_some_and(exa_protocol::EquipmentKind::is_column)
    }

    #[func]
    fn column_build_kind(&self) -> i32 {
        self.session
            .selected_equipment()
            .filter(|kind| kind.is_column())
            .map_or(-1, equipment_kind_id)
    }

    #[func]
    fn column_geometry(&self, kind: i32, input: VarDictionary) -> VarDictionary {
        let Some(kind) = equipment_kind(kind).filter(|kind| kind.is_column()) else {
            return VarDictionary::new();
        };
        let Some(design) = parse_column_design(&input) else {
            return VarDictionary::new();
        };
        geometry(presentation::equipment_shape_configured(
            kind,
            0,
            None,
            Some(&design),
        ))
    }

    #[func]
    fn close_distillation(&mut self) {
        self.session.close_distillation();
    }

    #[func]
    fn cancel_distillation(&mut self) {
        self.session.cancel_distillation();
    }

    #[func]
    fn distillation_defaults(&self) -> VarDictionary {
        distillation_spec_dictionary(&exa_protocol::DistillationSpec::default())
    }

    #[func]
    fn calculate_distillation(&mut self, input: VarDictionary) -> bool {
        let spec = (|| -> Option<exa_protocol::DistillationSpec> {
            Some(exa_protocol::DistillationSpec {
                trays: u8::try_from(input.get("trays")?.try_to::<i32>().ok()?).ok()?,
                feed_tray: u8::try_from(input.get("feed_tray")?.try_to::<i32>().ok()?).ok()?,
                feed_mol_s: input.get("feed_mol_s")?.try_to::<f64>().ok()?,
                butane_fraction: input.get("butane_fraction")?.try_to::<f64>().ok()?,
                feed_temperature_k: input.get("feed_temperature_k")?.try_to::<f64>().ok()?,
                pressure_pa: input.get("pressure_pa")?.try_to::<f64>().ok()?,
                reflux_ratio: input.get("reflux_ratio")?.try_to::<f64>().ok()?,
                distillate_fraction: input.get("distillate_fraction")?.try_to::<f64>().ok()?,
            })
        })();
        spec.is_some_and(|spec| self.session.calculate_distillation(spec))
    }

    #[func]
    fn distillation_state(&self) -> VarDictionary {
        let mut state = vdict! {"open" => self.session.distillation_open(),
        "pending" => self.session.distillation_pending(),
        "local_message" => self.session.distillation_message.as_str()};
        if let Some(spec) = self.session.distillation_spec() {
            state.set("submitted_spec", &distillation_spec_dictionary(spec));
        }
        let Some(reply) = self.session.distillation_reply() else {
            return state;
        };
        state.set("request_id", reply.request_id as i64);
        state.set(
            "status",
            match reply.status {
                exa_protocol::DistillationStatus::Running => "running",
                exa_protocol::DistillationStatus::Completed => "completed",
                exa_protocol::DistillationStatus::Cancelled => "cancelled",
                exa_protocol::DistillationStatus::Rejected => "rejected",
                exa_protocol::DistillationStatus::Failed => "failed",
            },
        );
        state.set("message", reply.message.as_str());
        if let Some(result) = &reply.result {
            let stages: VarArray = result
                .stages
                .iter()
                .map(|s| {
                    vdict! {
                        "number" => i32::from(s.number), "temperature_k" => s.temperature_k,
                        "liquid_butane_fraction" => s.liquid_butane_fraction,
                        "vapor_butane_fraction" => s.vapor_butane_fraction,
                        "liquid_mol_s" => s.liquid_mol_s, "vapor_mol_s" => s.vapor_mol_s,
                    }
                    .to_variant()
                })
                .collect();
            state.set(
                "result",
                &vdict! {"spec" => &distillation_spec_dictionary(&result.spec),
                "stages" => &stages, "distillate_mol_s" => result.distillate_mol_s,
                "bottoms_mol_s" => result.bottoms_mol_s,
                "distillate_butane_fraction" => result.distillate_butane_fraction,
                "bottoms_butane_fraction" => result.bottoms_butane_fraction,
                "condenser_temperature_k" => result.condenser_temperature_k,
                "condenser_duty_w" => result.condenser_duty_w,
                "reboiler_duty_w" => result.reboiler_duty_w,
                "max_component_residual_mol_s" => result.max_component_residual_mol_s,
                "max_energy_residual_w" => result.max_energy_residual_w,
                "max_equilibrium_residual" => result.max_equilibrium_residual,
                "iterations" => i64::from(result.iterations)},
            );
        }
        state
    }
}

fn distillation_spec_dictionary(spec: &exa_protocol::DistillationSpec) -> VarDictionary {
    vdict! { "trays" => i32::from(spec.trays), "feed_tray" => i32::from(spec.feed_tray),
    "feed_mol_s" => spec.feed_mol_s, "butane_fraction" => spec.butane_fraction,
    "feed_temperature_k" => spec.feed_temperature_k, "pressure_pa" => spec.pressure_pa,
    "reflux_ratio" => spec.reflux_ratio, "distillate_fraction" => spec.distillate_fraction }
}

pub(super) fn column_design_dictionary(design: &exa_protocol::ColumnDesign) -> VarDictionary {
    vdict! {"diameter" => i32::from(design.diameter), "thermo_revision" => design.thermo_revision.as_str(), "spec" => &distillation_spec_dictionary(&design.spec)}
}

pub(super) fn parse_column_design(input: &VarDictionary) -> Option<exa_protocol::ColumnDesign> {
    if input.len() != 3 {
        return None;
    }
    let diameter = column_number(input.get("diameter")?)?;
    let spec = input.get("spec")?.try_to::<VarDictionary>().ok()?;
    if spec.len() != 8 || diameter.fract() != 0.0 || !(2.0..=6.0).contains(&diameter) {
        return None;
    }
    let number = |key: &str| column_number(spec.get(key)?);
    let trays = number("trays")?;
    let feed = number("feed_tray")?;
    if trays.fract() != 0.0
        || feed.fract() != 0.0
        || !(2.0..=12.0).contains(&trays)
        || !(1.0..=trays).contains(&feed)
    {
        return None;
    }
    let design = exa_protocol::ColumnDesign {
        diameter: diameter as u8,
        thermo_revision: input
            .get("thermo_revision")?
            .try_to::<GString>()
            .ok()?
            .to_string(),
        spec: exa_protocol::DistillationSpec {
            trays: trays as u8,
            feed_tray: feed as u8,
            feed_mol_s: number("feed_mol_s")?,
            butane_fraction: number("butane_fraction")?,
            feed_temperature_k: number("feed_temperature_k")?,
            pressure_pa: number("pressure_pa")?,
            reflux_ratio: number("reflux_ratio")?,
            distillate_fraction: number("distillate_fraction")?,
        },
    };
    design.valid().then_some(design)
}

fn column_number(value: Variant) -> Option<f64> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|n| n as f64))
        .filter(|n| n.is_finite())
}
