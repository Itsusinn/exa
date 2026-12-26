//! Port geometry for one inspection. Each report decides which devices end a line.
use super::{BTreeMap, Equipment, EquipmentPort};
use exa_simulation::equipment::{connected, ports};

fn key(port: EquipmentPort) -> [i32; 3] {
    port.position.map(|v| (v * 2.0).round() as i32)
}

pub(super) struct Connections<'a> {
    pub(super) devices: &'a BTreeMap<u64, Equipment>,
    by_device: BTreeMap<u64, Vec<EquipmentPort>>,
    by_position: BTreeMap<[i32; 3], Vec<(u64, EquipmentPort)>>,
}

impl<'a> Connections<'a> {
    pub(super) fn new(devices: &'a BTreeMap<u64, Equipment>) -> Self {
        let mut by_device = BTreeMap::new();
        let mut by_position: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (&id, device) in devices {
            let ports = ports(device);
            for &port in &ports {
                by_position
                    .entry(key(port))
                    .or_default()
                    .push((device.id, port));
            }
            by_device.insert(id, ports);
        }
        Self {
            devices,
            by_device,
            by_position,
        }
    }

    pub(super) fn ports(&self, id: u64) -> &[EquipmentPort] {
        &self.by_device[&id]
    }

    pub(super) fn port(&self, id: u64, port: u8) -> Option<EquipmentPort> {
        self.by_device
            .get(&id)?
            .iter()
            .copied()
            .find(|p| p.id == port)
    }

    pub(super) fn neighbors(
        &self,
        (id, port): (u64, EquipmentPort),
    ) -> impl Iterator<Item = (u64, EquipmentPort)> + '_ {
        self.by_position
            .get(&key(port))
            .into_iter()
            .flatten()
            .copied()
            .filter(move |&(other, candidate)| other != id && connected(port, candidate))
    }

    pub(super) fn neighbor(
        &self,
        current: (u64, EquipmentPort),
    ) -> Result<(u64, EquipmentPort), &'static str> {
        let mut neighbors = self.neighbors(current);
        let next = neighbors.next().ok_or("断管或接口未连接")?;
        if neighbors.next().is_some() {
            return Err("同口存在歧义连接");
        }
        Ok(next)
    }

    pub(super) fn exit(
        &self,
        id: u64,
        entry: EquipmentPort,
    ) -> Result<EquipmentPort, &'static str> {
        let mut exits = self
            .ports(id)
            .iter()
            .filter(|p| p.circuit == entry.circuit && p.id != entry.id);
        match (exits.next(), exits.next()) {
            (Some(&exit), None) => Ok(exit),
            _ => Err("流道出口不唯一"),
        }
    }
}

pub(super) fn pump_matches(device: &Equipment, entry: EquipmentPort, upstream: bool) -> bool {
    // An upstream walk enters through the pump's discharge port.
    entry.id == u8::from(upstream != device.pump_reversed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_requires_one_other_port_on_the_same_circuit() {
        let devices = exa_industry_fixtures::reflux([0, 10, 0]);
        let graph = Connections::new(&devices);
        let exit = |id, port| graph.exit(id, graph.port(id, port).unwrap()).map(|p| p.id);
        // The condenser and reboiler each have an isolated utility circuit.
        assert_eq!(exit(3, 0), Ok(1));
        assert_eq!(exit(3, 3), Ok(2));
        assert_eq!(exit(7, 3), Ok(4));
        // A column nozzle has no peer. A tee and a reboiler process inlet have two.
        for id in [1, 5, 7] {
            assert_eq!(exit(id, 0), Err("流道出口不唯一"));
        }
    }
}
