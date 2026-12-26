//! Bounded, request-only inspection of heat units and column external connections.
//! This is a construction report, never a condition for process execution.
use connections::{pump_matches, Connections};
use exa_protocol::{
    AssemblyLine, AssemblyReport, AssemblyStatus, Equipment, EquipmentKind, TankSize, MAX_EQUIPMENT,
};
use exa_simulation::equipment::EquipmentPort;
use std::collections::{BTreeMap, BTreeSet};

mod connections;
mod reflux;

/// Only built structure affects report validity; running material/control readings do not.
#[derive(Clone, Debug, PartialEq)]
pub struct Structure {
    id: u64,
    kind: EquipmentKind,
    origin: [i32; 3],
    axis: u8,
    ends: Option<[u8; 2]>,
    size: Option<TankSize>,
    reversed: bool,
    design: Option<exa_protocol::ColumnDesign>,
}
pub fn structure(devices: &BTreeMap<u64, Equipment>) -> Vec<Structure> {
    devices
        .values()
        .filter(|d| d.kind != EquipmentKind::PipeRack)
        .map(|d| Structure {
            id: d.id,
            kind: d.kind,
            origin: d.origin,
            axis: d.axis,
            ends: d.pipe_ends,
            size: d.tank_size,
            design: d.column_design.clone(),
            reversed: d.kind == EquipmentKind::Pump && d.pump_reversed,
        })
        .collect()
}

pub fn inspect(
    devices: &BTreeMap<u64, Equipment>,
    master_id: u64,
    request_id: u64,
) -> AssemblyReport {
    let master = devices.get(&master_id);
    if master.is_some_and(|d| d.kind == EquipmentKind::RefluxColumn) {
        return reflux::inspect(devices, master_id, request_id);
    }
    let master =
        master.filter(|d| matches!(d.kind, EquipmentKind::HeatExchanger | EquipmentKind::Column));
    let mut report = AssemblyReport {
        request_id,
        master_id,
        master_kind: master.map_or(EquipmentKind::HeatExchanger, |d| d.kind),
        status: AssemblyStatus::Rejected,
        lines: vec![],
        message: "请选择双流换热器或蒸馏塔。".into(),
    };
    let Some(master) = master else {
        return report;
    };
    let column = master.kind == EquipmentKind::Column;
    if devices.len() > MAX_EQUIPMENT {
        report.message = "设备数量超过检查上限。".into();
        return report;
    }
    let graph = Connections::new(devices);
    let mut used = BTreeSet::new();
    for &start in graph.ports(master_id) {
        report
            .lines
            .push(inspect_line(&graph, master_id, start, column, &mut used));
    }
    check_tanks(devices, &mut report.lines, column);
    report.status = if report.lines.len() == (if column { 3 } else { 4 })
        && report.lines.iter().all(|l| l.valid)
    {
        AssemblyStatus::Complete
    } else {
        AssemblyStatus::Incomplete
    };
    report.message = if column {
        "蒸馏塔三罐外部接管检查；不代表完整冷凝、回流、再沸装置或运行性能。".into()
    } else {
        "四罐双流换热单元：A0/B0 为进料，各需一泵一阀；A1/B1 为出料。仅检查结构。".into()
    };
    report
}

