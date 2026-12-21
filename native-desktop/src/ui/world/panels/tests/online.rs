//! Run this loopback alone. Generate actions through actual controls and keyboard and mouse routing.
use super::*;
use exa_native_client::{crafting, inventory::Slot};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

impl Driver {
    fn wait(&mut self, ready: impl Fn(&Controller) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            let c = &mut self.controls;
            let effects = c.game.tick(0.);
            c.apply(effects, &Forbidden);
            c.sync_ui(&Forbidden);
            if ready(&c.game) {
                break;
            }
            let f = c.game.frame();
            assert!(
                Instant::now() < deadline
                    && !matches!(f.flow, Flow::Home | Flow::Exited)
                    && !f.world.dead(),
                "Wait failed: {:?} {} {} {:?}",
                f.flow,
                f.status,
                f.world.container_error,
                c.game.craft_state().owner
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn drag_tool(&mut self) {
        self.edge(Key::Space, Edge::Press, false);
        self.edge(Key::Space, Edge::Release, false);
        let (_, request) = self.draft();
        let old = request.unwrap();
        let inv = &self.controls.game.frame().world.inventory;
        let tool = inv.slots[0].clone().unwrap();
        let revision = inv.revision;
        assert!(tool.instance.is_some() && inv.slots[35].is_none());
        let out = self.layout();
        // Inventory and hotbar each start at 01. The hotbar is below inventory.
        let cell = |number| {
            out.full
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == number => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .max_by(|a, b| a.y.total_cmp(&b.y))
                .unwrap()
        };
        let (source, target) = (cell("01"), cell("27"));
        assert_eq!(out.full.pixels_per_point, 1.);
        self.finish(out);
        self.point_at(source);
        self.batch();
        self.button(ElementState::Pressed);
        self.batch();
        self.point_at(target);
        self.batch();
        self.button(ElementState::Released);
        self.batch();
        self.wait(|game| {
            let inv = &game.frame().world.inventory;
            inv.revision > revision
                && inv.slots[0].is_none()
                && inv.slots[35].as_ref() == Some(&tool)
        });
        self.controls.dispatch_world(old, &Forbidden);
        assert!(self.controls.game.inventory().unwrap().held().is_none());
        eprintln!(
            "Moved original tool from 1 to 36 with matching identity and durability, inventory revision {revision} to {}",
            self.controls.game.frame().world.inventory.revision
        );
    }

    fn chest(&mut self) {
        self.batch();
        self.point_at(egui::pos2(380., 320.));
        self.click();
        let c = &mut self.controls;
        assert_eq!(c.game.capture(), Capture::Captured);
        let m = c.game.frame().world;
        let [x, y, z] = m.body.position.map(|v| v.floor() as i32);
        let registry = m.item_registry.as_ref().unwrap();
        let pos = (x - 3..=x + 3)
            .flat_map(|i| {
                (z - 3..=z + 3).flat_map(move |j| (y - 1..=y + 1).map(move |k| [i, k, j]))
            })
            .find(|&p| registry.block_item_id(m.terrain.get(p)) == Some("exa:chest"))
            .expect("Expected container near spawn");
        let camera = c.game.camera().unwrap();
        let [dx, dy, dz]: [f32; 3] = std::array::from_fn(|i| pos[i] as f32 + 0.5 - camera.eye[i]);
        c.send(
            Event::Motion {
                dx: f64::from(dx.atan2(-dz) - camera.view.yaw) / 0.0025,
                dy: f64::from(camera.view.pitch - dy.atan2(dx.hypot(dz))) / 0.0025,
            },
            false,
            &Forbidden,
        );
        assert_eq!(
            c.game.inventory().unwrap().target(),
            Some(Target::Container(pos))
        );
        self.tap(Key::E);
        assert_eq!(self.panel(), Panel::RequestingChest);
        self.wait(|g| {
            g.inventory()
                .and_then(|i| i.container())
                .is_some_and(|c| c.position == pos)
        });
        assert_eq!(self.panel(), Panel::Chest);
        self.batch();
        self.tap(Key::Arrow(Direction::Right));
        assert!(self.controls.game.inventory().unwrap().cursor().is_some());
        assert_eq!(self.panel(), Panel::Chest);
        self.tap(Key::Escape);
        assert_eq!(self.panel(), Panel::None);
        assert!(self.controls.game.inventory().unwrap().chest().is_none());
        eprintln!("E request, authoritative update, slot selection and container close at {pos:?}");
    }

    fn profession(&mut self) {
        // Press C before drawing crafting. Escape and subsequent clicks still belong to the old page.
        self.tap(Key::C);
        assert_eq!(self.panel(), Panel::Craft);
        for key in [Key::C, Key::Escape] {
            self.edge(key, Edge::Press, false);
            self.edge(key, Edge::Release, false);
        }
        self.click();
        self.batch();
        assert_eq!(self.panel(), Panel::Inventory);
        self.tap(Key::C);
        self.tap(Key::Escape);
        assert_eq!(self.panel(), Panel::None);
        assert!(!self.controls.ui.menu.visible());
        self.click();
        assert_eq!(self.controls.game.capture(), Capture::Free);
        self.batch();
        self.tap(Key::Tab);
        eprintln!("C and Escape worked before first crafting layout, subsequent keys and clicks stayed within UI");
        self.tap(Key::C);
        assert_eq!(self.panel(), Panel::Craft);
        self.batch();
        self.tap(Key::PageDown);
        self.tap(Key::PageUp);
        self.tap(Key::F6);
        self.tap(Key::Enter);
        assert_eq!(self.panel(), Panel::Inventory);
        self.tap(Key::C);
        self.choose("职业与技能");
        self.choose("木匠　+");
        self.press_label("确定选为木匠");
        self.button(ElementState::Released);
        let (_, request) = self.draft();
        let old = request.unwrap();
        let c = &mut self.controls;
        c.focus(false, &Forbidden);
        c.focus(true, &Forbidden);
        assert_eq!(self.panel(), Panel::None);
        self.batch();
        self.tap(Key::Tab);
        self.tap(Key::C);
        self.batch();
        self.controls.dispatch_world(old, &Forbidden);
        assert!(self.controls.game.craft_state().pending_id.is_none());
        self.choose("职业与技能");
        self.choose("木匠　+");
        assert!(self.controls.game.craft_state().pending_id.is_none());
        self.choose("确定选为木匠");
        let id = self.controls.game.craft_state().pending_id.unwrap();
        self.wait(|g| {
            let v = g.craft_state();
            v.pending_id.is_none()
                && v.event == Some(crafting::Event::Profession)
                && v.owner.unwrap().result.as_ref().unwrap().request_id == id
        });
        let v = self.controls.game.craft_state();
        let skill = v
            .skills
            .iter()
            .find(|s| s.profession_name == "木匠")
            .unwrap();
        assert_eq!(
            v.owner.unwrap().progression.profession(),
            Some(skill.profession)
        );
        assert_eq!(skill.xp, 10);
        assert!(v.skills.iter().all(|s| s.select.is_none()));
        eprintln!(
            "Stale confirmation invalidated, profession receipt #{id}, carpenter experience {}",
            skill.xp
        );
    }
}

#[test]
#[ignore = "Requires a fresh EXA_HOST_TEST_DIR and exclusive IPv4 TLS QUIC loopback"]
fn survival_panels() {
    let root = PathBuf::from(std::env::var_os("EXA_HOST_TEST_DIR").unwrap());
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target");
    assert!(root.is_absolute());
    assert!(root
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap()
        .starts_with(target.canonicalize().unwrap()));
    fs::create_dir(&root).unwrap();
    eprintln!("Isolated single-player world {root:?}");
    let mut d = Driver::at(&["--singleplayer", "--survival"], root);
    d.batch();
    d.batch();
    d.wait(|g| {
        let f = g.frame();
        f.flow == Flow::World
            && f.connected
            && f.local_running
            && f.world.body.grounded
            && g.craft_state().owner.is_some()
    });
    d.batch();
    d.tap(Key::Tab);
    assert_eq!(d.panel(), Panel::Inventory);
    d.tap(Key::Arrow(Direction::Right));
    assert_eq!(
        d.controls.game.inventory().unwrap().cursor(),
        Some(Slot::Player(0))
    );
    d.tap(Key::Space);
    assert!(d.controls.game.inventory().unwrap().held().is_some());
    d.tap(Key::Escape);
    assert_eq!(d.panel(), Panel::Inventory);
    assert!(d.controls.game.inventory().unwrap().held().is_none());
    d.drag_tool();
    d.tap(Key::B);
    assert_eq!(d.panel(), Panel::Body);
    let part = |d: &Driver| {
        d.controls
            .game
            .inventory()
            .unwrap()
            .body()
            .unwrap()
            .selected
    };
    let previous = part(&d);
    d.tap(Key::Arrow(Direction::Right));
    assert_ne!(part(&d), previous);
    d.tap(Key::Enter);
    assert_eq!(d.panel(), Panel::Body);
    d.tap(Key::B);
    d.choose("行动记录与聊天");
    assert!(d.controls.ui.editing());
    d.choose("返回背包");
    assert_eq!(d.panel(), Panel::Inventory);
    d.profession();
    d.tap(Key::Slash);
    assert!(d.controls.ui.editing());
    let log = d.layout();
    assert!(log.full.shapes.iter().any(|s| matches!(
        &s.shape,
        egui::Shape::Text(t) if t.galley.text() == "/"
    )));
    d.finish(log);
    d.tap(Key::Escape);
    d.chest();
    let effects = d.controls.game.request_exit();
    d.controls.apply(effects, &Forbidden);
    d.wait(|g| {
        let f = g.frame();
        f.flow == Flow::Exited && !f.local_running && !f.shutdown_pending && !f.local_error
    });
    eprintln!("Controller exited and local server saved and stopped");
}
