//! Reconstruct care from authoritative receipts independently of the desktop driver.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};

#[derive(Default, Clone)]
pub(super) struct Ledger {
    pub(super) issued: u64,
    request: u64,
    damage: u64,
    hp: u64,
    wrapped: bool,
    remaining: Option<u64>,
    pub(super) jumped: bool,
    pub(super) landed: bool,
}

impl Ledger {
    pub(super) fn issue(&mut self, id: u64) -> Result<()> {
        ensure!(id == self.issued + 1 && self.request == self.issued);
        match id {
            1 | 3 => ensure!(self.damage == 16 && !self.wrapped),
            2 => ensure!(self.remaining.is_some()),
            4 => ensure!(self.landed && self.remaining.is_none()),
            5 => ensure!(self.wrapped && self.damage == 16),
            6 => ensure!(self.damage == 12),
            _ => anyhow::bail!("Unexpected care request"),
        }
        self.issued = id;
        Ok(())
    }

    pub(super) fn observe(&mut self, a: &Value, reopened: bool) -> Result<()> {
        let c = &a["care"];
        let number = |v: &Value| v.as_u64().context("Missing care value");
        let hp = number(&a["hp"])?;
        let damage = number(&c["damage"])?;
        let id = number(&c["request"])?;
        let wrapped = c["bandaged"].as_bool().context("Missing dressing state")?;
        let bleeding = damage > 0 && !wrapped;
        ensure!(
            a["life"] == 1
                && a["dead"] == false
                && a["old_tool"] == true
                && a["wear"] == json!([60])
                && a.get("bag") == Some(&Value::Null)
                && a.get("death") == Some(&Value::Null)
                && (1..=100).contains(&hp)
        );
        ensure!(
            a["revision"] == u64::from(wrapped && !reopened)
                && c["bandages"] == if wrapped { 1 } else { 2 }
                && a["cuts"] == u64::from(bleeding)
                && c["bleeding"] == a["cuts"]
        );
        let dressing = c.get("dressing").context("Missing dressing")?;
        let rest = c.get("rest").context("Missing rest")?;
        let grounded = a["grounded"].as_bool().context("Missing ground state")?;
        if reopened {
            ensure!(
                self.request == 6
                    && id == 0
                    && hp == self.hp
                    && damage == 12
                    && wrapped
                    && dressing.is_null()
                    && rest.is_null()
            );
            return Ok(());
        }
        ensure!((self.request..=self.issued).contains(&id));
        ensure!(id == 0 || c["near_spawn"] == true);
        ensure!(rest == &if id == 5 { json!(5) } else { Value::Null });
        if self.hp == 0 {
            ensure!(hp == 100 && damage == 0);
        }
        match damage {
            0 => ensure!(id == 0 && self.damage == 0 && !wrapped && hp == 100),
            16 => {
                ensure!(self.damage != 12 && (1..=96).contains(&hp));
                if self.damage == 0 {
                    ensure!(id == 0 && hp == 96);
                } else if self.wrapped {
                    ensure!(wrapped && hp == self.hp);
                } else {
                    ensure!(hp <= self.hp);
                }
                ensure!(if wrapped {
                    (4..=5).contains(&id)
                } else {
                    id <= 4
                });
            }
            12 => {
                ensure!(wrapped && self.wrapped && matches!(id, 5 | 6));
                ensure!(hp == self.hp + u64::from(self.damage == 16));
            }
            _ => anyhow::bail!("Unexpected left leg damage"),
        }
        if id == 3 && !grounded {
            ensure!(self.remaining.is_some() && self.request == 3 || self.jumped);
            ensure!(!self.landed);
            self.jumped = true;
        }
        if self.jumped && grounded {
            self.landed = true;
        }
        if id == 1 || id == 3 && !self.jumped || id == 4 && !wrapped {
            let ticks = number(&dressing[1])?;
            ensure!(dressing == &json!([id, ticks]) && (1..=90).contains(&ticks));
            if let Some(prior) = self.remaining {
                ensure!(self.request == id && ticks <= prior);
            }
            self.remaining = Some(ticks);
        } else {
            ensure!(dressing.is_null());
            if id == 4 && !self.wrapped {
                ensure!(self.request == 4 && self.remaining.is_some_and(|t| t <= 75));
            }
            self.remaining = None;
        }
        self.hp = hp;
        self.damage = damage;
        self.wrapped = wrapped;
        self.request = id;
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in super::super) fn frame(id: u64, ticks: u64, damage: u64, wrapped: bool) -> Value {
        let cut = u64::from(damage == 16 && !wrapped);
        json!({"life":1,"dead":false,"old_tool":true,"wear":[60],"bag":null,"death":null,
            "hp":match damage {0=>100,12=>97,_=>96},"grounded":true,
            "revision":u64::from(wrapped && id>0),"cuts":cut,
            "care":{"damage":damage,"request":id,"bandaged":wrapped,"near_spawn":true,
                "bandages":if wrapped {1} else {2},"bleeding":cut,
                "dressing":(ticks>0).then_some([id,ticks]),"rest":(id==5).then_some(5)}})
    }

    #[test]
    fn require_ordered_receipts_ascent_landing_consumption_and_cold_reopen() -> Result<()> {
        let mut ledger = Ledger::default();
        ledger.observe(&frame(0, 0, 0, false), false)?;
        ledger.observe(&frame(0, 0, 16, false), false)?;
        assert!(ledger
            .clone()
            .observe(&frame(1, 90, 16, false), false)
            .is_err());
        for (id, ticks) in [(1, 89), (2, 0), (3, 88)] {
            ledger.issue(id)?;
            ledger.observe(&frame(id, ticks, 16, false), false)?;
        }
        let mut airborne = frame(3, 0, 16, false);
        assert!(ledger.clone().observe(&airborne, false).is_err());
        airborne["grounded"] = json!(false);
        ledger.observe(&airborne, false)?;
        assert!(ledger.clone().issue(4).is_err());
        ledger.observe(&frame(3, 0, 16, false), false)?;
        ledger.issue(4)?;
        ledger.observe(&frame(4, 86, 16, false), false)?;
        let wrapped = frame(4, 0, 16, true);
        assert!(ledger.clone().observe(&wrapped, false).is_err());
        ledger.observe(&frame(4, 70, 16, false), false)?;
        assert!(ledger
            .clone()
            .observe(&frame(4, 71, 16, false), false)
            .is_err());
        ledger.observe(&wrapped, false)?;
        ledger.issue(5)?;
        ledger.observe(&frame(5, 0, 16, true), false)?;
        assert!(ledger.clone().issue(6).is_err());
        ledger.observe(&frame(5, 0, 12, true), false)?;
        ledger.issue(6)?;
        ledger.observe(&frame(6, 0, 12, true), false)?;
        let saved = frame(0, 0, 12, true);
        ledger.observe(&saved, true)?;
        for (path, bad) in [
            ("/care/bandages", 2),
            ("/care/request", 6),
            ("/revision", 1),
            ("/hp", 96),
            ("/wear/0", 59),
        ] {
            let mut altered = saved.clone();
            *altered.pointer_mut(path).unwrap() = json!(bad);
            assert!(ledger.clone().observe(&altered, true).is_err());
        }
        Ok(())
    }
}
