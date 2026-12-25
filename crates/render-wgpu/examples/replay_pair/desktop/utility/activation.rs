//! Enter activates the same control after one click. Neither local action has a network receipt.
use super::{paging::review, *};

fn quantity(frame: &mut Value, n: u64) {
    let boxes = frame["layout"]["boxes"].as_object_mut().unwrap();
    boxes.retain(|label, _| !label.starts_with("整批领取"));
    boxes.insert(
        format!("整批领取 {n} 份饮用水"),
        json!([100, 200, 300, 220]),
    );
    frame["utility"]["amount"] = json!(n);
}

fn sequence() -> Vec<Value> {
    let mut f = paging::shortage();
    f["stage"] = json!("Produced");
    f["png"] = json!("produced.png");
    f["layout"]["boxes"] = json!({"设备检查":[10,10,60,30],"+1":[100,600,160,620],
        "饮用水　可取 6 份":[10,80,180,100]});
    quantity(&mut f, 1);
    let a = &mut f["authority"];
    a["status"] = json!({"id":1,"request_id":3,"success":true});
    a["devices"][0]["enabled"] = json!(true);
    a["devices"][0]["stock"] = json!(958_200_000);
    a["devices"][2]["stock"] = json!(6);
    a["devices"][2]["reading"] = Value::Null;
    a["devices"][3]["contents"][0]["moles"] = json!(0.25 / 0.01801528);
    a["devices"][3]["internal_energy_j"] = json!(20_900.);
    let mut rows = vec![f.clone()];
    f["stage"] = json!("Two");
    f["readback"] = json!(false);
    f["png"] = Value::Null;
    rows.push(json!({"virtual":"hover","target":"+1","pixel":[130,610]}));
    rows.push(f.clone());
    rows.push(
        json!({"virtual":"left-down","target":"+1","pixel":[130,610],
        "ui_consumed":true,"handled":true}),
    );
    rows.push(f.clone());
    rows.push(json!({"virtual":"left-up","target":"+1"}));
    f["action"] = json!("Inspection");
    rows.push(f.clone());
    f["action"] = json!("None");
    quantity(&mut f, 2);
    rows.push(f.clone());
    rows.push(json!({"virtual":"key","key":"Enter","edges":["down","up"],"ui_consumed":true}));
    f["stage"] = json!("Three");
    f["action"] = json!("Inspection");
    rows.push(f.clone());
    f["action"] = json!("None");
    quantity(&mut f, 3);
    rows.push(f);
    rows
}

#[test]
fn activate_once_immediately_after_mouse_selection() -> Result<()> {
    let rows = sequence();
    review(&rows)?;
    for i in 1..rows.len() {
        let mut wrong = rows.clone();
        wrong.remove(i);
        assert!(review(&wrong).is_err(), "missing line {i}");
        let mut wrong = rows.clone();
        wrong.insert(i, rows[i].clone());
        assert!(review(&wrong).is_err(), "duplicate line {i}");
    }
    for i in [1, 3, 5, 7, 9] {
        let mut wrong = rows.clone();
        wrong.swap(i, 8);
        assert!(review(&wrong).is_err(), "out of order at {i}");
    }
    Ok(())
}

#[test]
fn reject_wrong_focus_early_quantity_and_network_submission() {
    let rows = sequence();
    for (i, path, value) in [
        (1, "/target", json!("64 份")),
        (4, "/layout/boxes/+1", json!([99, 600, 159, 620])),
        (6, "/action", json!("None")),
        (7, "/utility/inspection", json!(1)),
        (7, "/utility/target", json!(4)),
        (7, "/utility/confirmation", json!("确认")),
        (7, "/layout/editing", json!(true)),
        (7, "/capture", json!("Captured")),
        (8, "/key", json!("PageDown")),
        (8, "/edges", json!(["down"])),
        (8, "/ui_consumed", json!(false)),
        (9, "/authority/status/request_id", json!(4)),
        (9, "/authority/devices/2/stock", json!(3)),
        (9, "/action", json!("None")),
        (10, "/action", json!("Inspection")),
        (10, "/stage", json!("Claimed")),
    ] {
        let mut wrong = rows.clone();
        *wrong[i].pointer_mut(path).unwrap() = value;
        assert!(review(&wrong).is_err(), "{path}");
    }
    for (i, n) in [(6, 2), (7, 1), (7, 3), (9, 3), (10, 2), (10, 4)] {
        let mut wrong = rows.clone();
        quantity(&mut wrong[i], n);
        assert!(review(&wrong).is_err());
    }
    for i in [6, 9] {
        let mut wrong = rows.clone();
        wrong[i]["after_status"] = json!({"id":3,"request_id":4,"success":null});
        assert!(review(&wrong).is_err());
    }
    for (i, label) in [
        (7, "+1"),
        (7, "整批领取 2 份饮用水"),
        (10, "整批领取 3 份饮用水"),
    ] {
        let mut wrong = rows.clone();
        wrong[i]["layout"]["boxes"]
            .as_object_mut()
            .unwrap()
            .remove(label)
            .unwrap();
        assert!(review(&wrong).is_err());
    }
}
