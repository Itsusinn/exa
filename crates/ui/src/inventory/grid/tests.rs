use super::*;
use exa_client_session::session::Session;
use exa_protocol::{InventoryEntry, ItemDefinition, ItemRegistry};

fn labels(ctx: &egui::Context, slot: Slot, stack: &Stack<'_>) -> Vec<String> {
    let out = ctx.run_ui(Default::default(), |ui| {
        ui.set_width(230.);
        summary(ui, slot, Some(stack));
    });
    let mut texts = Vec::new();
    let mut meshes = 0;
    for shape in &out.shapes {
        match &shape.shape {
            egui::Shape::Text(t) => texts.push(t.galley.text().to_owned()),
            egui::Shape::Mesh(m) if m.is_valid() => meshes += 1,
            _ => {}
        }
    }
    out.drop_without_applying_deltas();
    assert_eq!(meshes, 1);
    texts
}

fn entry(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.to_owned(),
        quantity,
        instance: None,
    }
}

#[test]
fn known_item_uses_login_category_and_measurements() {
    let mut session = Session::default();
    session.load_demo();
    let model = &mut session.model;
    let mut rows: Vec<_> = model
        .item_registry
        .take()
        .unwrap()
        .iter()
        .cloned()
        .collect();
    let cloth = rows
        .iter_mut()
        .find(|row| row.id == "exa:craft/cloth")
        .unwrap();
    cloth.kind = ItemKind::Tool;
    cloth.stack_limit = 1;
    cloth.durability_max = Some(12);
    cloth.mass_g = Some(210);
    cloth.name = "Custom tool".into();
    model.item_registry = Some(ItemRegistry::try_from(rows).unwrap());
    let e = entry("exa:craft/cloth", 1);
    let s = Stack::from_entry(model, &e);
    assert!(Filter::Tool.accepts(&s) && !Filter::Supply.accepts(&s));
    assert_eq!(s.name, "布料");
    assert_eq!((s.limit, s.mass_g), (1, Some(210)));
    assert_eq!(s.definition.unwrap().durability_max, Some(12));
}

#[test]
fn local_captions_survive_a_renamed_catalog_without_replacing_server_facts() {
    use Filter::*;
    let ctx = egui::Context::default();
    let _ = crate::theme::fonts::install_windows(&ctx);
    let mut session = Session::default();
    session.load_demo();
    let model = &mut session.model;
    let original = model.item_registry.take().unwrap();
    let mut rows: Vec<_> = original.iter().cloned().collect();
    for row in &mut rows {
        row.name = "renamed".into();
    }
    rows.push(ItemDefinition {
        id: "exa:old".into(),
        name: "Field supplies".into(),
        legacy_name: None,
        kind: ItemKind::Supply,
        stack_limit: 32,
        mass_g: None,
        volume_ml: Some(1234),
        durability_max: None,
        effect: None,
    });
    model.item_registry = Some(ItemRegistry::try_from(rows).unwrap());
    let mut counts = [0; 4];
    let mut parts = 0;
    let mut utilities = 0;
    for d in original.iter() {
        let (index, group, category) = match d.kind {
            ItemKind::Block(_) => (0, Block, "方块"),
            ItemKind::Equipment(_) => (1, Equipment, "设备"),
            ItemKind::Tool => (2, Tool, "工具"),
            ItemKind::Supply => (3, Supply, "补给"),
        };
        counts[index] += 1;
        let part = d.id.starts_with("exa:vehicle/");
        let e = entry(&d.id, if part { 2 } else { 1 });
        let s = Stack::from_entry(model, &e);
        let expected = match d.id.as_str() {
            "exa:field_supplies" => "野外补给",
            "exa:supplies" => "补给品",
            _ => &d.name,
        };
        assert_eq!(s.name, expected);
        assert_eq!(s.definition.unwrap().name, "renamed");
        assert_eq!(model.item_label(&e.item_id), "renamed");
        for filter in [Block, Equipment, Tool, Supply, Other, Unknown] {
            assert_eq!(filter.accepts(&s), filter == group, "{}", d.id);
        }
        let text = labels(&ctx, Slot::Player(1), &s);
        assert!(text[0].ends_with(category));
        assert_eq!(text[1], expected);
        if d.id == "exa:pump" || d.id.starts_with("exa:utility/") {
            assert!(Equipment.accepts(&s));
            utilities += 1;
        }
        if part {
            parts += 1;
            assert!(Supply.accepts(&s) && Stackable.accepts(&s));
            assert!(s.entry.instance.is_none() && !s.worn());
            assert!(s.definition.unwrap().effect.is_none() && d.durability_max.is_none());
            for (slot, amount) in [(Slot::Player(9), "2 / 64"), (Slot::Chest(0), "2 / 2")] {
                let text = labels(&ctx, slot, &s);
                assert!(text[0].ends_with("补给"));
                assert_eq!(text[1], expected);
                assert!(text[2].ends_with(amount));
            }
        }
    }
    assert_eq!((counts, parts, utilities), ([31, 16, 3, 13], 5, 5));
    let old = entry("exa:old", 1);
    let s = Stack::from_entry(model, &old);
    assert!(Other.accepts(&s) && Unknown.accepts(&s) && !Supply.accepts(&s));
    assert_eq!(s.name, "Field supplies");
    assert_eq!(s.limit, 32);
    assert_eq!(measure(s.mass_g, "kg"), "未知");
    assert_eq!(measure(s.volume_ml, "L"), "1.234 L");
    assert!(labels(&ctx, Slot::Player(9), &s)[0].ends_with("其他"));
    for (id, expected) in [
        ("legacy:Field supplies", "Field supplies"),
        ("legacy: 布料\n旧\t名 ", "布料 旧 名"),
        ("future:unknown", "future:unknown"),
        ("legacy:exa:pipe", "exa:pipe"),
        ("", "未知物品"),
    ] {
        let e = entry(id, 1);
        let s = Stack::from_entry(model, &e);
        assert!(s.definition.is_none() && Other.accepts(&s) && Unknown.accepts(&s));
        assert_eq!(s.name, expected);
        assert_eq!(s.entry.item_id, id);
    }
    let stone = entry("exa:stone", 999);
    let s = Stack::from_entry(model, &stone);
    assert!(labels(&ctx, Slot::Chest(0), &s)[2].ends_with("999 / 64"));
    assert_eq!(measure(s.mass_g, "kg"), "2597.4 kg");
    assert_eq!(measure(Some(1), "kg"), "0.001 kg");
    assert_eq!(measure(Some(2000), "L"), "2 L");
}
