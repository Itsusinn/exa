//! Plan line flows on the snapshot and apply their material and energy changes in order.
use super::*;

pub(super) fn plan_line(
    ds: &[Equipment],
    states: &[Option<State>],
    line: &Line,
    dt: f64,
) -> Result<Option<Transfer>, String> {
    let r = resistance(ds, &line.passages)?;
    if r.blocked {
        return Ok(None);
    }
    let rho_a = density(ds, states, line.a)
        .or_else(|| density(ds, states, line.b))
        .unwrap_or(WATER_DENSITY_KG_M3);
    let rho_b = density(ds, states, line.b)
        .or_else(|| density(ds, states, line.a))
        .unwrap_or(rho_a);
    let base = port_pressure(ds, states, line.a, rho_a) - port_pressure(ds, states, line.b, rho_b)
        + r.head;
    let drive = hydrostatic_drive(base, rho_a, rho_b, port_y(ds, line.a) - port_y(ds, line.b))?;
    let Some(q) = r.flow(drive) else {
        return Ok(None);
    };
    let (from, to, ps) = if q > 0.0 {
        (line.a, line.b, line.passages.clone())
    } else {
        let mut ps = line.passages.clone();
        ps.reverse();
        for p in &mut ps {
            p.entry = ports(&ds[p.device])
                .into_iter()
                .find(|port| usize::from(port.circuit) == p.side && usize::from(port.id) != p.entry)
                .ok_or("missing reverse passage")?
                .id as usize;
            p.direction = -p.direction;
        }
        (line.b, line.a, ps)
    };
    transfer(ds, states, from, to, q.abs() * dt, dt, r.head, ps, false)
}

pub(super) fn apply(
    ds: &mut [Equipment],
    transfers: Vec<Transfer>,
    reported_dt: f64,
) -> Result<(f64, Vec<f64>), String> {
    let mut rates = vec![0.0; ds.len()];
    let mut work = 0.0;
    for t in transfers {
        let p = t.packet;
        let before_pe = potential(&ds[p.from]) + potential(&ds[p.to]);
        for (i, sign) in [(p.from, -1.0), (p.to, 1.0)] {
            if p.water > 0.0 {
                let n = water_moles(&ds[i]) + sign * p.water;
                if n < 0.0 {
                    return Err("depleted water inventory".into());
                }
                ds[i].contents = if n == 0.0 {
                    vec![]
                } else {
                    vec![MaterialAmount {
                        material: WATER_MATERIAL.into(),
                        moles: n,
                    }]
                };
            } else {
                let mut n = thermo::amounts_from_materials(&ds[i].contents)?;
                for (amount, moved) in n.iter_mut().zip(p.amounts) {
                    *amount += sign * moved;
                    if *amount < 0.0 {
                        return Err("depleted hydrocarbon component".into());
                    }
                }
                ds[i].contents = thermo::materials_from_amounts(n);
            }
        }
        ds[p.from].internal_energy_j -= p.base_h;
        ds[p.to].internal_energy_j +=
            p.h + p.work + before_pe - potential(&ds[p.from]) - potential(&ds[p.to]);
        work += p.work;
        let rate = t.volume_m3 / reported_dt;
        rates[p.from] -= rate;
        rates[p.to] += rate;
        for pass in p.inline {
            rates[pass.device] += rate * f64::from(pass.direction);
        }
    }
    Ok((work, rates))
}
