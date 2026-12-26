use super::{Catalog, DEFINITIONS, TEMPLATES};
use serde_json::{json, Value};

fn assets() -> (Value, Value) {
    (
        serde_json::from_str(DEFINITIONS).unwrap(),
        serde_json::from_str(TEMPLATES).unwrap(),
    )
}

fn parse(definitions: &Value, templates: &Value) -> anyhow::Result<Catalog> {
    Catalog::parse(&definitions.to_string(), &templates.to_string())
}

fn piece<'a>(structure: &'a mut Value, id: &str) -> &'a mut Value {
    structure["pieces"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|piece| piece["id"] == id)
        .unwrap()
}

fn first_error(result: anyhow::Result<Catalog>) -> String {
    result.err().expect("invalid catalog accepted").to_string()
}

#[test]
fn json_errors_precede_header_checks_and_template_resolution() {
    let (mut definitions, mut templates) = assets();
    definitions["version"] = json!(2);
    definitions["placement"]["spacing"] = json!(8);
    templates["a"] = json!({"fills":[{"from":[1,0,0],"to":[0,0,0],"block":"unknown"}]});
    assert_eq!(
        first_error(Catalog::parse("{", "{")),
        "structure definitions JSON"
    );
    assert_eq!(
        first_error(Catalog::parse(&definitions.to_string(), "{")),
        "structure templates JSON"
    );
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "unsupported structure catalog version"
    );
    definitions["version"] = json!(1);
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "invalid structure spacing/separation"
    );
    definitions["placement"]["spacing"] = json!(24);
    definitions["structures"] = json!([]);
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "reversed fill in a"
    );
    templates["a"]["fills"][0]["from"] = json!([0, 0, 0]);
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "unknown block unknown in a"
    );
}

#[test]
fn piece_checks_precede_anchors_within_each_structure_only() {
    let (mut definitions, templates) = assets();
    let structures = &mut definitions["structures"];
    piece(&mut structures[0], "north_west")["containers"][0]["table"] = json!("missing");
    piece(&mut structures[0], "north_east")["pool"] = json!([{"template":"missing","weight":0}]);
    structures[1]["weight"] = json!(0);
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "invalid pool weight"
    );
    piece(&mut definitions["structures"][0], "north_east")["pool"][0]["weight"] = json!(1);
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "unknown template reference"
    );
    piece(&mut definitions["structures"][0], "north_east")["pool"][0]["template"] = json!("hall");
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "missing anchor loot table"
    );
}

#[test]
fn rotated_footprint_includes_the_boundary_for_every_candidate() {
    let (mut definitions, mut templates) = assets();
    definitions["structures"][1]["pieces"] = json!([{
        "id":"edge", "rotation":1, "offset":[18,0],
        "pool":[{"template":"point","weight":100},{"template":"strip","weight":1}]
    }]);
    templates["point"] = json!({"fills":[{"from":[0,0,0],"to":[0,0,0],"block":"game:stone"}]});
    templates["strip"] = json!({"fills":[{"from":[1,0,-2],"to":[2,0,0],"block":"game:stone"}]});
    parse(&definitions, &templates).unwrap();
    templates["strip"]["fills"][0]["from"][2] = json!(-3);
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "piece outside flat footprint: castle"
    );
    definitions["structures"][1]["pieces"][0]["rotation"] = json!(3);
    parse(&definitions, &templates).unwrap();
}

#[test]
fn rotated_pieces_may_only_paint_the_floor_before_its_room() {
    let (mut definitions, mut templates) = assets();
    // Both pieces address [3, -1] in the site frame from different local cells.
    let room = json!({
        "id":"room", "offset":[4,-3], "rotation":1,
        "containers":[{"id":"box","at":[2,1,1],"table":"pantry","rolls":1}],
        "pool":[{"template":"room","weight":1}]
    });
    let court = json!({
        "id":"court", "offset":[1,-4], "rotation":3,
        "pool":[{"template":"clear","weight":100},{"template":"patch","weight":1}]
    });
    templates["room"] = json!({"fills":[
        {"from":[2,0,1],"to":[2,1,1],"block":"game:stone"},
        {"from":[2,1,1],"to":[2,1,1],"block":"game:air"}
    ]});
    templates["clear"] = json!({"fills":[{"from":[0,0,0],"to":[0,0,0],"block":"game:stone"}]});
    templates["patch"] = json!({"fills":[{"from":[-3,0,2],"to":[-3,0,2],"block":"game:stone"}]});
    definitions["structures"][1]["pieces"] = json!([court, room]);
    parse(&definitions, &templates).unwrap();
    definitions["structures"][1]["pieces"] = json!([room, court]);
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "anchor intersects court"
    );
    templates["patch"] = json!({"fills":[{"from":[-3,1,2],"to":[-3,1,2],"block":"game:air"}]});
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "anchor intersects court"
    );
    definitions["structures"][1]["pieces"] = json!([court, room]);
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "anchor intersects court"
    );
}

#[test]
fn final_fills_must_support_storage_in_every_room_alternative() {
    let (mut definitions, mut templates) = assets();
    piece(&mut definitions["structures"][1], "keep")["pool"]
        .as_array_mut()
        .unwrap()
        .push(json!({"template":"other","weight":1}));
    templates["other"] = templates["keep"].clone();
    parse(&definitions, &templates).unwrap();
    for (height, block) in [
        (0, "game:water"),
        (0, "game:furniture/table"),
        (1, "game:stone"),
    ] {
        let at = [4, height, -4];
        let fill = json!({"from":at,"to":at,"block":block});
        templates["other"]["fills"]
            .as_array_mut()
            .unwrap()
            .push(fill);
        assert_eq!(
            first_error(parse(&definitions, &templates)),
            "anchor needs empty space over a floor in other"
        );
        templates["other"]["fills"].as_array_mut().unwrap().pop();
    }
}

#[test]
fn warehouse_template_respects_the_inclusive_lot_and_roof_limits() {
    let (definitions, original) = assets();
    for point in [
        [-6, 10, -5],
        [6, 10, 6],
        [-7, 10, 0],
        [7, 10, 0],
        [0, 10, -6],
        [0, 10, 7],
        [0, 11, 0],
    ] {
        let mut templates = original.clone();
        templates["warehouse"]["fills"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from": point, "to": point, "block": "game:wood"}));
        let result = parse(&definitions, &templates);
        if matches!(point, [-6, 10, -5] | [6, 10, 6]) {
            result.unwrap();
        } else {
            assert_eq!(first_error(result), "town template exceeds lot: warehouse");
        }
    }
}

#[test]
fn town_rooms_require_a_single_template_and_warehouse_has_its_own_anchors() {
    let (mut definitions, templates) = assets();
    definitions["warehouse"][1]["at"] = definitions["warehouse"][0]["at"].clone();
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "invalid town anchor in warehouse"
    );
    piece(&mut definitions["structures"][0], "north_west")["pool"]
        .as_array_mut()
        .unwrap()
        .push(json!({"template":"cottage","weight":1}));
    assert_eq!(
        first_error(parse(&definitions, &templates)),
        "missing town room"
    );
}
