//! Keep the first life alive. Exercise real injuries, interruptions and a cold reopen.
use super::*;
use exa_native_client::input::Direction;

pub(super) const SHOTS: [&str; 9] = [
    "alive.png",
    "injury.png",
    "triage.png",
    "cancelled.png",
    "interrupted.png",
    "progress.png",
    "wrapped.png",
    "rested.png",
    "reopened.png",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::check::life) enum Phase {
    Type,
    Draft,
    Submit,
    Return,
    Bag,
    Select,
    Triage,
    First,
    Cancel,
    Second,
    Close,
    Jump,
    Air,
    Land,
    Again,
    Choose,
    Interrupted,
    Progress,
    Wrapped,
    Rest,
    Rested,
    Reopen,
    Verify,
    CloseBody,
    Pause,
}

impl Route {
    pub(super) fn care(&mut self, f: &Frame<'_>) -> Result<Value> {
        let w = f.world;
        let s = w.survival.as_ref().context("Missing survival data")?;
        let n = &s.needs;
        let leg = n.wounds[4];
        ensure!(s.life.generation == 1 && !w.dead() && s.remains.is_empty());
        ensure!(n
            .wounds
            .iter()
            .enumerate()
            .all(|(i, wound)| i == 4 || *wound == Default::default()));
        let items = &w.inventory.slots;
        let bandages = items[8].as_ref().context("Missing bandages")?;
        ensure!(bandages.item_id == "exa:bandage" && bandages.instance.is_none());
        ensure!(
            items.iter().flatten().count() == 4
                && items[0]
                    .as_ref()
                    .is_some_and(|v| v.item_id == "exa:crowbar")
        );
        for (i, key) in [(1, "exa:ration"), (2, "exa:drinking_water")] {
            ensure!(items[i]
                .as_ref()
                .is_some_and(|v| v.item_id == key && v.quantity == 2 && v.instance.is_none()));
        }
        let treated = leg.bandaged;
        ensure!(bandages.quantity == if treated { 1 } else { 2 });
        ensure!(w.inventory.revision == u64::from(treated && self.stops == 0));
        if self.stops == 1 {
            ensure!(
                self.healed_hp == Some(w.hp)
                    && leg.damage == 12
                    && treated
                    && leg.bleeding == 0
                    && n.rest.is_none()
                    && n.dressing.is_none()
                    && n.request_id == 0
            );
        }
        if let Some(d) = n.dressing {
            ensure!(
                d.part as usize == 4
                    && d.action_id == n.request_id
                    && (1..=90).contains(&d.remaining)
            );
        }
        Ok(
            json!({"damage":leg.damage,"bleeding":leg.bleeding,"bandaged":treated,
            "bandages":bandages.quantity,"request":n.request_id,"near_spawn":n.near_spawn,
            "dressing":n.dressing.map(|v| [v.action_id,u64::from(v.remaining)]),"rest":n.rest.map(|v|v.action_id)}),
        )
    }