fn inspect_line(
    graph: &Connections<'_>,
    master_id: u64,
    start: EquipmentPort,
    column: bool,
    used: &mut BTreeSet<u64>,
) -> AssemblyLine {
    let mut line = AssemblyLine {
        port: start.id,
        tank_id: None,
        pump_id: None,
        valve_id: None,
        valid: false,
        message: String::new(),
    };
    let mut current = (master_id, start);
    let mut visited = BTreeSet::from([master_id]);
    let inlet = if column {
        start.id == 0
    } else {
        start.id.is_multiple_of(2)
    };
    let mut faults = Vec::new();
    for _ in 0..MAX_EQUIPMENT {
        let (id, entry) = match graph.neighbor(current) {
            Ok(next) => next,
            Err(fault) => {
                faults.push(fault);
                break;
            }
        };
        if !visited.insert(id) {
            faults.push("管路形成回环或回接主设备");
            break;
        }
        if !used.insert(id) {
            faults.push("流道共用部件或储罐");
        }
        let device = &graph.devices[&id];
        match device.kind {
            EquipmentKind::Tank | EquipmentKind::Vessel => {
                if column && device.kind != EquipmentKind::Vessel {
                    faults.push("蒸馏塔外部连接需要密闭罐");
                }
                line.tank_id = Some(id);
                break;
            }
            EquipmentKind::Pipe => (),
            EquipmentKind::Pump => {
                if line.pump_id.replace(id).is_some() {
                    faults.push("一条线路存在多台泵");
                }
                if !pump_matches(device, entry, inlet) {
                    faults.push("泵方向错误");
                }
            }
            EquipmentKind::Valve => {
                if line.valve_id.replace(id).is_some() {
                    faults.push("一条线路存在多个阀门");
                }
            }
            _ => {
                faults.push("线路包含不支持的设备");
                break;
            }
        }
        match graph.exit(id, entry) {
            Ok(exit) => current = (id, exit),
            Err(fault) => {
                faults.push(fault);
                break;
            }
        }
    }
    if line.tank_id.is_none() {
        faults.push("缺少独立储罐");
    }
    if inlet && line.pump_id.is_none() {
        faults.push("进料线缺泵");
    }
    if (inlet || column) && line.valve_id.is_none() {
        faults.push(if inlet {
            "进料线缺阀门"
        } else {
            "产品线缺阀门"
        });
    }
    faults.sort_unstable();
    faults.dedup();
    line.valid = faults.is_empty();
    line.message = if line.valid {
        "部件与连线齐全".into()
    } else {
        faults.join("；")
    };
    while line.message.len() > 256 {
        line.message.pop();
    }
    line
}

