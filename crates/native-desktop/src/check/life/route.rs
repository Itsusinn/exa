mod aid;
use super::*;
use exa_native_client::Frame;
pub(super) const SHOTS: [&str; 8] = [
    "alive.png",
    "injury.png",
    "draft.png",
    "fallen.png",
    "restored.png",
    "successor.png",
    "relic.png",
    "collected.png",
];
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    #[default]
    Focus,
    Single,
    Survival,
    Enter,
    Acquire,
    Alive,
    Approach,
    Injury,
    Aid(aid::Phase),
    Text,
    Draft,
    Wait,
    Fallen,
    Restored,
    Spawn,
    Recapture,
    Successor,
    Return,
    Relic,
    Collected,
    Pause,
    Stop,
    Exit,
    Done,
}
pub(in crate::check) enum Click {
    Hover(&'static str, [f32; 2]),
    Down(&'static str, [f32; 2]),
    Up(&'static str),
}
impl Click {
    pub(in crate::check) fn advance(
        self,
        next: &mut Option<Self>,
        l: &Layout,
        captured: bool,
    ) -> Result<Option<Batch>> {
        Ok(match self {
            Click::Hover(name, pixel) => {
                ensure!(!captured && l.pixel(name)? == pixel);
                *next = Some(Click::Down(name, pixel));
                Some(Batch::Down(name, pixel))
            }
            Click::Down(name, pixel) => {
                ensure!(
                    captured == (name == "view"),
                    "Unexpected capture after pointer press"
                );
                if !captured {
                    let pressed = l.pixel(name)?;
                    if matches!(name, "rest" | "finish") {
                        ensure!(pressed[1] == pixel[1] && (pressed[0] - pixel[0]).abs() <= 1.25);
                    } else {
                        ensure!(pressed == pixel);
                    }
                }
                *next = Some(Click::Up(name));
                Some(Batch::Up(name))
            }
            Click::Up(_) => None,
        })
    }
}

pub(super) enum Input {
    Common(Batch),
    Aid(Key),
    Jump(Edge),
    Spawn,
    Draft,
    Travel {
        point: Option<[f32; 3]>,
        walk: Option<bool>,
        attack: bool,
    },
    Collect,
}

#[derive(Default)]
pub(super) struct Route {
    pub aid: bool,
    pub step: Step,
    healed_hp: Option<i32>,
    pub click: Option<Click>,
    pub stops: usize,
    pub saved: usize,
    pending: bool,
    walking: bool,
    first: Option<(u64, u64)>,
    pub(super) original: Option<[u8; 16]>,
    replacement: Option<[u8; 16]>,
    death: Option<Value>,
    bag_position: Option<[f32; 3]>,
}

fn in_range(a: [f32; 3], b: [f32; 3]) -> bool {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f32>()
        .sqrt()
        <= 16.
}

#[test]
fn marker_uses_authoritative_three_dimensional_distance() {
    assert!(in_range([0.; 3], [16., 0., 0.]));
    assert!(!in_range([0.; 3], [16., 0.1, 0.]));
    assert!(!in_range([35.5, 25., 28.5], [21.54, 25., 14.55]));
}

impl Route {
    pub fn new(aid: bool) -> Self {
        Self {
            aid,
            ..Self::default()
        }
    }
    pub fn profile(&self) -> &'static str {
        if self.aid {
            "exa-native-aid-v1"
        } else {
            PROFILE
        }
    }
    pub fn shots(&self) -> &'static [&'static str] {
        if self.aid {
            &aid::SHOTS
        } else {
            &SHOTS
        }
    }
    pub fn sending_spawn(&self) -> bool {
        self.step == Step::Aid(aid::Phase::Submit)
    }
    pub fn reserved(&self) -> Option<&'static str> {
        self.pending.then(|| self.shots()[self.saved])
    }
    pub fn released(&self) -> Option<&'static str> {
        if let Some(Click::Up(name)) = self.click {
            Some(name)
        } else {
            None
        }
    }
    fn click(&mut self, l: &Layout, name: &'static str, step: Step) -> Result<Option<Input>> {
        let pixel = l.pixel(name)?;
        self.step = step;
        self.click = Some(Click::Hover(name, pixel));
        Ok(Some(Input::Common(Batch::Hover(name, pixel))))
    }
    fn photo(&mut self, index: usize, ready: bool, saved: bool) -> Result<bool> {
        ensure!(self.saved == index && saved == self.pending);
        if saved {
            ensure!(ready);
            self.saved += 1;
            self.pending = false;
        } else {
            self.pending = ready;
        }
        Ok(saved)
    }
    pub fn observe(&mut self, f: &Frame<'_>, bags: usize, hand: usize) -> Result<Value> {
        if f.flow != Flow::World {
            return Ok(Value::Null);
        }
        let w = f.world;
        let s = w.survival.as_ref().context("Missing survival profile")?;
        let online = w.online().context("Missing authority")?;
        let source = f.frontier_source.context("Missing connection")?;
        ensure!(
            f.local_running
                && f.connected
                && w.ready
                && !w.flying
                && source == online.source().connection
                && w.player_id == online.source().player_id
        );
        let (generation, first) = *self.first.get_or_insert((f.generation, source));
        if self.stops == 0 {
            ensure!(generation == f.generation && first == source && s.life.generation == 1);
        } else {
            ensure!(self.stops == 1 && generation < f.generation && source != first);
        }
        ensure!(bags == s.remains.len() && bags <= 1);
        let bag = s.remains.first().map(
            |b| json!({"id":b.id,"position":b.position,"stacks":b.stacks,"reachable":b.reachable}),
        );
        let cuts = s.needs.wounds.iter().filter(|x| x.bleeding > 0).count();
        let mut wear = vec![];
        let mut original = false;
        if w.dead() {
            ensure!(
                s.life.generation == 1
                    && hand == 0
                    && w.hp == 0
                    && w.inventory.is_empty()
                    && w.pending.is_empty()
            );
            let b = s.remains.first().context("Missing death bag")?;
            ensure!(cuts > 0 && b.id == 1 && b.stacks == 4);
            ensure!(*self.bag_position.get_or_insert(b.position) == b.position);
            let details = json!([
                s.life.died_at.context("No death date")?.calendar(),
                format!("{:?}", s.death_cause.context("No death cause")?),
                w.body.position,
                b.id,
                b.position,
                cuts,
                s.needs.thermal.temperature
            ]);
            ensure!(self.death.get_or_insert_with(|| details.clone()) == &details);
        } else {
            ensure!(w.hp > 0 && s.life.died_at.is_none() && s.death_cause.is_none());
            for row in w
                .inventory
                .slots
                .iter()
                .flatten()
                .filter(|v| v.item_id == "exa:crowbar")
            {
                let tool = row.instance.context("Missing crowbar identity")?;
                ensure!(row.quantity == 1 && tool.uuid != [0; 16]);
                if s.life.generation == 1 {
                    ensure!(*self.original.get_or_insert(tool.uuid) == tool.uuid);
                }
                if Some(tool.uuid) == self.original {
                    ensure!(!original && tool.durability == 60);
                    original = true;
                } else {
                    ensure!(
                        s.life.generation == 2
                            && *self.replacement.get_or_insert(tool.uuid) == tool.uuid
                    );
                }
                wear.push(tool.durability);
            }
            match s.life.generation {
                1 => ensure!(original && wear.len() == 1 && bags == 0 && self.death.is_none()),
                2 => {
                    let pos = self.bag_position.context("Missing prior bag")?;
                    ensure!(
                        self.death.is_some()
                            && self.replacement.is_some()
                            && wear.len() == 1 + usize::from(original)
                    );
                    let visible = !original && in_range(w.authoritative_body().position, pos);
                    ensure!(
                        bags == usize::from(visible),
                        "Unexpected bag visibility at {:?}",
                        w.authoritative_body().position
                    );
                    if let Some(b) = s.remains.first() {
                        ensure!(b.position == pos && b.id == 1 && b.stacks == 4);
                    }
                    ensure!(!original || self.step == Step::Collected || self.saved == SHOTS.len());
                }
                _ => anyhow::bail!("Unexpected character generation"),
            }
        }
        let mut row = json!({"player":w.player_id,"ack":w.last_ack(),"tick":online.tick(),"life":s.life.generation,"dead":w.dead(),"hp":w.hp,
            "feet":w.body.position,"position":w.authoritative_body().position,"grounded":w.authoritative_body().grounded,"cuts":cuts,
            "bag":bag,"old_tool":original,"wear":wear,"revision":w.inventory.revision,"pending":w.pending.len(),
            "death":if w.dead(){self.death.as_ref()}else{None}});
        if self.aid {
            row["care"] = self.care(f)?;
        }
        Ok(row)
    }

    fn travel(&mut self, point: Option<[f32; 3]>, go: bool, attack: bool) -> Option<Input> {
        let walk = (go != self.walking).then_some(go);
        self.walking = go;
        (point.is_some() || walk.is_some() || attack).then_some(Input::Travel {
            point,
            walk,
            attack,
        })
    }

    pub fn advance(
        &mut self,
        c: &Controls,
        l: &Layout,
        ready: bool,
        saved: bool,
        hand: usize,
    ) -> Result<Option<Input>> {
        use Step::*;
        let after = c.ui.check_panel();
        let captured = c.game.capture() == Capture::Captured;
        let f = c.game.frame();
        let w = f.world;
        if let Some(click) = self.click.take() {
            ensure!(!saved);
            return Ok(click
                .advance(&mut self.click, l, captured)?
                .map(Input::Common));
        }
        if !matches!(
            self.step,
            Focus | Single | Survival | Enter | Stop | Exit | Done
        ) {
            ensure!(f.flow == Flow::World);
        }
        let key = |k| Some(Input::Common(Batch::Key(k)));
        let p = w.body.position;
        let nearby = || {
            w.actors
                .iter()
                .filter(|a| a.kind == 1 && a.hp > 0)
                .map(|a| {
                    let [x, y, z] = a.position;
                    (a.position, (x - p[0]).hypot(z - p[2]).hypot(y - p[1]))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
        };
        match self.step {
            Focus => {
                ensure!(f.flow == Flow::Home);
                self.step = Single;
                return Ok(Some(Input::Common(Batch::Focus)));
            }
            Single => return self.click(l, "single", Survival),
            Survival => return self.click(l, "survival", Enter),
            Enter => {
                ensure!(matches!(f.flow, Flow::Entering | Flow::World));
                if !ready || f.flow != Flow::World {
                    return Ok(None);
                }
                if self.stops == 0 {
                    if w.last_ack() == 0 {
                        return Ok(None);
                    }
                    ensure!(!w.dead() && w.hp == 100);
                    self.step = Acquire;
                } else if self.aid {
                    if c.ui.consumes() || after != Panel::None {
                        return Ok(None);
                    }
                    self.step = Aid(aid::Phase::Reopen);
                    return Ok(Some(Input::Aid(Key::Tab)));
                } else {
                    ensure!(w.dead());
                    self.step = Restored;
                }
            }
            Acquire | Recapture => {
                ensure!(!captured && after == Panel::None);
                if l.consumes || !l.has("free") {
                    return Ok(None);
                }
                return self.click(l, "view", if self.stops == 0 { Alive } else { Successor });
            }
            Alive | Successor => {
                let second = self.step == Successor;
                ensure!(
                    captured && hand > 0 && w.hp == 100 && l.has("hp") && l.has("second") == second
                );
                if self.photo(if second { 5 } else { 0 }, ready, saved)? {
                    self.step = if second { Return } else { Approach };
                }
            }
            Approach => {
                ensure!(captured && hand > 0);
                let ([x, y, z], distance) = nearby().context("No live enemy")?;
                if w.hp < 100 {
                    self.step = Injury;
                    return Ok(self.travel(None, false, false));
                }
                if distance < 1.5 {
                    return Ok(self.travel(None, false, false));
                }
                return Ok(self.travel(Some([x, y + 1.58, z]), true, false));
            }
            Injury => {
                ensure!(captured && hand > 0 && w.hp < 100 && l.has("bleeding"));
                if self.photo(1, ready, saved)? {
                    self.step = if self.aid {
                        Aid(aid::Phase::Type)
                    } else {
                        Text
                    };
                    return Ok(key(Key::Slash));
                }
            }
            Aid(phase) => return self.advance_aid(phase, c, l, ready, saved),
            Text => {
                ensure!(l.panel == Panel::Journal && l.editing);
                self.step = Draft;
                return Ok(Some(Input::Draft));
            }
            Draft => {
                ensure!(
                    l.panel == Panel::Journal
                        && l.editing
                        && l.has("draft")
                        && !captured
                        && hand == 0
                );
                if self.photo(2, ready, saved)? {
                    self.step = Wait;
                }
            }
            Wait => {
                if w.dead() {
                    self.step = Fallen;
                } else {
                    ensure!(l.panel == Panel::Journal && l.has("draft"));
                }
            }
            Fallen | Restored => {
                ensure!(
                    w.dead()
                        && !captured
                        && hand == 0
                        && !l.editing
                        && !l.has("hp")
                        && !l.has("draft")
                );
                ensure!(
                    [
                        match self.death.as_ref().context("No recorded death")?[1].as_str() {
                            Some("Combat") => "combat",
                            Some("BloodLoss") => "blood_loss",
                            _ => anyhow::bail!("Unexpected death cause"),
                        },
                        "location",
                        "public",
                        "successor",
                        "home"
                    ]
                    .into_iter()
                    .all(|x| l.has(x)),
                    "Incomplete death layout"
                );
                if self.photo(3 + self.stops, ready, saved)? {
                    if self.stops == 0 {
                        return self.click(l, "home", Stop);
                    }
                    return self.click(l, "successor", Spawn);
                }
            }
            Spawn => {
                if !w.dead() {
                    ensure!(self.replacement.is_some() && !captured);
                    self.step = Recapture;
                }
            }
            Return => {
                ensure!(captured && hand > 0 && !w.dead());
                let bag = w.survival.as_ref().and_then(|s| s.remains.first());
                let [x, y, z] = self.bag_position.context("No last known bag position")?;
                if bag.is_some_and(|b| b.reachable) && w.authoritative_body().grounded {
                    self.step = Relic;
                    return Ok(self.travel(Some([x, y + 0.25, z]), false, false));
                }
                if let Some(([x, y, z], _)) = nearby().filter(|(_, d)| *d < 2.35) {
                    return Ok(self.travel(Some([x, y + 1., z]), false, true));
                }
                return Ok(self.travel(Some([x, y + 1.58, z]), true, false));
            }
            Relic => {
                ensure!(captured && l.has("relic") && hand > 0);
                if self.photo(6, ready, saved)? {
                    self.step = Collected;
                    return Ok(Some(Input::Collect));
                }
            }
            Collected => {
                ensure!(captured && hand > 0 && !w.dead());
                if w.survival.as_ref().unwrap().remains.is_empty() && self.photo(7, ready, saved)? {
                    ensure!(!l.has("relic"));
                    self.step = Pause;
                    return Ok(key(Key::Escape));
                }
            }
            Pause => {
                ensure!(l.panel == Panel::Pause);
                return self.click(l, "home", Stop);
            }
            Stop => {
                if f.flow == Flow::Home {
                    ensure!(
                        !f.connected && !f.local_running && !f.shutdown_pending && !f.world.ready
                    );
                    self.stops += 1;
                    self.step = if self.stops == 1 { Single } else { Exit };
                }
            }
            Exit => return self.click(l, "quit", Done),
            Done => anyhow::bail!("Unexpected frame after exit"),
        }
        Ok(None)
    }
}
