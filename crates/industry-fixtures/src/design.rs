use exa_model::{DistillationResult, DistillationSpec, DistillationStage};

/// A synthetic, shape-valid report for delivery and display tests.
/// Physical balance tests must obtain their streams from the solver.
pub fn design_result() -> DistillationResult {
    let spec = DistillationSpec::default();
    let stages = (1..=spec.trays + 1)
        .map(|number| DistillationStage {
            number,
            temperature_k: 330.,
            liquid_butane_fraction: 0.4,
            vapor_butane_fraction: 0.6,
            liquid_mol_s: 2.,
            vapor_mol_s: 1.,
        })
        .collect();
    DistillationResult {
        spec,
        stages,
        distillate_mol_s: 0.5,
        bottoms_mol_s: 0.5,
        distillate_butane_fraction: 0.9,
        bottoms_butane_fraction: 0.1,
        condenser_temperature_k: 320.,
        condenser_duty_w: 15.,
        reboiler_duty_w: 30.,
        max_component_residual_mol_s: 1e-11,
        max_energy_residual_w: 1e-8,
        max_equilibrium_residual: 1e-10,
        iterations: 4,
    }
}
