//! Full boxes and a later edit by a peer use synthetic snapshots. Every transfer goes
//! through the controller, loopback server and the original saved world.
use super::*;
use exa_client_runtime::settings::Mode;
use exa_protocol::{InventoryEntry, CONTAINER_SLOTS};

pub(super) fn capture(d: &mut Driver, name: &str, expected: &[&str]) {
    let output = d.render(Vec::new(), |full| {
        for label in expected {
            assert!(full.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(t) if t.galley.text().contains(label)
                && !t.galley.elided && shape.clip_rect.expand(0.51).contains_rect(t.galley.rect.translate(t.pos.to_vec2()))
            )), "Missing complete label {label} in {name}");
        }
    });
    d.apply(output);
    #[cfg(feature = "gpu")]
    if let Some(rec) = d.recording.as_mut() {
        rec.probe
            .capture(
                &d.ctx,
                &mut rec.frame,
                name,
                d.pixels,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            )
            .unwrap();
    }
}

fn full(d: &mut Driver, name: &str) {
    let source = d.game.frame().world;
    let mut model = Box::<exa_client_session::session::Model>::default();
    model.item_registry = source.item_registry.clone();
    let mut chest = source.container.clone().unwrap();
    chest.items = model
        .item_registry
        .as_ref()
        .unwrap()
        .iter()
        .filter(|def| def.stack_limit > 1)
        .take(CONTAINER_SLOTS)
        .enumerate()
        .map(|(i, def)| InventoryEntry {
            item_id: def.id.clone(),
            quantity: 999 - i as u32,
            instance: None,
        })
        .collect();
    assert_eq!(chest.items.len(), 24);
    model.container = Some(chest);
    model.container_error = "箱子已满（24 格，工具独占一格）。".into();
    d.fixture = Some(model);
    capture(d, name, &["容器 已满 0/24", "箱子已满", "×999", "快捷栏"]);
    d.fixture = None;
}

