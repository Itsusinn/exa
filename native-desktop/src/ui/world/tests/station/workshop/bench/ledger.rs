use super::*;

#[derive(Clone)]
pub(in super::super) struct Book {
    pub slots: Value,
    pub xp: [u8; 3],
    pub job: String,
    pub revision: u64,
    pub generation: u64,
    pub won: bool,
}

impl Book {
    pub fn initial(slots: Value) -> Self {
        Self {
            slots,
            xp: [0; 3],
            job: String::new(),
            revision: 0,
            generation: 1,
            won: false,
        }
    }
    pub fn reopen(data: Value) -> Result<Self> {
        Ok(Self {
            xp: serde_json::from_value(data["xp"].clone())?,
            job: serde_json::from_value(data["profession"].clone())?,
            generation: data["generation"].as_u64().context("Missing life")?,
            ..Self::initial(data["slots"].clone())
        })
    }
    pub fn check(&self, r: &Run) -> Result<()> {
        let g = &r.c.game;
        let w = g.frame().world;
        ensure!(
            w.inventory.revision == self.revision && bag(r) == self.slots,
            "Incorrect inventory at expected revision {}, actual {}",
            self.revision,
            w.inventory.revision
        );
        let v = g.craft_state();
        let o = v.owner.context("Missing personal crafting state")?;
        let name = v
            .skills
            .iter()
            .find(|s| Some(s.profession) == o.progression.profession())
            .map_or("", |s| s.profession_name);
        ensure!(
            v.skills.iter().map(|s| s.xp).eq(self.xp) && name == self.job,
            "Incorrect profession or skill experience"
        );
        ensure!(
            u64::from(o.progression.generation()) == self.generation
                && w.survival
                    .as_ref()
                    .is_some_and(|s| u64::from(s.life.generation) == self.generation)
        );
        Ok(())
    }
    pub fn stone(&mut self) {
        let slots = self.slots.as_array_mut().unwrap();
        slots.push(json!([slots.len(), "exa:stone", 1, "", 0]));
        self.revision += 1;
    }
    fn append(&mut self, actual: &Value, item: &str, wear: u32) -> Result<()> {
        let slots = self.slots.as_array_mut().unwrap();
        let index = slots.len();
        let id = actual[index][3].as_str().context("Missing crafted tool")?;
        ensure!(
            id.len() == 32
                && id.bytes().all(|x| x.is_ascii_hexdigit())
                && slots.iter().all(|s| s[3] != id),
            "Invalid or reused tool identity"
        );
        slots.push(json!([index, item, 1, id, wear]));
        Ok(())
    }
    pub(super) fn settle(&mut self, task: Task, actual: &Value) -> Result<()> {
        let mut next = self.clone();
        let s = &mut next.slots;
        match task {
            Task::Knife => {
                ensure!(
                    self.won
                        && s.as_array_mut().unwrap().pop().context("Missing stone")?[1]
                            == "exa:stone"
                );
                s[1][2] = json!(s[1][2].as_u64().unwrap() - 1);
                next.xp[0] += 2;
                next.append(actual, "exa:craft/stone_knife", 24)?;
            }
            Task::Bar => {
                s[0][4] = json!(27);
                s[1][2] = json!(s[1][2].as_u64().unwrap() - 2);
                s[2][2] = json!(1);
                next.xp[2] += 2;
                next.append(actual, "exa:crowbar", 60)?;
            }
            Task::Repair => {
                s[0][4] = json!(29);
                s[2][2] = json!(1);
                s[4][4] = json!(28);
                next.xp[2] += 2;
            }
        }
        ensure!(
            next.slots == *actual,
            "Incorrect costs or instance for {task:?}"
        );
        next.revision += 1;
        *self = next;
        Ok(())
    }
    pub fn inherit(&mut self, r: &Run) -> Result<()> {
        let actual = bag(r);
        let starter = actual[0][3].as_str().context("Missing starter")?;
        ensure!(
            starter.len() == 32
                && self
                    .slots
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|s| s[3] != starter)
        );
        let slots = json!([
            [0, "exa:crowbar", 1, starter, 60],
            [1, "exa:ration", 2, "", 0],
            [2, "exa:drinking_water", 2, "", 0],
            [8, "exa:bandage", 2, "", 0]
        ]);
        *self = Self {
            generation: 2,
            ..Self::initial(slots)
        };
        self.check(r)
    }
}

impl Bench<'_> {
    pub(super) fn record(&self, stage: &str) -> Result<()> {
        self.book.check(self.r)?;
        let id = read(
            &directory()?.join(format!("{}.uuid", pair::CLIENTS[self.index])),
            36,
        )?;
        ensure!(uuid(&id));
        let b = &self.book;
        let mut data = json!({"slots":bag(self.r),"generation":b.generation,"uuid":std::str::from_utf8(&id)?,"profession":b.job,"xp":b.xp});
        if stage == "settled" {
            data["won"] = json!(b.won);
        } else {
            let s = self.r.c.game.frame().world.survival.as_ref().unwrap();
            ensure!(s.remains.len() == 1 && s.remains[0].id == 1);
            data["bag"] = json!(s.remains[0].id);
            data["stacks"] = json!(s.remains[0].stacks);
        }
        eprintln!(
            "{stage} role {}, generation {}, experience {:?}, inventory revision {}",
            self.index + 1,
            b.generation,
            b.xp,
            b.revision
        );
        save(stage, self.index, &data)
    }
}

#[test]
fn repair_is_bound_to_the_second_instance_and_one_scrap() -> Result<()> {
    let mut b = Book::initial(json!([
        [0, "hammer", 1, "h", 30],
        [1, "plank", 2, "", 0],
        [2, "scrap", 2, "", 0],
        [3, "bar", 1, "a", 20],
        [4, "bar", 1, "b", 20]
    ]));
    let mut after = b.slots.clone();
    after[0][4] = json!(29);
    after[2][2] = json!(1);
    after[4][4] = json!(28);
    for (slot, field, value) in [
        (3, 4, json!(28)),
        (4, 3, json!("a")),
        (2, 2, json!(2)),
        (0, 4, json!(30)),
    ] {
        let mut wrong = after.clone();
        wrong[slot][field] = value;
        ensure!(b.settle(Task::Repair, &wrong).is_err());
    }
    b.settle(Task::Repair, &after)?;
    ensure!(b.revision == 1 && b.xp == [0, 0, 2]);
    Ok(())
}
