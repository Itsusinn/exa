//! Check the ordered virtual input trace and authoritative response before each change of view.
use super::*;

const A: &str = "tp -191.5 53 0.5";
const B: &str = "tp 192.5 88 16.5";
const COMMANDS: [&str; 6] = ["fly on", A, B, A, B, A];

#[derive(Default)]
pub(super) struct Plan {
    count: usize,
    frame: u64,
    click: Option<(&'static str, Value)>,
    action: Option<&'static str>,
    clicks: usize,
    command: usize,
    key: usize,
    sent: u64,
    epoch: u64,
    moves: usize,
    turns: usize,
    pauses: usize,
}

fn point(frame: &Value, target: &str, pixel: &Value) -> Result<()> {
    let [x, y]: [f64; 2] = serde_json::from_value(pixel.clone())?;
    let l = &frame["layout"];
    if target == "视角" {
        ensure!(
            x == 640.
                && y == 400.
                && l["panel"] == "None"
                && l["consumes"] == false
                && l["boxes"]["free"].is_array()
        );
    } else {
        let [a, b, c, d]: [f64; 4] = serde_json::from_value(l["boxes"][target].clone())?;
        ensure!(a >= 0. && a < c && c <= 1280. && b >= 0. && b < d && d <= 800.);
        ensure!((x - (a + c) / 2.).abs() < 0.001 && (y - (b + d) / 2.).abs() < 0.001);
    }
    Ok(())
}

const TARGETS: [&str; 14] = [
    "单人游戏",
    "沙盒世界",
    "视角",
    "视角",
    "视角",
    "视角",
    "视角",
    "视角",
    "视角",
    "返回主菜单",
    "单人游戏",
    "沙盒世界",
    "返回主菜单",
    "退出游戏",
];

impl Plan {
    pub fn frame(&mut self, r: &Value, us: u64, shots: usize) -> Result<()> {
        let action = self.action.take().unwrap_or("None");
        ensure!(r["action"] == action);
        if action == "Hud" {
            ensure!(
                r["stage"] == "Dispatch"
                    && self.key == 3
                    && (self.sent == 0 || us >= self.sent + 600000)
            );
            self.sent = us;
            self.epoch = number(r, "epoch")?;
        }
        if r["stage"] == "Photo" {
            let counts = [(2, 1, 0), (2, 2, 2), (3, 3, 2), (6, 4, 2), (6, 4, 2)];
            ensure!(counts.get(shots) == Some(&(self.command, self.turns, self.moves)));
        }
        if let Some((kind, _)) = &self.click {
            ensure!(*kind == "left-down" || *kind == "left-up");
            ensure!(r["present"] == self.frame + 1);
        }
        Ok(())
    }

