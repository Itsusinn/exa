//! 独立计算每笔操作的期望余额。请求与回执分开推进，等待帧不重复计数。
use super::*;

pub(super) const TARGETS: [u64; 8] = [1, 3, 1, 3, 3, 1, 1, 4];

#[derive(Default)]
pub(super) struct Book {
    sent: usize,
    received: usize,
    produced: u64,
    saved: Option<Value>,
    receipts: Vec<Value>,
}

fn status(n: usize, pending: bool) -> Value {
    if n == 0 {
        return Value::Null;
    }
    let success = (!pending).then_some(true);
    json!({"id":TARGETS[n - 1],"request_id":n,"success":success})
}

impl Book {
    // 首次成功帧记录时刻和序号，后续重复显示不能推迟结算或新增回执。
    pub fn sample(
        &mut self,
        frame: &Value,
        s: &super::authority::Sample,
        reopened: bool,
    ) -> Result<()> {
        let a = &frame["authority"];
        let n = s.balance.step()?;
        self.balance(&s.balance, n)?;
        if reopened {
            self.settled(8)?;
            ensure!(n == 8 && self.saved.as_ref() == Some(&s.facts));
            ensure!(a.get("status") == Some(&Value::Null));
            return Ok(());
        }
        if self.observe(&a["status"])? {
            self.receipts.push(
                json!({"request":self.received,"device":TARGETS[self.received-1],
                "present":number(frame,"present")?,"tick":s.tick}),
            );
        }
        if let Some(receipt) = self.receipts.last() {
            let elapsed = s
                .tick
                .checked_sub(number(receipt, "tick")?)
                .context("回执时钟回退")?;
            if elapsed >= 7 {
                ensure!(n >= self.received, "回执后设备和背包仍未落账");
            }
        }
        Ok(())
    }

    pub fn ready(&self, tick: u64, n: usize) -> Result<()> {
        self.settled(n)?;
        ensure!(self.receipts.len() == n);
        if let Some(last) = self.receipts.last() {
            ensure!(tick
                .checked_sub(number(last, "tick")?)
                .is_some_and(|dt| dt >= 7));
        }
        Ok(())
    }

    pub fn waiting(&self, tick: u64, n: usize) -> Result<bool> {
        ensure!(self.sent == n);
        if self.received < n {
            return Ok(true);
        }
        let last = self.receipts.last().context("未记录首次回执")?;
        Ok(tick
            .checked_sub(number(last, "tick")?)
            .context("权威时刻回退")?
            < 7)
    }

    pub fn receipts(&self) -> Result<Value> {
        self.settled(8)?;
        ensure!(self.receipts.len() == 8);
        Ok(json!(self.receipts))
    }

    // 只有审核路线指定的提交帧才能产生 pending。取消、拒绝、展开详情均不能提交。
    pub fn dispatch(&mut self, device: u64, after: &Value) -> Result<()> {
        ensure!(self.sent == self.received && TARGETS.get(self.sent) == Some(&device));
        ensure!(
            after == &status(self.sent + 1, true),
            "提交后没有对应的本人请求"
        );
        self.sent += 1;
        Ok(())
    }

    pub fn observe(&mut self, current: &Value) -> Result<bool> {
        let first = self.received < self.sent && current == &status(self.sent, false);
        if first {
            self.received += 1;
        }
        ensure!(
            current == &status(self.sent, self.received < self.sent),
            "请求或回执错序"
        );
        Ok(first)
    }

    pub fn settled(&self, n: usize) -> Result<()> {
        ensure!(self.sent == n && self.received == n, "请求或回执数不符");
        Ok(())
    }

    pub fn balance(&mut self, state: &Balance, n: usize) -> Result<()> {
        ensure!(state.step()? == n);
        ensure!(n <= self.sent && self.sent - n <= 1);
        let claimed = if n >= 4 { 3 } else { 0 };
        let made = state.reserve.checked_add(claimed).context("份数溢出")?;
        ensure!(made >= self.produced && made <= 6);
        ensure!(n >= 3 || made == 0);
        ensure!(n < 4 || made == 6);
        let fuel = if (1..7).contains(&n) {
            960_000_000 - 300_000 * made
        } else {
            0
        };
        ensure!(state.fuel == fuel && state.coal == if n == 0 { 2 } else { 1 });
        ensure!(state.water == claimed && state.generator == (3..6).contains(&n));
        ensure!(state.purifier == (2..5).contains(&n));
        let liters = if n == 8 { 0. } else { 3.25 - 0.5 * made as f64 };
        ensure!((state.moles * 0.01801528 - liters).abs() < 1e-10);
        ensure!((state.energy - liters * 83600.).abs() < 1e-6);
        ensure!(n != 8 || state.moles == 0. && state.energy == 0.);
        self.produced = made;
        Ok(())
    }

    pub fn stop(&mut self, frame: &Value, facts: &Value) -> Result<()> {
        self.settled(8)?;
        ensure!(self.produced == 6 && facts.is_object());
        ensure!(frame["flow"] == "Home" && frame["stage"] == "Stop");
        ensure!(frame["lock_released"] == true && frame["identity_same"] == true);
        ensure!(frame["local_running"] == false && frame["connected"] == false);
        ensure!(frame["local_error"] == false && frame["shutdown_pending"] == false);
        ensure!((13..1 << 20).contains(&number(frame, "manifest_bytes")?));
        ensure!(self.saved.get_or_insert_with(|| facts.clone()) == facts);
        Ok(())
    }

    // 由调用方取库存及四台设备的持久字段，排除重开后重建的读数。
    pub fn reopened(&self, facts: &Value, authority: &Value) -> Result<()> {
        ensure!(self.saved.as_ref() == Some(facts), "库存或设备未恢复");
        ensure!(number(authority, "source")? > 0 && number(authority, "generation")? > 0);
        ensure!(number(authority, "ack")? > 0);
        ensure!(authority.get("status") == Some(&Value::Null));
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Balance {
    pub fuel: u64,
    pub coal: u64,
    pub reserve: u64,
    pub water: u64,
    pub moles: f64,
    pub energy: f64,
    pub generator: bool,
    pub purifier: bool,
}

impl Balance {
    // 先由事实推导已落账步骤，再对照请求序列。允许快照先于回执，反之亦然。
    pub fn step(&self) -> Result<usize> {
        match (self.coal, self.water, self.generator, self.purifier) {
            (2, 0, false, false) => Ok(0),
            (1, 0, false, false) => Ok(1),
            (1, 0, false, true) => Ok(2),
            (1, 0, true, true) => Ok(3),
            (1, 3, true, true) => Ok(4),
            (1, 3, true, false) => Ok(5),
            (1, 3, false, false) if self.fuel > 0 => Ok(6),
            (1, 3, false, false) if self.moles > 0. => Ok(7),
            (1, 3, false, false) => Ok(8),
            _ => anyhow::bail!("背包和设备开关不对应任何操作阶段"),
        }
    }
}
