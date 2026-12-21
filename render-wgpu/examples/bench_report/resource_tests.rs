use super::*;
const EPOCH: u64 = 116_444_736_000_000_000;
const MEMORY: &str = "pid_7_luid_0x00000000_0x000000AB_phys_2";
const ENGINE: &str = "pid_7_luid_0x00000000_0x000000AB_phys_2_eng_1_engtype_Copy";

fn anchor(us: u64) -> Value {
    json!({"before_us":us,"after_us":us+1,"filetime_100ns":EPOCH+10*us})
}
fn fixture() -> (Value, Value) {
    let mut samples = Vec::new();
    for i in 0..7u64 {
        let us = 1000 + i * 75000;
        let ft = EPOCH + 10 * us;
        let local = ft + 288_000_000_000;
        let mut gpu = json!({"collected_filetime_100ns":local,"dedicated_bytes":{},"shared_bytes":{},"engines":{}});
        if (1..=5).contains(&i) {
            for k in ["dedicated_bytes", "shared_bytes"] {
                gpu[k][MEMORY] = json!({"first":5,"second":0,"multi":1,"status":0,"filetime_100ns":local,"percent":null});
            }
        }
        if (1..=4).contains(&i) {
            gpu["engines"][ENGINE] = json!({"first":7500*i,"second":ft,"multi":1,"status":1,"filetime_100ns":local,
                "percent":(i>1).then_some(1.0)});
        }
        samples.push(json!({"begin":anchor(us),"end":anchor(us+100),"errors":[],"index":i,
            "times":{"created_filetime_100ns":EPOCH+350,"exited_filetime_100ns":0,"user_100ns":i,"kernel_100ns":i},
            "memory":{"working_set_bytes":2,"private_bytes":1,"peak_working_set_bytes":3,"peak_pagefile_bytes":2},
            "gpu_state":(["no_instance","warmup","rate","rate","rate","memory_only","no_instance"][i as usize]),"gpu":gpu}));
    }
    let mut raw = json!({"window_pid":7,"interval_ms":75,"paths":counters::PATHS,
        "launch":anchor(30),"bound":anchor(40),"discovery":anchor(4000),"job_empty":anchor(490000),
        "trace":{"luid":"0x00000000_0x000000ab","setup_error":null,"unnamed_adapter_status":[],
            "setup_begin":anchor(10),"setup_end":anchor(20),"setup_cpu_100ns":0,"sampler_cpu_100ns":1,
            "final_times":{"created_filetime_100ns":EPOCH+350,"exited_filetime_100ns":EPOCH+4800000,"user_100ns":6,"kernel_100ns":8},
            "discarded_exit_overlap":null,"exit_seen":anchor(482000),"samples":samples}});
    let rec: Record = serde_json::from_value(raw.clone()).unwrap();
    raw["summary"] = validate(&rec).unwrap().0;
    let a = |us: u64| json!({"unix_us":us,"before_us":us,"after_us":us+2});
    let host = json!({"startup":a(5000),"load_begin":a(6000),"load_end":a(151050),"initialized":a(160000),
        "passes":[{"begin":a(170000),"end":a(390000),"closed":a(391000),"reset":a(392000)}],
        "finished":a(395000),"cleaned":a(405000)});
    (raw, host)
}

#[test]
fn variable_timer_weights_and_host_lifetime() {
    let (mut raw, mut host) = fixture();
    let rows = &mut raw["trace"]["samples"];
    let counter = &mut rows[4]["gpu"]["engines"][ENGINE];
    counter["second"] = json!(EPOCH + 2_610_000);
    counter["percent"] = json!(100.0 * 7500.0 / 350000.0);
    let v = report(Some(&raw), &host, true).unwrap();
    let engine = &v["observations"]["engines"][ENGINE];
    assert_eq!(engine["elapsed_100ns"], 1_850_000);
    assert_eq!(engine["weighted_percent"], 100.0 * 22500.0 / 1850000.0);
    host["startup"]["unix_us"] = json!(1);
    assert!(report(Some(&raw), &host, true).is_err());
}