    pub fn input(&mut self, r: &Value, f: &Value, frame: u64) -> Result<()> {
        ensure!(frame > self.frame && r["after_present"] == frame && r["batch"] == self.count + 1);
        self.count += 1;
        ensure!(self.count <= 128);
        let kind = r["virtual"].as_str().context("Input kind")?;
        if let Some((expected, _)) = &self.click {
            ensure!(*expected == kind && frame == self.frame + 1);
        }
        self.frame = frame;
        match kind {
            "focus" => ensure!(frame == 1 && self.count == 1),
            "hover" | "left-down" | "left-up" => {
                let target = *TARGETS.get(self.clicks).context("Extra click")?;
                ensure!(r["target"] == target);
                match kind {
                    "hover" => {
                        point(f, target, &r["pixel"])?;
                        self.click = Some(("left-down", r["pixel"].clone()));
                    }
                    "left-down" => {
                        let (_, pos) = self.click.take().context("No hover")?;
                        ensure!(pos == r["pixel"]);
                        point(f, target, &pos)?;
                        ensure!(
                            r["ui_consumed"] == (target != "视角")
                                && r["handled"] == r["ui_consumed"],
                            "Pointer consumption differs from the intended target"
                        );
                        self.click = Some(("left-up", pos));
                    }
                    _ => {
                        self.click.take().context("No press")?;
                        self.clicks += 1;
                        self.action = match target {
                            "沙盒世界" => Some("Sandbox"),
                            "退出游戏" => Some("Exit"),
                            "返回主菜单" => Some("Disconnect"),
                            _ => None,
                        };
                    }
                }
            }
            "key" => {
                ensure!(r["edges"] == json!(["down", "up"]));
                match r["key"].as_str() {
                    Some("Slash") => {
                        ensure!(
                            self.key == 0
                                && self.command < 6
                                && self.clicks == 3 + self.command
                                && f["stage"] == "Slash"
                                && f["capture"] == "Captured"
                        );
                        self.key = 1;
                    }
                    Some("Enter") => {
                        ensure!(self.key == 2 && f["stage"] == "Submit");
                        let name = format!("/{}", COMMANDS[self.command]);
                        ensure!(
                            f["layout"]["panel"] == "Journal"
                                && f["layout"]["boxes"][name].is_array()
                        );
                        self.key = 3;
                        self.action = Some("Hud");
                    }
                    Some("Escape") if f["stage"] == "Wait" => {
                        ensure!(self.key == 3 && self.sent > 0 && f["view"]["flying"] == true);
                        if self.command > 0 {
                            ensure!(number(f, "epoch")? > self.epoch);
                            at(
                                &f["view"]["position"],
                                if matches!(self.command, 2 | 4) {
                                    DESERT
                                } else {
                                    FOREST
                                },
                            )?;
                        }
                        self.key = 0;
                        self.command += 1;
                    }
                    Some("Escape") if f["stage"] == "Photo" => {
                        ensure!(
                            self.pauses < 2
                                && f["png"] == ["return.png", "landing.png"][self.pauses]
                        );
                        self.pauses += 1;
                    }
                    _ => anyhow::bail!("Unexpected survey key"),
                }
            }
            "text" => {
                ensure!(f["stage"] == "Text" && f["layout"]["editing"] == true && self.key == 1);
                ensure!(COMMANDS.get(self.command).copied() == r["command"].as_str());
                self.key = 2;
            }
            "motion" => {
                ensure!(f["capture"] == "Captured" && self.turns < 4);
                ensure!(f["stage"] == if self.turns == 1 { "Turn" } else { "Aim" });
                let [x, y, z]: [f64; 3] = serde_json::from_value(f["view"]["eye"].clone())?;
                let target = if self.turns == 1 {
                    [x, y - 20. * 0.55_f64.tan(), z - 20.]
                } else {
                    [x + if self.turns == 3 { -7. } else { 7. }, y - 5.6, z - 20.]
                };
                at(&r["point"], target)?;
                self.turns += 1;
            }
            "strafe" => {
                ensure!(self.turns == 2 && self.moves < 2 && r["pressed"] == (self.moves == 0));
                ensure!(f["stage"] == if self.moves == 0 { "Move" } else { "Crossing" });
                self.moves += 1;
            }
            _ => anyhow::bail!("Unexpected virtual event"),
        }
        Ok(())
    }

    pub fn finish(&self) -> Result<usize> {
        ensure!(
            self.command == 6
                && self.key == 0
                && self.clicks == TARGETS.len()
                && self.action.is_none()
                && self.click.is_none()
        );
        ensure!(self.pauses == 2 && self.turns == 4 && self.moves == 2);
        let clicks = 3 * TARGETS.len();
        let journal = 4 * COMMANDS.len();
        ensure!(self.count == 1 + clicks + journal + self.turns + self.moves + self.pauses);
        Ok(self.count)
    }
}

#[test]
fn pause_keys_are_required_in_order() -> Result<()> {
    let mut p = Plan {
        command: 6,
        clicks: TARGETS.len(),
        moves: 2,
        turns: 4,
        count: 73,
        ..Default::default()
    };
    ensure!(p.finish().is_err());
    let escape = |frame| json!({"virtual":"key","key":"Escape","edges":["down","up"],"after_present":frame,"batch":73+frame});
    let picture = |name: &str| json!({"stage":"Photo","png":name});
    p.input(&escape(1), &picture("return.png"), 1)?;
    ensure!(p.finish().is_err());
    p.input(&escape(2), &picture("landing.png"), 2)?;
    ensure!(p.finish()? == 75);
    ensure!(p.input(&escape(3), &picture("landing.png"), 3).is_err());
    let mut fresh = Plan {
        count: 73,
        ..Default::default()
    };
    ensure!(fresh.input(&escape(1), &picture("landing.png"), 1).is_err());
    Ok(())
}
