//! Compare sparse inventory rows by slot, quantity, identity and remaining durability.
use super::*;

fn id(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) struct Stock {
    pub tool: String,
    pub wear: u64,
    pub starters: [String; 2],
}

impl Stock {
    pub fn read(dir: &Path) -> Result<Self> {
        let initial = dir.join("initial");
        let _guard = pin(&initial)?;
        let data: Value = serde_json::from_slice(&read(&initial.join("fixture.json"), 4096)?)?;
        ensure!(data["box"] == json!(aisle::CHEST) && data["feet"] == json!(aisle::FEET));
        let stock = Self {
            tool: serde_json::from_value(data["tool"].clone())?,
            wear: data["wear"].as_u64().context("Missing durability")?,
            starters: serde_json::from_value(data["starters"].clone())?,
        };
        ensure!(
            (12..=48).contains(&stock.wear)
                && id(&stock.tool)
                && stock.starters[0] != stock.starters[1]
        );
        ensure!(stock.starters.iter().all(|s| id(s) && *s != stock.tool));
        Ok(stock)
    }
    pub fn kit(&self, index: usize) -> Value {
        json!([
            [0, "exa:crowbar", 1, self.starters[index], 60],
            [1, "exa:ration", 2, "", 0],
            [2, "exa:drinking_water", 2, "", 0],
            [8, "exa:bandage", 2, "", 0]
        ])
    }
    pub fn loot(&self, slot: u8) -> Value {
        json!([slot, "exa:crowbar", 1, self.tool, self.wear])
    }

    pub fn check(&self, index: usize, winner: bool, record: &Value) -> Result<()> {
        let mut expected = self.kit(index);
        if winner {
            let fresh = record["slots"][0][3]
                .as_str()
                .context("No successor tool")?;
            ensure!(id(fresh) && fresh != self.tool && self.starters.iter().all(|s| s != fresh));
            expected[0][3] = json!(fresh);
        } else {
            expected[1][2] = json!(4);
            expected[2][2] = json!(3);
            expected[3][2] = json!(4);
            let rows = expected.as_array_mut().unwrap();
            rows.insert(
                3,
                json!([3, "exa:crowbar", 1, self.starters[1 - index], 60]),
            );
            rows.insert(4, self.loot(4));
        }
        ensure!(
            *record == json!({"generation":if winner{2}else{1},"slots":expected}),
            "Warehouse ownership mismatch"
        );
        Ok(())
    }
}

pub(super) fn report(root: &Path, index: usize, phase: &str) -> Result<Value> {
    let name = format!("{phase}-{}.json", index + 1);
    Ok(serde_json::from_slice(&read(&root.join(name), 4096)?)?)
}

pub(in super::super) fn bag(r: &Run) -> Value {
    let w = r.c.game.frame().world;
    assert_eq!(w.inventory.slots.len(), 36);
    Value::Array(
        w.inventory
            .slots
            .iter()
            .enumerate()
            .filter_map(|(slot, item)| {
                let item = item.as_ref()?;
                let (key, wear) = item
                    .instance
                    .map(|x| {
                        (
                            format!("{:032x}", u128::from_be_bytes(x.uuid)),
                            x.durability,
                        )
                    })
                    .unwrap_or_default();
                Some(json!([slot, item.item_id, item.quantity, key, wear]))
            })
            .collect(),
    )
}

#[test]
fn reject_duplicate_or_substituted_tools_and_unspent_water() -> Result<()> {
    let stock = Stock {
        tool: "a".repeat(32),
        wear: 36,
        starters: ["b".repeat(32), "c".repeat(32)],
    };
    let mut winner = json!({"generation":2,"slots":stock.kit(0)});
    ensure!(stock.check(0, true, &winner).is_err());
    winner["slots"][0][3] = json!("d".repeat(32));
    stock.check(0, true, &winner)?;
    let mut survivor = json!({"generation":1,"slots":[[0,"exa:crowbar",1,stock.starters[1],60],
        [1,"exa:ration",4,"",0],[2,"exa:drinking_water",3,"",0],[3,"exa:crowbar",1,stock.starters[0],60],
        stock.loot(4),[8,"exa:bandage",4,"",0]]});
    stock.check(1, false, &survivor)?;
    for (i, j, bad) in [
        (2, 2, json!(4)),
        (3, 3, json!(stock.starters[1])),
        (4, 4, json!(60)),
        (4, 0, json!(3)),
    ] {
        let mut forged = survivor.clone();
        forged["slots"][i][j] = bad;
        ensure!(stock.check(1, false, &forged).is_err());
    }
    survivor["slots"].as_array_mut().unwrap().remove(4);
    ensure!(stock.check(1, false, &survivor).is_err());
    Ok(())
}