#[test]
fn subsets_keep_the_whole_interval_or_none() -> Result<()> {
    let (raw, host) = fixture();
    let report = report_with(&raw, |start, end| {
        let (clock, stages) = alignment::stages(&host, true, start, end)?;
        let range = stages[5].safe_100ns;
        Ok((clock, stages, vec![range, None]))
    })?;
    let ranges = &report["ranges"];
    assert_eq!(
        ranges[0]["observations"],
        report["stages"][5]["observations"]
    );
    assert_eq!(ranges[0]["endpoints"], json!([4, 5]));
    assert_eq!(ranges[1]["observations"]["cpu"], Value::Null);
    assert_eq!(ranges[1]["observations"]["status"], "empty");
    Ok(())
}

#[test]
fn complete_intervals_only() {
    let (raw, host) = fixture();
    assert_eq!(report(None, &host, true).unwrap(), Value::Null);
    let v = report(Some(&raw), &host, true).unwrap();
    assert_eq!(v["summary"]["gpu_absent_indices"], json!([0, 5, 6]));
    assert_eq!(v["observations"]["cpu_intervals"], 6);
    assert_eq!(v["observations"]["gpu_intervals"], 3);
    assert_eq!(v["observations"]["engines"][ENGINE]["weighted_percent"], 1.);
    assert_eq!(v["unassigned"]["points"], json!([2]));
    assert_eq!(v["unassigned"]["intervals"], json!([1, 2, 3, 6]));
    assert_eq!(v["details"][2]["boundaries"], json!([2]));
    assert_eq!(v["stages"][5]["observations"]["gpu_intervals"], 1);
    assert_eq!(v["stages"][5]["observations"]["cpu_intervals"], 2);
    assert!(v["details"][5]["interval"]["engines"]
        .as_object()
        .unwrap()
        .is_empty());
}

#[test]
fn rejects_missing_duplicate_or_damaged_records() {
    let (raw, host) = fixture();
    for (path, value) in [
        ("/trace/samples/2/index", json!(1)),
        ("/trace/samples/2/times/user_100ns", json!(2.0)),
        ("/trace/samples/2/memory/peak_pagefile_bytes", json!(0)),
        ("/trace/samples/2/times/kernel_100ns", json!(0)),
        ("/trace/final_times/user_100ns", json!(u64::MAX)),
        (
            "/trace/samples/2/begin/filetime_100ns",
            json!(EPOCH + 1700000),
        ),
        ("/trace/samples/3/end/after_us", json!(u64::MAX)),
        ("/trace/luid", json!("0x00000000_0x000000ac")),
        ("/window_pid", json!(70)),
        ("/trace/samples/2/gpu_state", json!("warmup")),
        ("/trace/samples/2/errors", json!(["failure"])),
        ("/summary/active_samples", json!(1)),
        ("/summary/sampling_wall_us", json!(0)),
        ("/interval_ms", json!(75.0)),
    ] {
        let mut bad = raw.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(report(Some(&bad), &host, true).is_err(), "{path}");
    }
    let mut bad = raw;
    bad["trace"]["samples"].as_array_mut().unwrap().remove(1);
    assert!(report(Some(&bad), &host, true).is_err());
}
#[test]
fn rejects_bad_rates_and_engine_reappearance() {
    let (raw, host) = fixture();
    for (key, value) in [
        ("percent", json!(1.01)),
        ("percent", json!(1)),
        ("first", json!(0)),
        ("second", json!(EPOCH)),
        ("status", json!(2)),
        ("multi", json!(0)),
    ] {
        let mut bad = raw.clone();
        bad["trace"]["samples"][2]["gpu"]["engines"][ENGINE][key] = value;
        assert!(report(Some(&bad), &host, true).is_err(), "{key}");
    }
    let mut bad = raw;
    let rows = &mut bad["trace"]["samples"];
    rows[2]["gpu"]["engines"] = json!({});
    rows[2]["gpu_state"] = json!("memory_only");
    rows[3]["gpu"]["engines"][ENGINE]["percent"] = Value::Null;
    rows[3]["gpu_state"] = json!("warmup");
    let rec: Record = serde_json::from_value(bad).unwrap();
    assert!(validate(&rec).is_err());
}
