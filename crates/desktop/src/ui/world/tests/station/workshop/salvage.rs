//! Recover two castle furnishings and use the materials, one authenticated survivor at a time.
mod craft;
mod room;

use super::super::archive::{names, single, ARCHIVES};
use super::*;
use crate::ui::tests::Forbidden;
use bench::ledger::Book;
use exa_client_runtime::settings::Mode;
use serde_json::{json, Value};
use std::io::Write;

const BAR: &str = "exa:crowbar";
const LOOT: &str = "0cb416d14abe8f7a809ffe7f00c62200";
const BED: [i32; 3] = [-384, 40, 201];
const BOX: [i32; 3] = [-385, 34, 198];

fn initial(dir: &Path, role: usize) -> Result<Book> {
    let slots: Value =
        serde_json::from_slice(&read(&dir.join(format!("initial-{role}.json")), 4096)?)?;
    let mut expected = json!([
        [0, BAR, 1, slots[0][3], 60],
        [1, "exa:ration", 2, "", 0],
        [2, "exa:drinking_water", 2, "", 0],
        [3, "exa:craft/stone_hammer", 1, slots[3][3], 40],
        [8, "exa:bandage", 2, "", 0]
    ]);
    if role == 1 {
        expected
            .as_array_mut()
            .unwrap()
            .insert(4, json!([4, "exa:craft/stone_knife", 1, slots[4][3], 24]));
    }
    ensure!(slots == expected, "Wrong initial stock");
    Ok(Book::initial(slots))
}

fn identities(save: &Path) -> Result<()> {
    for role in [1, 2] {
        let id = read(&save.join(format!("{role}.uuid")), 36)?;
        let p = format!("0{role}");
        let exact = [4, 2, 2, 2, 6].map(|n| p.repeat(n)).join("-");
        ensure!(id == exact.as_bytes(), "Wrong fixture identity");
    }
    Ok(())
}

fn verify_tools(books: &[Book; 2]) -> Result<()> {
    let mut ids = std::collections::BTreeSet::from([LOOT]);
    for b in books {
        for item in b.slots.as_array().context("Invalid stock")? {
            let id = item[3].as_str().context("Missing instance key")?;
            if item[4] != 0 {
                ensure!(
                    id.len() == 32
                        && id
                            .bytes()
                            .all(|x| x.is_ascii_hexdigit() && !x.is_ascii_uppercase())
                        && ids.insert(id),
                    "Invalid or reused tool ID"
                );
            }
        }
    }
    ensure!(ids.len() == 6);
    Ok(())
}

fn stopped(save: &Path, second: bool) -> Result<()> {
    let _world = lock(&save.join("world3d.bin.lock"))?;
    let _one = lock(&save.join("1.uuid.lock"))?;
    let _two = second
        .then(|| lock(&save.join("2.uuid.lock")))
        .transpose()?;
    identities(save)
}

fn route(r: &mut Run, dir: &Path, save: &Path, mut books: [Book; 2]) -> Result<()> {
    let mut prior = None;
    for i in 0..4 {
        let role = i % 2 + 1;
        let reopened = i >= 2;
        let book = &mut books[role - 1];
        if i > 0 {
            ensure!(r
                .c
                .game
                .set_identity_path(save.join(format!("{role}.uuid"))));
            let effects = r.c.game.start(&r.start, Mode::Survival)?;
            r.c.apply(effects, &Forbidden);
        }
        r.enter(0)?;
        r.wait("Keep terrain", |g| {
            g.frame().world.terrain.blocks.len() == 392
        })?;
        let f = r.c.game.frame();
        if let Some((generation, source)) = prior {
            ensure!(f.generation > generation && f.frontier_source != source);
        }
        prior = Some((f.generation, f.frontier_source));
        let v = r.c.game.craft_state();
        ensure!(
            v.pending_id.is_none()
                && v.selection.is_none()
                && v.owner
                    .is_some_and(|o| o.request_id == 0 && o.active.is_none())
        );
        book.revision = 0;
        book.check(r)?;
        identities(save)?;
        room::visit(r, book, role, reopened)?;
        craft::work(r, book, role, reopened)?;
        book.check(r)?;
        let stage = if reopened { "reopened" } else { "settled" };
        let data = json!({"slots":book.slots,"xp":book.xp,"generation":book.generation});
        let effects = r.c.game.disconnect();
        r.c.apply(effects, &Forbidden);
        r.wait("Keep shutdown", |g| {
            let f = g.frame();
            f.flow == Flow::Home && !f.connected && !f.local_running && !f.shutdown_pending
        })?;
        stopped(save, i > 0)?;
        fs::File::create_new(dir.join(format!("{stage}-{role}.json")))?
            .write_all(&serde_json::to_vec(&data)?)?;
        eprintln!(
            "Keep {stage} role={role} revision={} xp={:?}, locks released",
            book.revision, book.xp
        );
    }
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_SALVAGE_RUN and exclusive single-player TLS QUIC"]
fn castle_salvage() -> Result<()> {
    let target = pair::root();
    let _target = pin(&target)?;
    let base = target.join("r5-f2-validation");
    let _base = pin(&base)?;
    let dir = base.join(format!("run-{}", number("EXA_SALVAGE_RUN")?));
    let _dir = pin(&dir)?;
    ensure!(
        names(&dir, 3)?
            == ["survival", "initial-1.json", "initial-2.json"]
                .map(String::from)
                .into()
    );
    let save = dir.join("survival");
    let _save = pin(&save)?;
    let mut files = names(&save, 8)?;
    let mut guards = vec![];
    for (kind, _) in ARCHIVES {
        let name = format!("world3d.{kind}");
        ensure!(files.remove(&name));
        let side = save.join(name);
        guards.push(pin(&side)?);
        let entries = names(&side, 32)?;
        ensure!(!entries.is_empty());
        for entry in entries {
            single(&plain(&side.join(entry), false)?)?;
        }
    }
    ensure!(files == ["1.uuid", "2.uuid", "world3d.bin"].map(String::from).into());
    ensure!(read(&save.join("world3d.bin"), 1 << 20)?.starts_with(b"DNG3D001"));
    identities(&save)?;
    let books = [initial(&dir, 1)?, initial(&dir, 2)?];
    verify_tools(&books)?;
    fs::File::create_new(dir.join("started"))?;
    let host = dir.join("host");
    fs::create_dir(&host)?;
    let _host = pin(&host)?;
    let mut r = Run::open_paths(&host, &save)?;
    let result = route(&mut r, &dir, &save, books);
    let exit = r.quit();
    let cleanup = stopped(&save, save.join("2.uuid.lock").try_exists()?);
    result.and(exit).and(cleanup)
}

#[test]
fn starter_tools_cannot_alias_the_loot_or_another_survivor() -> Result<()> {
    let make = |range: std::ops::Range<u32>| {
        Book::initial(Value::Array(
            range
                .map(|n| json!([n, BAR, 1, format!("{n:032x}"), 60]))
                .collect(),
        ))
    };
    let mut books = [make(1..4), make(4..6)];
    verify_tools(&books)?;
    books[1].slots[0][3] = json!(LOOT);
    ensure!(verify_tools(&books).is_err());
    books[1].slots[0][3] = books[0].slots[0][3].clone();
    ensure!(verify_tools(&books).is_err());
    Ok(())
}
