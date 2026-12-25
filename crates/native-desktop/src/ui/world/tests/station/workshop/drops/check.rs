use super::*;
pub(super) use crate::check::drops::rows::expected;
use serde_json::json;

pub(super) fn rows(r: &Run, scene: &GroundScene, total: usize, removed: usize) -> Result<()> {
    crate::check::drops::rows::rows(&r.c.game.frame(), scene, total, removed)
}

pub(super) fn inventory(r: &Run, owner: bool, removed: usize, revision: u64) -> Result<Value> {
    let actual = warehouse::ledger::bag(r);
    let bar = actual[0][3].as_str().context("No equipped tool")?;
    ensure!(bar.len() == 32 && u128::from_str_radix(bar, 16)? != 0);
    let mut want = json!([
        [0, "exa:crowbar", 1, bar, 60],
        [1, "exa:ration", 2, "", 0],
        [2, "exa:drinking_water", 2, "", 0],
        [
            8,
            "exa:bandage",
            if owner && removed > 0 { 3 } else { 2 },
            "",
            0
        ]
    ]);
    if owner && removed == 2 {
        want.as_array_mut()
            .unwrap()
            .insert(3, json!([3, "exa:stone", 1, "", 0]));
    }
    ensure!(
        actual == want && r.c.game.frame().world.inventory.revision == revision,
        "Unexpected inventory after removing {removed} items"
    );
    Ok(actual)
}
