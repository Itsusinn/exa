//! Isolate the weather display switch from authoritative exposure and healing.
use super::*;
use crate::ui::world::tests::station::fixture::Fixture;

const ROOF: [i32; 3] = [28, 10, 32];
const EDGE: [i32; 3] = [28, 10, 31];

fn exposure(r: &mut Run, change: i8, label: &str) -> Result<u16> {
    r.wait("Snow exposure", |g| {
        g.inventory().and_then(|v| v.body()).is_some_and(|b| {
            let t = b.needs.thermal;
            t.snow && !t.active && !t.night && !t.high && t.change == change
        })
    })?;
    let layout = r.frame()?;
    let t = body(r)?.needs.thermal;
    ensure!(
        t.change == change && layout.has(label),
        "Unexpected shelter display at rate {change}"
    );
    eprintln!(
        "Temperature {}, rate {change}, HP {}",
        t.temperature,
        r.c.game.frame().world.hp
    );
    Ok(t.temperature)
}

fn play(r: &mut Run) -> Result<()> {
    r.enter(0)?;
    r.capture()?;
    let first = exposure(r, -2, "露天")?;
    ensure!(
        first < 3490 && r.frame()?.has("失温"),
        "Missing hypothermia alert"
    );
    let w = r.c.game.frame().world;
    ensure!(w.hp == 81 && w.inventory.revision == 0 && w.terrain.get(ROOF) == 0);
    ensure!(w.inventory.slots[3]
        .as_ref()
        .is_some_and(|s| s.item_id == PLANK && s.quantity == 1));
    let before = bag(&r.c.game);
    let mut roof_up = before.clone();
    change(&mut roof_up, PLANK, -1)?;
    r.tap(Key::Digit(4))?;
    r.wait("Select plank", |g| g.frame().world.inventory.selected == 3)?;
    r.look(0., 1.3)?;
    ensure!(r.c.game.block_target() == Some(EDGE), "Wrong roof anchor");
    r.right();
    r.wait("Roof placement", |g| g.frame().world.terrain.get(ROOF) != 0)?;
    let sheltered = exposure(r, 2, "庇护")?;
    let w = r.c.game.frame().world;
    ensure!(w.terrain.get(ROOF) == w.terrain.get(EDGE) && w.inventory.revision == 1);
    ensure!(bag(&r.c.game) == roof_up && sheltered < 3500 && w.hp == 81);
    r.tap(Key::Z)?;
    receipt(r, 1, 1, "移动、攻击")?;
    let rest = body(r)?.needs.rest.context("Rest did not start")?;
    ensure!(
        rest.healing_blocked && rest.action_id == 1 && r.frame()?.has("暂停回血"),
        "Missing cold healing block"
    );
    exposure(r, 5, "庇护")?;
    let end = Instant::now() + Duration::from_secs(25);
    let mut recovered = false;
    loop {
        let layout = r.frame()?;
        let n = body(r)?.needs;
        let temp = n.thermal.temperature;
        let hp = r.c.game.frame().world.hp;
        let current = n.rest.context("Rest interrupted too early")?;
        ensure!(current.action_id == rest.action_id && current.healing_blocked == (temp < 3500));
        ensure!(Instant::now() < end && n.request_id == 1 && n.thermal.change == 5);
        if temp >= 3500 && !recovered {
            ensure!(
                hp == 81 && current.heal_in > 0 && layout.has("秒后回血"),
                "Healing timer unavailable"
            );
            recovered = true;
        }
        if hp > 81 {
            ensure!(recovered && hp == 82 && temp >= 3500);
            eprintln!("Healing resumed at temperature {temp}, HP {hp}");
            break;
        }
    }
    r.mine(ROOF, Some(PLANK))?;
    let t = exposure(r, -2, "露天")?;
    let w = r.c.game.frame().world;
    ensure!(w.hp == 82 && w.inventory.revision == 2 && w.terrain.get(ROOF) == 0);
    let n = body(r)?.needs;
    ensure!(n.rest.is_none() && n.request_id == 1 && n.fatigue >= 3 && bag(&r.c.game) == before);
    eprintln!(
        "Roof recovered, weather {}, temperature {t}, fatigue {}",
        r.start.features.v7, n.fatigue
    );
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_SHELTER_RUN, explicit EXA_V7 and exclusive local TLS QUIC"]
fn cold_shelter() -> Result<()> {
    let v7 = match std::env::var("EXA_V7")?.as_str() {
        "1" => true,
        "0" => false,
        _ => anyhow::bail!("Expected EXA_V7=0 or 1"),
    };
    let mut fixture = Fixture::shelter()?;
    let mut r = Run::open_weather(&fixture.root, &fixture.save, true, v7)?;
    r.mix_audio = true;
    let route = play(&mut r);
    let exit = r.quit();
    let saved = fixture.stopped();
    let source = fixture.unchanged();
    ensure!(r.start.features.v7 == v7 && r.start.features.v9 == v7);
    route.and(exit).and(saved).and(source)
}