    pub(super) fn advance_aid(
        &mut self,
        phase: Phase,
        c: &Controls,
        l: &Layout,
        ready: bool,
        saved: bool,
    ) -> Result<Option<Input>> {
        use Phase::*;
        let f = c.game.frame();
        let w = f.world;
        let n = &w.survival.as_ref().context("Missing needs")?.needs;
        let leg = n.wounds[4];
        let panel = c.ui.check_panel();
        let captured = c.game.capture() == Capture::Captured;
        let grounded = w.authoritative_body().grounded;
        let selected = || {
            c.game
                .inventory()
                .and_then(|v| v.body())
                .is_some_and(|b| b.selected as usize == 4)
        };
        let ack = |id, prefix: &str| n.request_id == id && n.feedback.starts_with(prefix);
        let active = |id| n.dressing.is_some_and(|v| v.action_id == id);
        let key = |k| Some(Input::Aid(k));
        let common = |k| Some(Input::Common(Batch::Key(k)));
        let up = || key(Key::Arrow(Direction::Up));
        let body = || panel == Panel::Body && l.panel == Panel::Body && !captured && l.has("body");
        let picture = |route: &mut Self, i: usize, labels: &[&str]| -> Result<bool> {
            let ok = ready && body() && labels.iter().all(|label| l.has(label));
            route.photo(i, ok, saved)
        };
        let (next, input) = match phase {
            Type => {
                ensure!(panel == Panel::Journal && l.editing && !captured);
                (Draft, Some(Input::Spawn))
            }
            Draft => {
                ensure!(l.has("spawn") && l.editing);
                (Submit, common(Key::Enter))
            }
            Submit => (Return, common(Key::Escape)),
            Return => {
                if c.ui.consumes()
                    || !grounded
                    || !n.near_spawn
                    || !w.log.iter().any(|l| l.text.contains("已返回出生点"))
                {
                    return Ok(None);
                }
                ensure!(panel == Panel::None && leg.bleeding == 1 && leg.damage == 16);
                (Bag, key(Key::Tab))
            }
            Bag => {
                ensure!(panel == Panel::Inventory);
                (Select, key(Key::B))
            }
            Select => {
                ensure!(panel == Panel::Body);
                (Triage, up())
            }
            Triage => {
                if !selected() || !picture(self, 2, &["cut", "two", "treat"])? {
                    return Ok(None);
                }
                (First, key(Key::Enter))
            }
            First => {
                if !active(1) {
                    return Ok(None);
                }
                ensure!(ack(1, "原地包扎中") && body() && l.has("cancel"));
                (Cancel, key(Key::Enter))
            }
            Cancel => {
                if !ack(2, "已取消包扎") || !picture(self, 3, &["cancelled", "cut", "two"])? {
                    return Ok(None);
                }
                ensure!(n.dressing.is_none());
                (Second, key(Key::Enter))
            }
            Second => {
                if !active(3) {
                    return Ok(None);
                }
                ensure!(ack(3, "原地包扎中"));
                (Close, key(Key::Tab))
            }
            Close => {
                if panel != Panel::None || !l.has("free") || l.consumes {
                    return Ok(None);
                }
                return self.click(l, "view", Step::Aid(Jump));
            }
            Jump => {
                ensure!(captured && active(3) && grounded);
                (Air, Some(Input::Jump(Edge::Press)))
            }
            Air => {
                if grounded {
                    return Ok(None);
                }
                ensure!(ack(3, "移动打断包扎") && n.dressing.is_none());
                (Land, Some(Input::Jump(Edge::Release)))
            }
            Land => {
                if !grounded {
                    return Ok(None);
                }
                (Again, key(Key::Tab))
            }
            Again => {
                ensure!(panel == Panel::Inventory);
                (Choose, key(Key::B))
            }
            Choose => {
                ensure!(panel == Panel::Body);
                (Interrupted, up())
            }
            Interrupted => {
                if !selected() || !picture(self, 4, &["interrupted", "cut", "two"])? {
                    return Ok(None);
                }
                (Progress, key(Key::Enter))
            }
            Progress => {
                if !active(4)
                    || n.dressing.unwrap().remaining > 75
                    || !picture(self, 5, &["progress", "cancel", "cut"])?
                {
                    return Ok(None);
                }
                ensure!(ack(4, "原地包扎中"));
                (Wrapped, None)
            }
            Wrapped => {
                if !ack(4, "已止血") || !picture(self, 6, &["wrapped", "treated", "one", "rest"])?
                {
                    return Ok(None);
                }
                ensure!(
                    leg.bandaged && leg.bleeding == 0 && leg.damage == 16 && n.dressing.is_none()
                );
                self.healed_hp = Some(w.hp + 1);
                return self.click(l, "rest", Step::Aid(Rest));
            }
            Rest => {
                if leg.damage != 12 {
                    return Ok(None);
                }
                ensure!(ack(5, "移动、攻击") && n.rest.is_some() && self.healed_hp == Some(w.hp));
                return self.click(l, "finish", Step::Aid(Rested));
            }
            Rested => {
                if !ack(6, "已结束短休") || !picture(self, 7, &["rested", "healed", "one"])? {
                    return Ok(None);
                }
                ensure!(n.rest.is_none() && self.healed_hp == Some(w.hp));
                (Pause, key(Key::Tab))
            }
            Reopen => {
                ensure!(panel == Panel::Inventory);
                (Verify, key(Key::B))
            }
            Verify => {
                if !picture(self, 8, &["healed", "one", "rest"])? {
                    return Ok(None);
                }
                ensure!(!l.has("rested") && self.stops == 1);
                (CloseBody, key(Key::Tab))
            }
            CloseBody | Pause => {
                if c.ui.consumes() {
                    return Ok(None);
                }
                ensure!(panel == Panel::None);
                self.step = Step::Pause;
                return Ok(common(Key::Escape));
            }
        };
        self.step = Step::Aid(next);
        Ok(input)
    }
}
