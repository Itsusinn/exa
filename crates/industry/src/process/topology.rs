//! Physical port connections and ID-ordered connected components.
use super::solver::{self, RouteCache};
use super::FlowStep;
use exa_model::geometry::ports;
use exa_model::{Equipment, EquipmentGeometry, MAX_EQUIPMENT};
use std::collections::BTreeMap;

/// Indexed by device, then port. A connected port stores its peer device and port.
pub(super) type Links = Vec<Vec<Option<(usize, usize)>>>;
pub(super) fn links(devices: &[Equipment]) -> Result<Links, String> {
    let mut endpoints = BTreeMap::<[i32; 3], Vec<(usize, usize, [i32; 3])>>::new();
    let mut links: Links = Vec::with_capacity(devices.len());
    for (i, d) in devices.iter().enumerate() {
        let device_ports = ports(d);
        links.push(vec![None; device_ports.len()]);
        for (p, port) in device_ports.iter().enumerate() {
            endpoints
                .entry(port.position.map(|v| (v * 2.0).round() as i32))
                .or_default()
                .push((i, p, port.normal));
        }
    }
    for group in endpoints.values() {
        if group.len() > 2 {
            return Err("ambiguous port connection".into());
        }
        if let [a, b] = group.as_slice() {
            if a.0 == b.0 || a.2 != b.2.map(|v| -v) {
                return Err("invalid facing ports".into());
            }
            links[a.0][a.1] = Some((b.0, b.1));
            links[b.0][b.1] = Some((a.0, a.1));
        }
    }
    Ok(links)
}

#[derive(Clone, Debug)]
pub struct Group {
    ids: Vec<u64>,
    // Cache only port geometry. Controls and inventories come from each step.
    geometry: Vec<EquipmentGeometry>,
    connections: Links,
    // Trace paths in the worker, once per topology. An unsupported route
    // remains local to this group and does not invalidate other equipment.
    routes: RouteCache,
}

impl PartialEq for Group {
    fn eq(&self, other: &Self) -> bool {
        self.ids == other.ids
            && self.geometry == other.geometry
            && self.connections == other.connections
    }
}

impl Group {
    /// Members in the exact order required by [Self::solve].
    pub fn ids(&self) -> &[u64] {
        &self.ids
    }

    /// Check existing members only. A world owner must also account for
    /// newly added equipment that might join this component.
    pub fn matches_map(&self, devices: &BTreeMap<u64, Equipment>) -> bool {
        self.ids.iter().zip(&self.geometry).all(|(id, geometry)| {
            devices
                .get(id)
                .is_some_and(|d| d.id == *id && d.geometry() == *geometry)
        })
    }

    /// Evaluate one immutable group snapshot. Reject stale layouts and retain
    /// inventories with a diagnostic when the physical model cannot advance.
    pub fn solve(&self, batch: &[Equipment], dt: f64) -> Result<FlowStep, String> {
        solver::validate_step(batch.len(), dt)?;
        if batch.len() != self.ids.len()
            || batch
                .iter()
                .zip(&self.ids)
                .zip(&self.geometry)
                .any(|((d, id), geometry)| d.id != *id || !d.valid() || d.geometry() != *geometry)
        {
            return Err("invalid equipment or stale process topology".into());
        }
        Ok(self.routes.solve(batch, dt, &self.connections))
    }
}

/// Input is in stable ID order. Connection indices in a Group refer only to
/// that group's compact snapshot, even when the global IDs are interleaved.
pub fn topology(devices: &[Equipment]) -> Result<Vec<Group>, String> {
    if devices.len() > MAX_EQUIPMENT
        || devices.iter().any(|d| !d.valid())
        || devices.windows(2).any(|d| d[0].id >= d[1].id)
    {
        return Err("invalid equipment facts or unordered identity".into());
    }
    let mut connections = links(devices)?;
    let mut groups = Vec::new();
    let mut seen = vec![false; devices.len()];
    let mut local = vec![0; devices.len()];
    let mut group = Vec::new();
    for start in 0..devices.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        group.clear();
        group.push(start);
        let mut cursor = 0;
        while cursor < group.len() {
            for &(next, _) in connections[group[cursor]].iter().flatten() {
                if !seen[next] {
                    seen[next] = true;
                    group.push(next);
                }
            }
            cursor += 1;
        }
        group.sort_unstable();
        for (index, &global) in group.iter().enumerate() {
            local[global] = index;
        }
        groups.push(Group {
            ids: group.iter().map(|&i| devices[i].id).collect(),
            geometry: group.iter().map(|&i| devices[i].geometry()).collect(),
            connections: group
                .iter()
                .map(|&i| {
                    // Each row belongs to one component. Reuse its port storage.
                    let mut row = std::mem::take(&mut connections[i]);
                    for (peer, _) in row.iter_mut().flatten() {
                        *peer = local[*peer];
                    }
                    row
                })
                .collect(),
            routes: RouteCache::default(),
        });
    }
    Ok(groups)
}
