use super::*;

const BOX: [i32; 3] = [-385, 34, 198];
const TOOL: &str = "0cb416d14abe8f7a809ffe7f00c62200";

impl Court<'_> {
    fn open(&mut self, empty: bool) -> Result<()> {
        let r = &mut self.r;
        if r.c.game.capture() == Capture::Free {
            r.capture()?;
        }
        r.aim_at([-384.5, 34.25, 198.5])?;
        r.tap(Key::E)?;
        r.wait("Court toolbox", |g| {
            g.inventory()
                .and_then(|i| i.container())
                .is_some_and(|c| c.position == BOX)
        })?;
        let layout = r.frame()?;
        ensure!(
            r.c.ui.world.ui.panel == Panel::Chest && layout.has("工具箱"),
            "Toolbox not visible"
        );
        let c = r.c.game.inventory().unwrap().container().unwrap();
        ensure!(c.revision == u64::from(empty));
        if empty {
            ensure!(c.items.is_empty());
        } else {
            ensure!(
                c.items.len() == 1
                    && c.items[0].item_id == "exa:crowbar"
                    && c.items[0].quantity == 1
            );
            let item = c.items[0].instance.context("Missing court tool")?;
            ensure!(
                item.durability == 35 && format!("{:032x}", u128::from_be_bytes(item.uuid)) == TOOL
            );
        }
        Ok(())
    }

    pub(super) fn loot(&mut self) -> Result<()> {
        if self.hunter() {
            self.r.walk_at(DOOR[0], 34., DOOR[2])?;
            self.r.walk_at(AISLE[0], 34., AISLE[2])?;
        } else {
            self.until("Fighter passing through court", 10, |c| {
                c.alongside([-377., 34., 201.5])
            })?;
            self.until("Fighter at toolbox", 10, |c| c.alongside(AISLE))?;
        }
        self.sync("walked")?;
        if self.hunter() {
            self.until("Observer at door", 25, |c| c.alongside(DOOR))?;
            self.until("Observer walking north", 10, |c| {
                c.alongside([-383.5, 34., 200.7])
            })?;
        } else {
            self.travel(DOOR)?;
            if self.r.c.game.capture() == Capture::Free {
                self.r.capture()?;
            }
            self.r.walk_at(SECOND[0], 34., SECOND[2])?;
        }
        self.open(false)?;
        self.sync("stock")?;
        if self.hunter() {
            aisle::shift_click(self.r, BOX, || Ok(()))?;
        }
        self.until("Toolbox emptied", 6, |c| {
            let w = c.r.c.game.frame().world;
            w.inventory.revision == u64::from(c.hunter())
                && w.container
                    .as_ref()
                    .is_some_and(|s| s.position == BOX && s.revision == 1 && s.items.is_empty())
        })?;
        aisle::close(self.r)?;
        self.sync("looted")
    }

    pub(super) fn record(&mut self, stage: &str) -> Result<()> {
        let expected = if self.hunter() {
            json!([[0, "exa:crowbar", 1, TOOL, 35]])
        } else {
            json!([])
        };
        let (here, there) = if self.hunter() {
            (AISLE, SECOND)
        } else {
            (SECOND, AISLE)
        };
        ensure!(bag(self.r) == expected && self.guard().is_none() && self.step().is_none());
        ensure!(distance(self.feet(), here) < 0.28 && self.alongside(there));
        self.open(true)?;
        let w = self.r.c.game.frame().world;
        let c = w.container.as_ref().context("Missing open inventory")?;
        let peer = self.peer().context("Missing observer")?;
        let dir = directory()?;
        let role = self.index + 1;
        let identity = read(&dir.join(format!("{role}.uuid")), 37)?;
        let value = json!({"uuid":std::str::from_utf8(&identity)?.trim(),"player":w.player_id,
            "peer":peer.id,"position":self.feet(),"peer_position":peer.position,
            "slots":bag(self.r),"revision":c.revision,"items":c.items});
        serde_json::to_writer(
            fs::File::create_new(dir.join(format!("{stage}-{role}.json")))?,
            &value,
        )?;
        eprintln!(
            "{stage} role {role} at {:?}, peer {:?}, toolbox empty at revision 1",
            self.feet(),
            peer.position
        );
        aisle::close(self.r)?;
        self.sync(&format!("{stage}-recorded"))
    }
}
