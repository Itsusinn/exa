use super::*;

fn vector(v: &Value) -> Result<[f32; 3]> {
    let xyz = serde_json::from_value::<[f32; 3]>(v.clone())?;
    ensure!(xyz.into_iter().all(f32::is_finite));
    Ok(xyz)
}

// This route is stationary. Check all three eye coordinates against authoritative foot position.
fn eye(f: &Value) -> Result<[f32; 3]> {
    let [x, y, z] = vector(&f["authority"]["position"])?;
    Ok([x, y + 1.58, z])
}

fn same_eye(f: &Value, row: &Value) -> Result<()> {
    let actual = vector(&row["eye"])?;
    ensure!(
        eye(f)?
            .into_iter()
            .zip(actual)
            .all(|(a, b)| (a - b).abs() < 1e-4),
        "eye position differs from authoritative state"
    );
    Ok(())
}

fn mount([a, b, c]: [f32; 3]) -> ([f32; 3], [f32; 2]) {
    let nx = 0.48_f32 / 1.37;
    let nz = -(1. - nx * nx).sqrt();
    (
        [a + 1.5 + nx * 1.3815, b + 1.739, c + 1.5 + nz * 1.3815],
        [nx, nz],
    )
}

pub(in super::super) fn beside(f: &Value) -> Result<[f32; 3]> {
    let [x, _, z] = eye(f)?;
    let anchor = vector(&f["industry"]["drawing"]["meter"])?;
    let (expected, _) = mount(vector(&f["authority"]["tank"]["origin"])?);
    ensure!(
        expected
            .into_iter()
            .zip(anchor)
            .all(|(a, b)| (a - b).abs() < 1e-4),
        "quantity row outside the tank"
    );
    let [a, b, c] = anchor;
    let distance = (x - a).hypot(z - c);
    ensure!(distance > 0.);
    let k = (0.27 * distance).clamp(0.28, 0.44) / distance;
    Ok([a + (c - z) * k, b, c + (x - a) * k])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Search {
    Blocked,
    Tank,
    Pump,
}

impl Search {
    // The ray sets the view. The preview selects the actual cell, possibly on a slope face.
    fn rays(self) -> impl Iterator<Item = [i32; 3]> {
        let fan: &[[i32; 2]] = match self {
            Self::Blocked => &[[0, 0], [-1, 0], [0, -1], [-1, -1], [-2, -1], [-1, -2]],
            Self::Tank => &[
                [1, 3],
                [1, 4],
                [-2, 2],
                [-2, 3],
                [-3, 2],
                [-3, 1],
                [-1, 2],
                [-1, 3],
                [0, 3],
                [1, 2],
            ],
            Self::Pump => &[
                [-1, -3],
                [0, -2],
                [-2, -1],
                [2, -1],
                [2, -2],
                [-2, -2],
                [1, -2],
                [-1, -2],
            ],
        };
        let layers = if self == Self::Blocked { 1 } else { 5 };
        [0, -1, 1, -2, 2]
            .into_iter()
            .take(layers)
            .flat_map(move |dy| fan.iter().map(move |&[dx, dz]| [dx, dy, dz]))
    }

    fn site(self, [x, y, z]: [f32; 3], origin: [f32; 3]) -> bool {
        match self {
            Self::Blocked => true,
            Self::Pump => {
                let [u, v, w] = origin.map(|n| n + 0.5);
                w < z && (x - u).hypot(z - w).hypot(y - v) <= 3.5
            }
            Self::Tank => {
                let ([u, v, w], [nx, nz]) = mount(origin);
                let distance = (x - u).hypot(z - w).hypot(y - v);
                (0.8..=2.2).contains(&distance) && (x - u) * nx + (z - w) * nz > distance * 0.8
            }
        }
    }

    fn accepted(self, f: &Value) -> Result<bool> {
        let i = &f["industry"];
        let a = &f["authority"];
        if self == Self::Pump {
            ensure!(i["selected"] == "exa:pump" && a["pump_count"] == 2);
        } else {
            ensure!(
                i["selected"] == "exa:tank" && i["size"] == json!([3, 4]) && a["tank_count"] == 2
            );
        }
        let p = i.get("preview").context("missing preview field")?;
        if p.is_null() {
            return Ok(false);
        }
        let blocked = p["blocked"].as_bool().context("preview state")?;
        let origin = serde_json::from_value::<[i32; 3]>(p["origin"].clone())?;
        let d = &i["drawing"];
        let calls = d["calls"][1].as_u64().context("preview draw calls")?;
        Ok(blocked == (self == Self::Blocked)
            && calls > 0
            && number(d, "preview_parts")? > 0
            && self.site(eye(f)?, origin.map(|n| n as f32)))
    }

    fn next(
        self,
        f: &Value,
        rays: &mut impl Iterator<Item = [i32; 3]>,
    ) -> Result<Option<[f32; 3]>> {
        if self.accepted(f)? {
            return Ok(None);
        }
        let [x, y, z] = vector(&f["authority"]["position"])?.map(f32::floor);
        let [dx, dy, dz] = rays.next().context("placement ray out of range")?;
        Ok(Some([
            x + dx as f32 + 0.5,
            y + dy as f32,
            z + dz as f32 + 0.5,
        ]))
    }

    fn readback(self, before: &Value, f: &Value) -> Result<()> {
        ensure!(
            self.accepted(f)? && f["industry"]["preview"] == *before,
            "preview changed during readback"
        );
        Ok(())
    }
}

// One new device plus a one-cell margin intersects at most two 16-cell sections per axis.
fn refresh_limit(origin: [i32; 3], pump: bool) -> u64 {
    let size = if pump { [1; 3] } else { [3, 4, 3] };
    origin
        .into_iter()
        .zip(size)
        .map(|(x, width)| {
            let low = (i64::from(x) - 1).div_euclid(16);
            let high = (i64::from(x) + width).div_euclid(16);
            1 + u64::from(low != high)
        })
        .product()
}

fn placement(
    f: &Value,
    pump: bool,
    origin: &Value,
    tick: u64,
    inventory: u64,
) -> Result<Option<[f32; 3]>> {
    let a = &f["authority"];
    let paid = number(a, "inventory")?
        .checked_sub(inventory)
        .context("inventory revision regressed")?;
    ensure!(paid <= 1 && a["column_count"] == 1);
    let (name, tanks, pumps) = if pump {
        ("pump", 1, 2 - paid)
    } else {
        ("tank", 2 - paid, 2)
    };
    ensure!(a["tank_count"] == tanks && a["pump_count"] == pumps);
    let device = a.get(name).context("missing device record")?;
    ensure!(device.is_null() || device.is_object());
    ensure!(a["tank"].is_object() || !pump);
    ensure!(pump || a["pump"].is_null());
    let d = &f["industry"]["drawing"];
    let count = u64::from(pump) + u64::from(!device.is_null());
    ensure!(d["devices"] == count);
    if count > 0 {
        ensure!(number(d, "solid_parts")? > 0 && d["calls"][0].as_u64().is_some_and(|n| n > 0));
    }
    if device.is_null() {
        ensure!(f["pending"] == 0);
        return Ok(None);
    }
    ensure!(device["origin"] == *origin && device["running"] == false);
    let limit = refresh_limit(serde_json::from_value(origin.clone())?, pump);
    ensure!(number(f, "pending")? <= limit);
    if paid == 0 || number(a, "tick")?.saturating_sub(tick) < 7 {
        return Ok(None);
    }
    ledger::stock(a, true)?;
    let point = if pump {
        vector(origin)?.map(|n| n + 0.5)
    } else {
        beside(f)?
    };
    Ok(frame::ready(f).then_some(point))
}

fn meter_slot(f: &Value, anchor: &Value) -> Result<bool> {
    let a = &f["authority"];
    let i = &f["industry"];
    let d = &i["drawing"];
    ensure!(a["tank_count"] == 1 && a["pump_count"] == 2 && a["column_count"] == 1);
    ensure!(a["pump"].is_null() && i["column"].is_null() && i["design"].is_null());
    ensure!(d["devices"] == 1 && d["meter"] == *anchor && number(d, "solid_parts")? > 0);
    ensure!(f["after_consumes"] == false && f["capture"] == "Captured");
    let slot = number(a, "slot")?;
    ensure!(a["slots"][0] == slot || a["slots"][2] == slot);
    Ok(a["slots"][2] == slot
        && i["selected"] == "exa:column"
        && i.get("preview").is_some_and(Value::is_null)
        && number(d, "preview_parts")? == 0
        && d["calls"][1] == 0)
}

fn meter_point(f: &Value) -> Result<[f32; 3]> {
    let [x, _, z] = eye(f)?;
    let [a, _, c] = vector(&f["industry"]["drawing"]["meter"])?;
    let mut point = beside(f)?;
    point[1] -= (x - a).hypot(z - c) * 0.29;
    Ok(point)
}

fn meter_view(f: &Value, anchor: &Value, tank: u64) -> Result<bool> {
    ensure!(meter_slot(f, anchor)? && f["industry"]["target"] == tank);
    ensure!(rect(&f["layout"]["boxes"]["inspect"])?[1] > 400.);
    let a = &f["authority"];
    let r = &a["readings"];
    if r["liquid_m3"].is_null() || r["pressure_pa"].is_null() {
        return Ok(false);
    }
    ledger::readings(a)?;
    let d = &f["industry"]["drawing"];
    pixels::meter_rows(d, tank)?;
    pixels::projection(&d["bounds"])?;
    Ok(true)
}

impl Review<'_> {
    pub(super) fn aim(&mut self, point: [f32; 3]) -> Result<()> {
        ensure!(self.state.capture == "Captured" && self.state.panel == "None");
        let scope = self.state.scope;
        let last = &mut self.view;
        let frame = &self.f;
        self.log.batch(|row| {
            same_eye(frame, row)?;
            let mut expected = input::motion(last, point, row)?;
            expected["scope"] = json!(format!("Scope({scope})"));
            expected["panel"] = json!("None");
            expected["capture"] = json!("Captured");
            Ok(expected)
        })
    }

    pub(super) fn select(&mut self, index: usize) -> Result<()> {
        self.show(&format!("Select({index})"))?;
        let slot = self.book.last["slots"][index]
            .as_u64()
            .context("hotbar slot")?;
        ensure!(slot < 9);
        let tick = number(&self.book.last, "tick")?;
        self.key(&format!("Digit({})", slot + 1))?;
        let item = ["exa:tank", "exa:pump", "exa:column"][index];
        loop {
            self.show(&format!("Selected({index})"))?;
            if number(&self.book.last, "tick")? > tick && self.f["industry"]["selected"] == item {
                ensure!(self.book.last["slot"] == slot);
                return Ok(());
            }
        }
    }

    fn search(&mut self, search: Search) -> Result<()> {
        let mut rays = search.rays();
        let pump = search == Search::Pump;
        loop {
            self.show(if pump { "Search(1)" } else { "Search(0)" })?;
            if let Some(point) = search.next(&self.f, &mut rays)? {
                self.aim(point)?;
                continue;
            }
            if !pump {
                let preview = self.f["industry"]["preview"].clone();
                self.show(if search == Search::Blocked {
                    "blocked"
                } else {
                    "valid"
                })?;
                search.readback(&preview, &self.f)?;
            }
            return Ok(());
        }
    }

    fn place(&mut self, pump: bool) -> Result<()> {
        self.search(if pump { Search::Pump } else { Search::Tank })?;
        let origin = self.f["industry"]["preview"]["origin"].clone();
        let tick = number(&self.book.last, "tick")?;
        let inventory = number(&self.book.last, "inventory")?;
        self.event(
            json!({"virtual":"right","edges":["down","up"]}),
            "None",
            "Captured",
        )?;
        loop {
            self.show(if pump { "Placed(1)" } else { "Placed(0)" })?;
            if let Some(point) = placement(&self.f, pump, &origin, tick, inventory)? {
                if pump {
                    return self.aim(point);
                }
                let slot = self.book.last["slots"][2].as_u64().context("column slot")?;
                ensure!(slot < 9);
                return self.key(&format!("Digit({})", slot + 1));
            }
        }
    }

    pub(super) fn build(&mut self) -> Result<()> {
        self.select(0)?;
        self.key("B")?;
        self.show("Diameter")?;
        ensure!(self.has("建造规格"), "Build specification missing");
        self.click("直径+", "Height", "None", "Build")?;
        self.show("Height")?;
        self.click("高度+", "Spec", "None", "Build")?;
        for stage in ["Spec", "spec"] {
            self.show(stage)?;
            ensure!(self.has("capacity") && self.has("3") && self.has("4"));
        }
        self.click("应用并预览", "CaptureBuild", "Build", "None")?;
        self.capture("CaptureBuild", "Search(0)")?;
        self.search(Search::Blocked)?;
        self.place(false)?;
        let anchor = self.f["industry"]["drawing"]["meter"].clone();
        let tank = number(&self.book.last["tank"], "id")?;
        let selected = number(&self.book.last, "tick")?;
        loop {
            self.show("MeterSlot")?;
            if meter_slot(&self.f, &anchor)? && number(&self.book.last, "tick")? > selected {
                self.aim(meter_point(&self.f)?)?;
                break;
            }
        }
        loop {
            self.show("Meter")?;
            if meter_view(&self.f, &anchor, tank)? {
                break;
            }
        }
        self.show("meter")?;
        ensure!(meter_view(&self.f, &anchor, tank)?);
        self.key("E")?;
        for stage in ["Inspect", "inspect"] {
            self.show(stage)?;
            ensure!(self.f["industry"]["inspection"] == tank);
            ensure!(self.has("liquid") && self.has("pressure"));
            ledger::readings(&self.book.last)?;
        }
        self.leave("CapturePump", "Inspection", "Select(1)")?;
        self.select(1)?;
        self.place(true)?;
        self.show("Pump")?;
        let before = self.book.last.clone();
        let pump = number(&before["pump"], "id")?;
        ensure!(self.f["industry"]["target"] == pump && self.has("inspect"));
        self.key("E")?;
        self.show("Toggle")?;
        ensure!(self.f["industry"]["inspection"] == pump);
        self.click("启动泵", "Control", "Inspection", "Inspection")?;
        ensure!(self.book.last["pump"] == before["pump"]);
        loop {
            self.show("Control")?;
            ensure!(self.f["industry"]["inspection"] == pump);
            if self.f["industry"]["confirmed"] == true {
                ledger::controlled(&before, &self.book.last)?;
                break;
            }
        }
        self.show("control")?;
        ledger::controlled(&before, &self.book.last)?;
        ensure!(
            self.has("confirmed") && self.has("停止泵"),
            "Expected a running pump and a confirmed action"
        );
        ensure!(
            self.f["industry"]["inspection"] == pump && self.f["industry"]["confirmed"] == true
        );
        self.leave("CaptureDesign", "Inspection", "Design")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_premature_or_delayed_placement_input() -> Result<()> {
        assert_eq!(refresh_limit([-1, -1, -1], true), 8);
        let origin = json!([33, 25, 30]);
        let mut f = json!({"stage":"Placed(0)","present":1,"size":SIZE,"readback":false,
            "png":null,"near":392,"columns":49,"surface_ready":true,"solid":50,"pending":2,
            "authority":{"position":[35.5,25.002,28.5],"inventory":2,"tick":291,"ack":105,
                "tank_count":1,"pump_count":2,"column_count":1,"pump":null,
                "tank":{"origin":origin,"running":false,"id":1,"revision":1,"diameter":3,"height":4}},
            "industry":{"drawing":{"devices":1,"calls":[15,15],"solid_parts":50,
                "meter":[34.984028,26.739,30.206068]}}});
        let check = |frame: &Value, next: &Value| -> Result<()> {
            let data = format!(
                "{}\n{}\n",
                json!({"us":1,"data":frame}),
                json!({"us":2,"data":next})
            );
            let mut log = Stream::new(data.as_bytes())?;
            let shown = log.present("Placed(0)", false)?;
            if placement(&shown, false, &origin, 246, 1)?.is_some() {
                log.input(json!({"virtual":"key","key":"Digit(8)"}))
            } else {
                log.present("Placed(0)", false).map(|_| ())
            }
        };
        let motion = json!({"batch":1,"after_present":1,"virtual":"motion"});
        let key = json!({"batch":1,"after_present":1,"virtual":"key","key":"Digit(8)"});
        let mut next = f.clone();
        next["present"] = json!(2);
        next["pending"] = json!(0);
        check(&f, &next)?;
        assert!(check(&f, &motion).is_err());
        assert!(check(&f, &key).is_err());
        for (path, bad) in [
            ("/pending", json!(3)),
            ("/readback", json!(true)),
            ("/authority/inventory", json!(3)),
            ("/authority/tank_count", json!(2)),
            ("/authority/tank/origin/0", json!(32)),
            ("/industry/drawing/calls/0", json!(0)),
        ] {
            let mut wrong = f.clone();
            *wrong.pointer_mut(path).unwrap() = bad;
            assert!(check(&wrong, &next).is_err(), "{path}");
        }
        f["pending"] = json!(0);
        check(&f, &key)?;
        assert!(check(&f, &motion).is_err());
        assert!(check(&f, &next).is_err());
        for path in [
            "/near",
            "/columns",
            "/authority/ack",
            "/solid",
            "/surface_ready",
        ] {
            let mut wrong = f.clone();
            *wrong.pointer_mut(path).unwrap() = json!(0);
            assert!(check(&wrong, &key).is_err());
        }
        let pump = json!([34, 25, 25]);
        f["authority"]["pump"] = json!({"origin":pump,"id":2,"revision":3,"running":false});
        f["authority"]["pump_count"] = json!(1);
        f["industry"]["drawing"]["devices"] = json!(2);
        f["pending"] = json!(2);
        assert!(placement(&f, true, &pump, 284, 1).is_err());
        f["pending"] = json!(1);
        assert!(placement(&f, true, &pump, 284, 1)?.is_none());
        f["pending"] = json!(0);
        assert!(placement(&f, true, &pump, 285, 1)?.is_none());
        assert_eq!(
            placement(&f, true, &pump, 284, 1)?,
            Some([34.5, 25.5, 25.5])
        );
        Ok(())
    }

    #[test]
    fn requires_clear_column_slot_and_lowered_meter_aim() -> Result<()> {
        let anchor = json!([34.984028, 26.739, 30.206068]);
        let f = json!({"after_consumes":false,"capture":"Captured",
            "layout":{"boxes":{"inspect":[480,422,820,448]}},
            "authority":{"slot":7,"slots":[0,2,7],"tank_count":1,"pump_count":2,"column_count":1,
                "tank":{"origin":[33,25,30]},"pump":null,"position":[35.5,25.002,28.5],
                "readings":{"liquid_m3":null,"pressure_pa":null}},
            "industry":{"target":1,"selected":"exa:column","preview":null,"column":null,"design":null,
                "drawing":{"meter":anchor,"solid_parts":50,"devices":1,"preview_parts":0,"calls":[15,0]}}});
        assert!(meter_slot(&f, &anchor)?);
        assert!(!meter_view(&f, &anchor, 1)?);
        assert!(meter_view(&f, &anchor, 2).is_err());
        let [x, y, z] = meter_point(&f)?;
        assert_eq!([x, z], [35.40519, 30.33344]);
        assert!((y - 26.2221).abs() < 0.001);
        for (path, bad) in [
            ("/authority/slot", json!(0)),
            ("/industry/selected", json!("exa:tank")),
            ("/industry/preview", json!({"blocked":true})),
            ("/industry/drawing/preview_parts", json!(1)),
            ("/industry/drawing/calls/1", json!(1)),
        ] {
            let mut wrong = f.clone();
            *wrong.pointer_mut(path).unwrap() = bad;
            assert!(!meter_slot(&wrong, &anchor)?);
            assert!(meter_view(&wrong, &anchor, 1).is_err());
        }
        for (path, bad) in [
            ("/industry/column", json!({})),
            ("/authority/tank_count", json!(2)),
            ("/industry/drawing/meter/1", json!(26.8)),
            ("/layout/boxes/inspect/1", json!(400)),
        ] {
            let mut wrong = f.clone();
            *wrong.pointer_mut(path).unwrap() = bad;
            assert!(meter_view(&wrong, &anchor, 1).is_err());
        }
        Ok(())
    }

    fn frame() -> Value {
        json!({"authority":{"position":[35.5,25.002,28.5],"tank_count":2,"pump_count":2},
            "industry":{"selected":"exa:tank","size":[3,4],
                "preview":{"blocked":false,"origin":[33,25,30]},
                "drawing":{"preview_parts":74,"calls":[0,1]}}})
    }

    #[test]
    fn verifies_layers_limits_and_first_eligible_preview() -> Result<()> {
        let mut f = frame();
        for (mode, limit) in [(Search::Blocked, 6), (Search::Tank, 50), (Search::Pump, 40)] {
            assert_eq!(mode.rays().count(), limit);
        }
        let mut rays = Search::Tank.rays();
        // An extra aim after a valid preview must fail before consuming another candidate.
        assert_eq!(Search::Tank.next(&f, &mut rays)?, None);
        let mut hidden = f.clone();
        hidden["industry"]["drawing"]["calls"][1] = json!(0);
        assert_eq!(
            Search::Tank.next(&hidden, &mut rays)?,
            Some([36.5, 25., 31.5])
        );
        f["industry"]["preview"] = Value::Null;
        assert_eq!(Search::Tank.next(&f, &mut rays)?, Some([36.5, 25., 32.5]));
        let mut tank = Search::Tank.rays();
        for y in [25., 24., 26., 23., 27.] {
            assert_eq!(Search::Tank.next(&f, &mut tank)?, Some([36.5, y, 31.5]));
            for _ in 1..10 {
                assert!(Search::Tank.next(&f, &mut tank)?.is_some());
            }
        }
        assert!(Search::Tank.next(&f, &mut tank).is_err());
        f["industry"]["selected"] = json!("exa:pump");
        let mut pump = Search::Pump.rays();
        assert_eq!(Search::Pump.next(&f, &mut pump)?, Some([34.5, 25., 25.5]));
        f["industry"]["preview"] = json!({"blocked":false,"origin":[34,25,25]});
        assert_eq!(Search::Pump.next(&f, &mut pump)?, None);
        f["industry"]["preview"]["origin"][1] = json!(21);
        assert!(Search::Pump.next(&f, &mut pump)?.is_some());
        Ok(())
    }

    #[test]
    fn rejects_motion_after_eligible_pump_preview() -> Result<()> {
        let mut f = frame();
        f["industry"]["selected"] = json!("exa:pump");
        f["industry"]["preview"] = json!({"blocked":false,"origin":[34,25,25]});
        f["stage"] = json!("Search(1)");
        f["present"] = json!(1);
        f["size"] = json!(SIZE);
        f["readback"] = json!(false);
        f["png"] = Value::Null;
        let check = |event: Value| -> Result<()> {
            let line = format!(
                "{}\n{}\n",
                json!({"us":1,"data":f}),
                json!({"us":2,"data":event})
            );
            let mut stream = Stream::new(line.as_bytes())?;
            let shown = stream.present("Search(1)", false)?;
            let mut rays = Search::Pump.rays();
            ensure!(Search::Pump.next(&shown, &mut rays)?.is_none());
            stream.input(json!({"virtual":"right","edges":["down","up"]}))
        };
        check(json!({"batch":1,"after_present":1,"virtual":"right","edges":["down","up"]}))?;
        assert!(check(json!({"batch":1,"after_present":1,"virtual":"motion",
            "point":[34.5,25,25.5],"eye":[35.5,26.582,28.5],"yaw":3.193258285522461,
            "pitch":0.08530932664871216,"dx":-1406.0035705566406,"dy":219.6699857711792}))
        .is_err());
        Ok(())
    }

    #[test]
    fn rejects_changed_readback_or_misplaced_eye() -> Result<()> {
        let original = frame();
        let preview = &original["industry"]["preview"];
        Search::Tank.readback(preview, &original)?;
        for (path, value) in [
            ("/industry/preview/blocked", json!(true)),
            ("/industry/preview/origin/0", json!(34)),
            ("/industry/size/0", json!(2)),
            ("/industry/selected", json!("exa:pump")),
            ("/industry/drawing/preview_parts", json!(0)),
            ("/industry/drawing/calls/1", json!(0)),
        ] {
            let mut f = original.clone();
            *f.pointer_mut(path).unwrap() = value;
            assert!(Search::Tank.readback(preview, &f).is_err(), "{path}");
        }
        let mut f = original.clone();
        f["industry"]["preview"]["blocked"] = json!(true);
        let blocked = f["industry"]["preview"].clone();
        Search::Blocked.readback(&blocked, &f)?;
        f["industry"]["preview"]["origin"][2] = json!(29);
        assert!(Search::Blocked.readback(&blocked, &f).is_err());
        let actual = json!({"eye":[35.5,26.582,28.5]});
        same_eye(&original, &actual)?;
        for axis in 0..3 {
            let mut changed = actual.clone();
            changed["eye"][axis] = json!(30.);
            assert!(same_eye(&original, &changed).is_err());
        }
        Ok(())
    }

    #[test]
    fn rejects_reordered_ray_and_aim_at_pump_floor() -> Result<()> {
        let mut f = frame();
        f["industry"]["preview"] = Value::Null;
        let mut rays = Search::Tank.rays();
        let first = Search::Tank.next(&f, &mut rays)?.unwrap();
        let second = Search::Tank.next(&f, &mut rays)?.unwrap();
        let row = json!({"virtual":"motion","point":first,"eye":[35.5,26.582,28.5],
            "yaw":3.1415927410125732,"pitch":-1.4500000476837158,
            "dx":-128.70025634765625,"dy":-394.453763961792});
        input::motion(&mut None, first, &row)?;
        assert!(input::motion(&mut None, second, &row).is_err());
        let pump = json!({"point":[34.5,25.5,25.5],"eye":[35.5,26.582,28.5],
            "yaw":5.961434841156006,"pitch":-0.46386563777923584,
            "dx":-2513.2741928100586,"dy":-53.6773681640625});
        input::motion(&mut None, [34.5, 25.5, 25.5], &pump)?;
        assert!(input::motion(&mut None, [34.5, 25., 25.5], &pump).is_err());
        Ok(())
    }
}
