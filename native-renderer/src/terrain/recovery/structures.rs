//! Seed 12345 castle and village visits, with authoritative edits and inventory persistence.
use super::*;
use exa_native_client::{
    input::{Button, Capture, Edge, Event, Key as Physical},
    inventory::{Action, Click, Shortcut, Slot},
};
use exa_protocol::{ContainerSnapshot, AIR, CROWBAR};

const WALL: [i32; 3] = [-528, 39, 975];
const BUILDER: [f32; 3] = [-527.5, 38., 973.5];
const PANTRY: [i32; 3] = [945, 36, -1461];
const VISITOR: [f32; 3] = [945.5, 36., -1458.5];

impl Trial {
    fn face(&mut self, cell: [i32; 3], height: f32) -> Result<()> {
        let g = &mut self.game;
        if g.capture() == Capture::Free {
            for edge in [Edge::Press, Edge::Release] {
                let result = g.event(Event::Button(Button::Left, edge), false);
                ensure!(result.dispatch.is_none());
            }
        }
        ensure!(g.capture() == Capture::Captured);
        let camera = g.camera().context("No camera")?;
        let [x, y, z]: [f32; 3] =
            std::array::from_fn(|i| cell[i] as f32 + [0.5, height, 0.5][i] - camera.eye[i]);
        let _ = g.event(
            Event::Motion {
                dx: f64::from(x.atan2(-z) - camera.view.yaw) / 0.0025,
                dy: f64::from(camera.view.pitch - y.atan2(x.hypot(z))) / 0.0025,
            },
            false,
        );
        Ok(())
    }

    fn inventory_action(&mut self, action: Action) -> Result<()> {
        let result = self
            .game
            .dispatch(self.game.frame().scope, Command::Inventory(action));
        ensure!(result.dispatch == Some(Ok(())), "Inventory action rejected");
        Ok(())
    }

    fn storage(&mut self, p: [i32; 3], height: f32) -> Result<ContainerSnapshot> {
        self.face(p, height)?;
        ensure!(
            self.game.block_target() == Some(p),
            "Missed storage at {p:?}"
        );
        let key = |edge| Event::Key {
            physical: Physical::E,
            logical: Physical::E,
            edge,
            modifiers: Default::default(),
        };
        let intent = self
            .game
            .event(key(Edge::Press), false)
            .intent
            .context("No interaction")?;
        let _ = self.game.event(key(Edge::Release), true);
        let Some(Shortcut::Submit(action)) = intent.inventory else {
            anyhow::bail!("No storage action")
        };
        ensure!(intent.scope == self.game.frame().scope);
        self.inventory_action(action)?;
        self.wait("open", |g, _| {
            g.inventory()
                .is_some_and(|i| i.container().is_some_and(|c| c.position == p))
        })?;
        self.game
            .inventory()
            .and_then(|i| i.container().cloned())
            .context("Storage closed")
    }

    fn reopen_at(&mut self, start: &Startup, pos: [f32; 3]) -> Result<()> {
        let source = self
            .game
            .frame()
            .frontier_source
            .context("Missing session")?;
        let identity = fs::read(self.dir.join("client.uuid"))?;
        let bag = self.game.frame().world.inventory.clone();
        self.stop(false)?;
        let _ = self.game.start(start, settings::Mode::Sandbox)?;
        self.wait("rejoin", |g, r| {
            g.frame().world.authoritative_body().grounded && r.near_current == 392
        })?;
        let f = self.game.frame();
        ensure!(
            f.frontier_source.is_some_and(|s| s != source)
                && fs::read(self.dir.join("client.uuid"))? == identity
        );
        let w = f.world;
        ensure!(
            !w.flying
                && w.authoritative_body()
                    .position
                    .into_iter()
                    .zip(pos)
                    .all(|(a, b)| (a - b).abs() < 0.1)
        );
        ensure!(bag.slots == w.inventory.slots && bag.selected == w.inventory.selected);
        self.verify_near("reopened")?;
        Ok(())
    }