fn route(mut d: Driver) {
    theme::fonts::install_for_test(&d.ctx).unwrap();
    d.wait(|f| {
        f.world.ready
            && f.world.body.grounded
            && f.world.survival.as_ref().unwrap().needs.water < 10_000
    });
    d.pixels = [430, 370];
    d.scale = 1.25;
    d.key(Key::Tab);
    d.choose(Control::Cell(Player(2)), Primary);
    capture(
        &mut d,
        "drink",
        &["背包", "状态", "任务", "饮用一份", "溢出", "已选 快捷栏 03"],
    );
    d.choose(Control::Use(2), Primary);
    d.wait(|f| f.world.inventory.slots[2].as_ref().unwrap().quantity == 1);
    d.idle();
    d.key(Key::Tab);
    let position = d.open_chest();
    d.choose(Control::Cell(Player(8)), Secondary);
    capture(
        &mut d,
        "split",
        &["存入容器", "已选 快捷栏 09 · 绷带 ×1", "快捷栏 空"],
    );
    d.choose(Control::Transfer, Primary);
    d.wait(|f| {
        f.world
            .container
            .as_ref()
            .is_some_and(|c| c.items.len() == 1)
    });
    d.idle();
    capture(&mut d, "stored", &["已存入 绷带 ×1", "容器 空 23/24"]);
    let stack = d.game.frame().world.container.as_ref().unwrap().items[0].clone();
    assert_eq!((stack.item_id.as_str(), stack.quantity), (BANDAGE, 1));
    assert_eq!(
        d.game.frame().world.inventory.slots[8]
            .as_ref()
            .unwrap()
            .quantity,
        1
    );
    let before = d.game.frame().world.inventory.slots.clone();
    d.key(Key::Escape);
    let _ = d.game.disconnect();
    d.wait(|f| f.flow == Flow::Home && !f.local_running && !f.shutdown_pending);
    let _ = d.game.start(&d.start, Mode::Survival).unwrap();
    d.wait(|f| f.world.ready && f.world.body.grounded);
    assert_eq!(before, d.game.frame().world.inventory.slots);
    assert_eq!(position, d.open_chest());
    assert_eq!(
        d.game.frame().world.container.as_ref().unwrap().items,
        std::slice::from_ref(&stack)
    );

    d.choose(Control::Cell(Stored(0)), Primary);
    d.choose(Control::Browse(Player(9)), Primary);
    d.choose(Control::Browse(Player(27)), Primary);
    assert_eq!(d.game.inventory().unwrap().cursor(), Some(Player(27)));
    capture(
        &mut d,
        "across",
        &["已选 容器 01 · 绷带 ×1", "取到随身", "3/3"],
    );
    d.key(Key::Arrow(Direction::Left));
    assert_eq!(d.game.inventory().unwrap().cursor(), Some(Player(35)));
    d.key(Key::Enter);
    d.wait(|f| f.world.inventory.slots[35].as_ref() == Some(&stack));
    d.idle();
    capture(&mut d, "taken", &["已取出 绷带 ×1", "容器 空 24/24"]);
    // A peer's subsequent deposit must not turn success back into uncertainty.
    let current = d.game.frame().world;
    let mut later = Box::<exa_client_session::session::Model>::default();
    later.inventory = current.inventory.clone();
    let mut chest = current.container.clone().unwrap();
    chest.revision += 1;
    chest.items.push(stack.clone());
    later.container = Some(chest);
    later.item_registry = current.item_registry.clone();
    d.fixture = Some(later);
    capture(&mut d, "peer-deposit", &["已取出 绷带 ×1", "容器 空 23/24"]);
    d.fixture = None;
    d.modifiers.shift = true;
    d.key(Key::Enter);
    d.modifiers.shift = false;
    d.wait(|f| f.world.inventory.slots[35].is_none());
    d.idle();
    d.key(Key::Arrow(Direction::Down));
    d.key(Key::Arrow(Direction::Down));
    assert_eq!(d.game.inventory().unwrap().cursor(), Some(Stored(7)));
    d.key(Key::Arrow(Direction::Right));
    d.key(Key::Space);
    assert_eq!(
        d.game.inventory().unwrap().held().unwrap().source(),
        Stored(0)
    );
    d.pixels = [1280, 800];
    d.scale = 1.875;
    d.idle();
    capture(&mut d, "scaled", &["已选 容器 01", "取到随身", "快捷栏 空"]);
    d.choose(Control::Browse(Player(9)), Primary);
    capture(
        &mut d,
        "scaled-bag",
        &["已选 容器 01", "取到随身", "背包 空"],
    );
    d.scale = 1.;
    d.idle();
    capture(
        &mut d,
        "wide",
        &["已选 容器 01", "取到随身", "背包 空", "容器 空"],
    );
    d.key(Key::Escape);
    full(&mut d, "full");
    let old_source = d.center(Control::Cell(Stored(0)));
    let _ = d.pointer(old_source, Primary, true);
    d.pixels = [430, 370];
    d.scale = 1.25;
    d.idle();
    let target = d.center(Control::Cell(Player(0)));
    assert!(d.pointer(target, Primary, false).request.is_none());
    d.choose(Control::Browse(Stored(0)), Primary);
    full(&mut d, "full-small");
    d.idle();
    d.choose(Control::Cell(Stored(0)), Primary);
    d.choose(Control::Transfer, Primary);
    d.wait(|f| {
        f.world.inventory.slots[8].as_ref().unwrap().quantity == 2
            && f.world.container.as_ref().unwrap().items.is_empty()
    });
    d.idle();
    d.key(Key::Escape);
    let _ = d.game.request_exit();
    d.wait(|f| f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending);
    #[cfg(feature = "gpu")]
    if let Some(rec) = d.recording {
        rec.frame.drop_without_applying_deltas();
    }
}

#[test]
#[ignore = "requires exclusive loopback, CJK fonts and fresh EXA_HOST_TEST_DIR"]
fn split_across_pages_and_reopen() {
    route(Driver::new(true));
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires isolated Vulkan hardware, CJK fonts and exclusive loopback"]
fn storage_pixels() {
    let probe = pollster::block_on(crate::painter::Probe::isolated("storage")).unwrap();
    let mut d = Driver::new(true);
    d.recording = Some(Box::new(Recording {
        probe,
        frame: Default::default(),
        captures: 0,
    }));
    route(d);
}
