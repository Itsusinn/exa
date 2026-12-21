//! 从同一帧的既有权威快照取标量。会话编号和玩家编号不能代替磁盘身份。
use super::input::MESSAGE;
use anyhow::{ensure, Context, Result};
use exa_native_client::{Flow, Frame};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Sample {
    pub session: u64,
    pub source: u64,
    pub player: u32,
    pub life: u32,
    pub tick: u64,
    pub ack: u32,
    pub slot: u8,
    pub inventory: u64,
    pub terrain: u64,
    pub position: [f32; 3],
    pub predicted: [f32; 3],
    pub echo: Option<u64>,
}

fn reply<'a>(player: u32, log: impl Iterator<Item = (&'a str, u64)>) -> Result<Option<u64>> {
    let expected = format!("Player {player}: {MESSAGE}");
    let mut echo = None;
    for (text, turn) in log {
        if text.contains(MESSAGE) {
            ensure!(text == expected && echo.is_none(), "聊天回显重复或来源不符");
            echo = Some(turn);
        }
    }
    Ok(echo)
}

#[test]
fn require_exactly_one_server_line_from_this_player() {
    let entry = ("Player 1: 河谷w7", 3);
    assert_eq!(reply(1, [entry].into_iter()).unwrap(), Some(3));
    assert!(reply(1, [entry, entry].into_iter()).is_err());
    assert!(reply(2, [entry].into_iter()).is_err());
    assert!(reply(1, [("Player 1: 河谷河谷w7", 3)].into_iter()).is_err());
}

impl Sample {
    pub fn read(frame: &Frame<'_>) -> Result<Self> {
        let world = frame.world;
        ensure!(frame.flow == Flow::World && frame.local_running && frame.connected);
        ensure!(
            !frame.demo && !frame.seat_pending && !frame.shutdown_pending && !frame.local_error
        );
        ensure!(world.ready && !world.dead() && world.hp > 0 && world.craft_view().is_some());
        let life = world.survival.as_ref().context("缺少生存快照")?.life;
        let online = world.online().context("缺少在线权威状态")?;
        let source = online.source();
        let private = online.private().context("缺少本人快照")?;
        ensure!(Some(source.connection) == frame.frontier_source && online.allows_input());
        ensure!(source.player_id == world.player_id && private.player_id == world.player_id);
        ensure!(
            life.generation > 0 && life.died_at.is_none() && private.generation == life.generation
        );
        let echo = reply(
            world.player_id,
            world.log.iter().map(|e| (e.text.as_str(), e.turn)),
        )?;
        Ok(Self {
            session: frame.generation,
            source: source.connection,
            player: world.player_id,
            life: life.generation,
            tick: online.tick().context("缺少权威 tick")?,
            ack: world.last_ack(),
            slot: world.inventory.selected,
            inventory: world.inventory.revision,
            terrain: world.revision,
            position: world.authoritative_body().position,
            predicted: world.body.position,
            echo,
        })
    }

    pub fn follows(self, previous: Self) -> Result<()> {
        ensure!(self.session == previous.session && self.source == previous.source);
        ensure!(self.life == previous.life && self.player == previous.player);
        ensure!(self.tick >= previous.tick && self.ack >= previous.ack);
        ensure!(
            previous.echo.is_none() || self.echo == previous.echo,
            "回显被替换或消失"
        );
        ensure!(
            self.inventory == previous.inventory && self.terrain == previous.terrain,
            "查看期间发生物品或地形变更"
        );
        Ok(())
    }

    pub fn stationary(self, origin: Self) -> Result<()> {
        for p in [self.position, self.predicted] {
            ensure!(
                crate::check::horizontal(p, origin.position) < 1e-5,
                "聊天期间角色发生移动"
            );
        }
        Ok(())
    }

    pub fn reopened(self, previous: Self) -> Result<()> {
        ensure!(self.session > previous.session && self.source != previous.source);
        ensure!(self.life == previous.life && self.slot == previous.slot && self.slot == 8);
        ensure!(self.echo.is_none() && self.tick >= previous.tick);
        Ok(())
    }

    pub fn record(self) -> Value {
        json!({"generation":self.session,"source":self.source,"player":self.player,
            "life":self.life,"tick":self.tick,"ack":self.ack,"slot":self.slot,
            "inventory_revision":self.inventory,"terrain_revision":self.terrain,
            "position":self.position,"predicted":self.predicted,
            "echo_turn":self.echo,"echo_count":usize::from(self.echo.is_some())})
    }
}
