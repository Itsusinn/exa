//! One QUIC connection owns its streams and talks to the authority only by command.
use super::{
    commands::{Commands, Login},
    read_frame, write_frame,
};
use crate::voxel::{terrain_budget::TerrainBudget, ProfileRejection};
use anyhow::{Context, Result};
use exa_protocol::{ClientMessage, ServerMessage};
use quinn::{Connection, Incoming, RecvStream, SendStream};
use std::{future::Future, time::Duration};
use tokio::{sync::mpsc, time::timeout};
use tracing::{debug, error, info, info_span, instrument, warn};
use tracing_futures::Instrument;

#[cfg(test)]
mod tests;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) fn accept(incoming: Incoming, commands: Commands) -> impl Future<Output = ()> {
    let peer = incoming.remote_address();
    async move {
        match incoming.await {
            Ok(connection) => {
                let addr = connection.remote_address();
                info!(%addr, "New QUIC connection");
                if let Err(e) = handle_connection(connection, commands).await {
                    error!(%addr, error = %e, "Connection error");
                }
            }
            Err(e) => error!(%peer, error = %e, "Incoming connection accept failed"),
        }
    }
    .instrument(info_span!("accept_conn", %peer))
}

#[instrument(level = "debug", skip(connection, commands), fields(addr = %connection.remote_address()))]
pub(super) async fn handle_connection(connection: Connection, commands: Commands) -> Result<()> {
    let (mut send, mut recv) = timeout(HANDSHAKE_TIMEOUT, connection.accept_bi()).await??;
    let (player_name, login) = handshake(&commands, &mut send, &mut recv).await?;
    let Login {
        id,
        initial,
        live,
        distant,
        terrain_budget,
        mut disconnected,
    } = login;
    let mut writer = Writer::new(live, distant, terrain_budget);

    // The initial clock belongs to the login sequence, not a live snapshot.
    // Finish the entire catalog before either half starts processing updates.
    let session = async {
        for message in initial {
            write_frame(&mut send, &rmp_serde::to_vec(&message)?).await?;
        }
        info!(player_id = id, %player_name, "Player logged in");
        tokio::select! {
            result = writer.write_updates(&mut send, &connection) => result,
            result = read_commands(&mut recv, &commands, id) => result,
        }
    };
    // The authority can interrupt even a blocked login write. Every registered
    // session must submit Logout before dropping the command sender.
    let result = tokio::select! {
        biased;
        _ = &mut disconnected => {
            connection.close(0u32.into(), b"server stream ended");
            Ok(())
        }
        result = session => result,
    };
    let cleanup = commands.player(id, ClientMessage::Logout).await;
    info!(player_id = id, "Player disconnected");
    connection.close(0u32.into(), b"bye");
    result.and(cleanup)
}

async fn handshake(
    commands: &Commands,
    send: &mut SendStream,
    recv: &mut RecvStream,
) -> Result<(String, Login)> {
    let frame = timeout(HANDSHAKE_TIMEOUT, read_frame(recv)).await??;
    let msg: ClientMessage = rmp_serde::from_slice(&frame).context("deserialize login")?;
    let ClientMessage::Login {
        version,
        player_name,
        player_uuid,
    } = msg
    else {
        anyhow::bail!("expected login message");
    };
    anyhow::ensure!(
        version == exa_protocol::PROTOCOL_VERSION,
        "protocol version mismatch"
    );
    anyhow::ensure!(player_name.len() <= 128, "player name too long");
    match commands.login(player_name.clone(), player_uuid).await {
        Ok(login) => Ok((player_name, login)),
        Err(e) => {
            write_frame(send, &rmp_serde::to_vec(&login_rejection(&e))?).await?;
            let _ = send.finish();
            let _ = timeout(Duration::from_secs(1), send.stopped()).await;
            Err(e)
        }
    }
}

// Keep localized feedback on the wire and the original error in server diagnostics.
pub(super) fn login_rejection(error: &anyhow::Error) -> ServerMessage {
    let text = match error.downcast_ref::<ProfileRejection>() {
        Some(ProfileRejection::InvalidUuid) => "无效玩家 UUID。".into(),
        Some(ProfileRejection::InvalidName) => "无效玩家昵称。".into(),
        Some(ProfileRejection::AlreadyOnline) => {
            "该玩家 UUID 已在线，请关闭另一个客户端或使用不同身份文件。".into()
        }
        None => error.to_string(),
    };
    ServerMessage::Error { code: 409, text }
}

// Keep one read future alive across all writes, including partial frames.
async fn read_commands(recv: &mut RecvStream, commands: &Commands, id: u32) -> Result<()> {
    while let Ok(frame) = read_frame(recv).await {
        let msg: ClientMessage = match rmp_serde::from_slice(&frame) {
            Ok(m) => m,
            Err(e) => {
                warn!(error = %e, "Deserialize client message failed");
                continue;
            }
        };
        match msg {
            ClientMessage::Logout => break,
            ClientMessage::Login { .. } => debug!("Ignoring repeated login"),
            command => commands.player(id, command).await?,
        }
    }
    Ok(())
}

struct Writer {
    live: mpsc::Receiver<ServerMessage>,
    distant: mpsc::Receiver<ServerMessage>,
    order: WriteOrder,
    terrain_budget: TerrainBudget,
}

enum WriteOrder {
    LiveFirst,
    UntilWorld,
}

impl Writer {
    fn new(
        live: mpsc::Receiver<ServerMessage>,
        distant: mpsc::Receiver<ServerMessage>,
        terrain_budget: TerrainBudget,
    ) -> Self {
        Self {
            live,
            distant,
            order: WriteOrder::LiveFirst,
            terrain_budget,
        }
    }

    async fn next(&mut self) -> Option<ServerMessage> {
        // A batch reserves all its live slots at once but fills them one by one.
        // Even a ready distant queue must wait through the matching World3d.
        let message = match self.order {
            WriteOrder::LiveFirst => tokio::select! {
                biased;
                msg = self.live.recv() => msg,
                msg = self.distant.recv() => msg,
            },
            WriteOrder::UntilWorld => self.live.recv().await,
        }?;
        match message {
            ServerMessage::ClockSync { .. } | ServerMessage::GroundPage(_) => {
                self.order = WriteOrder::UntilWorld
            }
            ServerMessage::World3d(_) => self.order = WriteOrder::LiveFirst,
            _ => {}
        }
        Some(message)
    }

    async fn write_updates(
        &mut self,
        send: &mut SendStream,
        connection: &Connection,
    ) -> Result<()> {
        while let Some(message) = self.next().await {
            let data = rmp_serde::to_vec(&message).context("serialize server message")?;
            write_frame(send, &data).await?;
            if matches!(message, ServerMessage::World3d(_)) {
                let stats = connection.stats().path;
                self.terrain_budget.on_snapshot(stats.cwnd, stats.rtt);
            }
        }
        Ok(())
    }
}