fn check_tanks(devices: &BTreeMap<u64, Equipment>, lines: &mut [AssemblyLine], column: bool) {
    // Mark both sides of a shared reservoir, not only the later traversal.
    for i in 0..lines.len() {
        if lines[i].tank_id.is_some()
            && lines
                .iter()
                .enumerate()
                .any(|(j, line)| j != i && line.tank_id == lines[i].tank_id)
        {
            lines[i].valid = false;
            lines[i].message = "每条线路必须连接独立储罐。".into();
        }
    }
    if column {
        return;
    }
    for circuit in lines.chunks_exact_mut(2) {
        let (Some(left), Some(right)) = (circuit[0].tank_id, circuit[1].tank_id) else {
            continue;
        };
        if devices[&left].kind != devices[&right].kind {
            for line in circuit {
                line.valid = false;
                line.message = "同一流道不能混接常压水罐与烃密闭罐。".into();
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn device(id: u64, kind: EquipmentKind, origin: [i32; 3]) -> Equipment {
        Equipment {
            id,
            revision: 0,
            kind,
            origin,
            axis: 0,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            contents: vec![],
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            utility: None,
            opening: 1.0,
            pump_reversed: false,
            thermal: kind.has_thermal_control().then(Default::default),
            reading: None,
        }
    }
    pub(crate) fn unit() -> BTreeMap<u64, Equipment> {
        let mut ds = BTreeMap::from([(1, device(1, EquipmentKind::HeatExchanger, [0, 1, 0]))]);
        for (port, z) in [(0, 0), (2, 2)] {
            let base = 10 + port * 10;
            for (offset, kind, x) in [
                (0, EquipmentKind::Tank, -5),
                (1, EquipmentKind::Pump, -3),
                (2, EquipmentKind::Valve, -2),
                (3, EquipmentKind::Pipe, -1),
            ] {
                ds.insert(base + offset, device(base + offset, kind, [x, 1, z]));
            }
            ds.insert(base + 4, device(base + 4, EquipmentKind::Pipe, [2, 1, z]));
            ds.insert(base + 5, device(base + 5, EquipmentKind::Tank, [3, 1, z]));
        }
        ds
    }
    #[test]
    fn complete_unit_and_missing_direction_and_unsupported_parts() {
        let mut ds = unit();
        assert_eq!(inspect(&ds, 1, 1).status, AssemblyStatus::Complete);
        ds.get_mut(&15).unwrap().kind = EquipmentKind::Vessel;
        assert!(
            inspect(&ds, 1, 1).lines[1].message.contains("混接"),
            "Missing mixed connection warning"
        );
        ds.get_mut(&15).unwrap().kind = EquipmentKind::Tank;
        ds.get_mut(&11).unwrap().pump_reversed = true;
        let report = inspect(&ds, 1, 2);
        assert!(report.valid());
        assert!(
            report.lines[0].message.contains("方向"),
            "Missing direction warning"
        );
        ds.remove(&12);
        assert!(
            inspect(&ds, 1, 3).lines[0].message.contains("断管"),
            "Missing broken pipe warning"
        );
        ds.insert(12, device(12, EquipmentKind::Pipe, [-2, 1, 0]));
        assert!(
            inspect(&ds, 1, 4).lines[0].message.contains("缺阀门"),
            "Missing valve requirement"
        );
        ds.remove(&11);
        ds.insert(12, device(12, EquipmentKind::HeatExchanger, [-3, 1, 0]));
        assert!(
            inspect(&ds, 1, 5).lines[0].message.contains("不支持"),
            "Missing unsupported component warning"
        );
    }
    #[test]
    fn column_external_lines_require_three_vessels_valves_and_feed_direction() {
        let mut column = device(1, EquipmentKind::Column, [0, 10, 0]);
        let mut design = exa_protocol::ColumnDesign::default();
        design.spec.trays = 2;
        design.spec.feed_tray = 1;
        column.column_design = Some(design);
        let mut ds = BTreeMap::from([(1, column)]);
        for (id, kind, origin) in [
            (10, EquipmentKind::Vessel, [-5, 12, 0]),
            (11, EquipmentKind::Pump, [-3, 12, 0]),
            (12, EquipmentKind::Valve, [-2, 12, 0]),
            (13, EquipmentKind::Pipe, [-1, 12, 0]),
            (20, EquipmentKind::Valve, [2, 13, 0]),
            (21, EquipmentKind::Vessel, [3, 13, 0]),
            (30, EquipmentKind::Valve, [2, 10, 0]),
            (31, EquipmentKind::Vessel, [3, 10, 0]),
        ] {
            ds.insert(id, device(id, kind, origin));
        }
        let complete = inspect(&ds, 1, 1);
        assert!(complete.valid());
        assert_eq!(complete.status, AssemblyStatus::Complete);
        assert_eq!(complete.lines.len(), 3);

        ds.get_mut(&20).unwrap().kind = EquipmentKind::Pipe;
        let report = inspect(&ds, 1, 2);
        assert_eq!(report.status, AssemblyStatus::Incomplete);
        assert!(
            report.lines[1].message.contains("缺阀门"),
            "Missing column valve requirement"
        );
        ds.get_mut(&20).unwrap().kind = EquipmentKind::Valve;
        ds.get_mut(&11).unwrap().pump_reversed = true;
        let report = inspect(&ds, 1, 3);
        assert_eq!(report.status, AssemblyStatus::Incomplete);
        assert!(
            report.lines[0].message.contains("方向"),
            "Missing feed direction warning"
        );
        ds.get_mut(&11).unwrap().pump_reversed = false;
        ds.get_mut(&31).unwrap().kind = EquipmentKind::Tank;
        let report = inspect(&ds, 1, 4);
        assert_eq!(report.status, AssemblyStatus::Incomplete);
        assert!(
            report.lines[2].message.contains("密闭罐"),
            "Missing sealed tank requirement"
        );

        // Join the two product lines vertically back to the same column.
        ds.remove(&21);
        ds.remove(&31);
        for (id, y, ends) in [
            (40, 13, [0, 2]),
            (41, 12, [2, 3]),
            (42, 11, [2, 3]),
            (43, 10, [0, 3]),
        ] {
            let mut pipe = device(id, EquipmentKind::Pipe, [3, y, 0]);
            pipe.pipe_ends = Some(ends);
            ds.insert(id, pipe);
        }
        let report = inspect(&ds, 1, 5);
        assert_eq!(report.status, AssemblyStatus::Incomplete);
        assert!(
            report.lines[1].message.contains("回环"),
            "Missing line 2 loop warning"
        );
        assert!(
            report.lines[2].message.contains("回环"),
            "Missing line 3 loop warning"
        );
    }
    #[test]
    fn structure_ignores_process_facts_but_tracks_geometry_and_direction() {
        let mut ds = unit();
        let old = structure(&ds);
        ds.get_mut(&10).unwrap().internal_energy_j = 123.0;
        ds.get_mut(&11).unwrap().enabled = true;
        ds.get_mut(&12).unwrap().opening = 0.4;
        ds.get_mut(&1).unwrap().revision += 1;
        assert_eq!(old, structure(&ds));
        ds.get_mut(&10).unwrap().tank_size = Some(TankSize {
            diameter: 3,
            height: 5,
        });
        assert_ne!(old, structure(&ds));
    }
    #[test]
    fn only_opposing_ports_count_towards_unique_neighbors() {
        let mut ds = unit();
        let complete = inspect(&ds, 1, 1);
        // Deliberate overlap puts a second outward normal on the same face.
        ds.insert(40, device(40, EquipmentKind::Pipe, [0, 1, 0]));
        assert_eq!(inspect(&ds, 1, 1), complete);
        ds.insert(41, device(41, EquipmentKind::Pipe, [-1, 1, 0]));
        let ambiguous = inspect(&ds, 1, 1);
        assert_eq!(ambiguous.status, AssemblyStatus::Incomplete);
        assert_eq!(&ambiguous.lines[1..], &complete.lines[1..]);
        assert_eq!(
            ambiguous.lines[0].message,
            "同口存在歧义连接；缺少独立储罐；进料线缺泵；进料线缺阀门"
        );
        ds.remove(&13);
        ds.remove(&41);
        let missing = inspect(&ds, 1, 1);
        assert_eq!(&missing.lines[1..], &complete.lines[1..]);
        assert_eq!(
            missing.lines[0].message,
            "断管或接口未连接；缺少独立储罐；进料线缺泵；进料线缺阀门"
        );
    }

    #[test]
    fn shared_outlet_tank_marks_both_lines_before_mixed_circuit_override() {
        let mut ds = unit();
        ds.remove(&35);
        for (id, x, z, ends) in [
            (40, 3, 2, [0, 1]),
            (41, 4, 2, [0, 1]),
            (42, 5, 2, [0, 4]),
            (43, 5, 1, [4, 5]),
            (44, 5, 0, [0, 5]),
        ] {
            let mut pipe = device(id, EquipmentKind::Pipe, [x, 1, z]);
            pipe.pipe_ends = Some(ends);
            ds.insert(id, pipe);
        }
        let shared = inspect(&ds, 1, 1);
        assert!(shared.lines[0].valid && shared.lines[2].valid);
        for i in [1, 3] {
            assert_eq!(shared.lines[i].tank_id, Some(15));
            assert_eq!(shared.lines[i].message, "每条线路必须连接独立储罐。");
        }
        ds.get_mut(&30).unwrap().kind = EquipmentKind::Vessel;
        let mixed = inspect(&ds, 1, 2);
        assert_eq!(&mixed.lines[..2], &shared.lines[..2]);
        for i in [2, 3] {
            assert_eq!(
                mixed.lines[i].message,
                "同一流道不能混接常压水罐与烃密闭罐。"
            );
        }
    }

    #[test]
    fn ordinary_lines_keep_last_duplicate_and_check_outlet_pump_direction() {
        let mut ds = unit();
        ds.get_mut(&13).unwrap().kind = EquipmentKind::Pump;
        ds.get_mut(&14).unwrap().kind = EquipmentKind::Pump;
        let report = inspect(&ds, 1, 1);
        assert_eq!(report.lines[0].pump_id, Some(11));
        assert_eq!(report.lines[0].message, "一条线路存在多台泵");
        assert!(report.lines[1].valid);
        ds.get_mut(&14).unwrap().pump_reversed = true;
        assert_eq!(inspect(&ds, 1, 2).lines[1].message, "泵方向错误");
        ds.get_mut(&13).unwrap().kind = EquipmentKind::Valve;
        let report = inspect(&ds, 1, 3);
        assert_eq!(report.lines[0].valve_id, Some(12));
        assert_eq!(report.lines[0].message, "一条线路存在多个阀门");
    }

    #[test]
    fn repeated_tank_and_cycles_never_pass() {
        let mut ds = unit();
        // Connect the two exchanger A ports back through pipes without a reservoir.
        ds.remove(&10);
        ds.remove(&15);
        ds.get_mut(&13).unwrap().pipe_ends = Some([1, 3]);
        ds.get_mut(&14).unwrap().pipe_ends = Some([0, 3]);
        for (id, x, ends) in [
            (50, -1, [1, 2]),
            (51, 0, [0, 1]),
            (52, 1, [0, 1]),
            (53, 2, [0, 2]),
        ] {
            let mut d = device(id, EquipmentKind::Pipe, [x, 2, 0]);
            d.pipe_ends = Some(ends);
            ds.insert(id, d);
        }
        let report = inspect(&ds, 1, 1);
        assert_eq!(report.status, AssemblyStatus::Incomplete);
        assert!(
            report.lines[0].message.contains("回环"),
            "Missing line 1 loop warning"
        );
        assert!(!report.lines[0].message.contains("共用"));
        assert_eq!(
            report.lines[1].message,
            "流道共用部件或储罐；管路形成回环或回接主设备；缺少独立储罐"
        );
        assert!(report.lines[2].valid && report.lines[3].valid);
    }
}