    fn withdraw(&mut self, start: &Startup) -> Result<()> {
        self.command("/fly on")?;
        self.wait("flight", |g, _| g.frame().world.flying)?;
        self.travel("pantry", VISITOR, 90)?;
        self.verify_near("pantry")?;
        let chest = self.storage(PANTRY, 0.5)?;
        let tool = chest.items.first().context("Empty pantry")?;
        ensure!(
            tool.item_id == CROWBAR && tool.instance.as_ref().is_some_and(|i| i.durability == 15)
        );
        let mut revision = chest.revision;
        for left in (0..chest.items.len()).rev() {
            let before = self.game.frame().world.inventory.revision;
            let action = self
                .game
                .inventory()
                .and_then(|i| i.click(Slot::Chest(0), Click::Quick))
                .context("Missing stack")?;
            self.inventory_action(action)?;
            self.wait("take", |g, _| {
                g.frame().world.inventory.revision > before
                    && g.inventory().is_some_and(|i| {
                        i.container()
                            .is_some_and(|c| c.revision > revision && c.items.len() == left)
                    })
            })?;
            let c = self
                .game
                .frame()
                .world
                .container
                .as_ref()
                .context("Closed pantry")?;
            ensure!(c.items == chest.items[chest.items.len() - left..]);
            revision = c.revision;
        }
        ensure!(self.game.frame().world.inventory.slots[1].as_ref() == Some(tool));
        self.reopen_at(start, VISITOR)?;
        let empty = self.storage(PANTRY, 0.5)?;
        ensure!(
            empty.items.is_empty()
                && self.game.frame().world.inventory.slots[1].as_ref() == Some(tool)
        );
        eprintln!(
            "Transferred {} stacks and retained the worn tool across restart",
            chest.items.len()
        );
        Ok(())
    }

    fn settlements(&mut self, start: &Startup) -> Result<()> {
        self.enter_world()?;
        self.command("/fly on")?;
        self.wait("flight", |g, _| g.frame().world.flying)?;
        for (site, pos, center) in [
            ("east keep", [66., 57., -520.], [40, 28, -552]),
            ("west keep", [-344., 62., 174.], [-376, 33, 200]),
            ("east village", [904., 64., -1422.], [936, 35, -1448]),
            ("west village", [-562., 66., 936.], [-536, 37, 968]),
        ] {
            self.travel(site, pos, 90)?;
            self.verify_near(site)?;
            let section = center.map(|n: i32| n.div_euclid(16) * 16);
            ensure!(self.terrain.surfaces().any(
                |s| matches!(s.ticket, Ticket::Near{origin,..} if origin==section)
                    && !s.solid.is_empty()
            ));
        }
        self.travel("store", [42.5, 29., -558.5], 90)?;
        let store = self.storage([42, 29, -561], 0.25)?;
        ensure!(
            store.items.len() == 1
                && store.items[0].item_id == CROWBAR
                && store.items[0].instance.is_some()
        );
        let items = self.game.inventory().context("Missing inventory")?;
        ensure!(items.container_name() == Some("工具箱"));
        self.inventory_action(items.close().context("No close action")?)?;
        self.wait("closed", |g, _| g.frame().world.container.is_none())?;
        self.travel("wall", BUILDER, 90)?;
        self.face(WALL, 0.5)?;
        ensure!(self.game.block_target() == Some(WALL));
        let w = self.game.frame().world;
        let id = w
            .item_registry
            .as_ref()
            .and_then(|reg| reg.block_item_id(w.terrain.get(WALL)))
            .context("No block item")?
            .to_owned();
        let before = w.inventory.revision;
        ensure!(w.inventory.iter().next().is_none());
        let result = self
            .game
            .event(Event::Button(Button::Left, Edge::Press), false);
        let _ = self
            .game
            .event(Event::Button(Button::Left, Edge::Release), false);
        ensure!(result.dispatch == Some(Ok(())));
        self.wait("mined", |g, r| {
            let w = g.frame().world;
            w.inventory.revision > before && w.terrain.get(WALL) == AIR && r.near_current == 392
        })?;
        let bag = &self.game.frame().world.inventory;
        ensure!(
            bag.iter().count() == 1
                && bag.slots[0]
                    .as_ref()
                    .is_some_and(|v| v.item_id == id && v.quantity == 1)
        );
        self.verify_near("mined")?;
        self.reopen_at(start, BUILDER)?;
        self.face(WALL, 0.5)?;
        ensure!(
            self.game.block_target() != Some(WALL)
                && self.game.frame().world.terrain.get(WALL) == AIR
        );
        self.withdraw(start)
    }
}

#[test]
#[ignore = "Requires a fresh EXA_TERRAIN_RUN and exclusive sandbox loopback"]
fn settlements() -> Result<()> {
    isolated(Trial::settlements)
}
