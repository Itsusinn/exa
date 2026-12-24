use exa_codec::frame;

use anyhow::{Context, Result};
use quinn::{Connection, Endpoint, RecvStream, SendStream, ServerConfig};
use rcgen::generate_simple_self_signed;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::{debug, error, info, instrument, span, warn, Level};
use tracing_futures::Instrument;

use exa_protocol::{ClientMessage, ServerMessage};

use crate::voxel::{ProfileRejection, VoxelWorld};
mod checkpoint;
mod commands;
mod distant;
mod distillation;
#[cfg(test)]
mod expedition;
#[cfg(test)]
mod frame_tests;
use crate::voxel::industrial_runtime::{Input, Output, Runtime};
use commands::{Commands, Login, World};
use distillation::DesignService;
type IndustryJob = tokio::task::JoinHandle<Vec<Output>>;

#[instrument(level = "info")]
pub fn make_server_endpoint(addr: std::net::SocketAddr) -> Result<(Endpoint, Vec<u8>)> {
    let certified_key = generate_simple_self_signed(vec!["localhost".to_string()])
        .context("generate self-signed cert")?;

    let cert_der = certified_key.cert.der().to_vec();
    let key_der = certified_key.key_pair.serialize_der();

    let tls_config = rustls::ServerConfig::builder_with_provider(
        rustls::crypto::aws_lc_rs::default_provider().into(),
    )
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(cert_der.clone())],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der)),
    )
    .context("build rustls server config")?;

    let quic_config = quinn::crypto::rustls::QuicServerConfig::try_from(tls_config)
        .context("convert to quic server config")?;

    let mut server_config = ServerConfig::with_crypto(Arc::new(quic_config));
    // Bound unacknowledged stream data when the path degrades abruptly.
    let mut transport = quinn::TransportConfig::default();
    transport.send_window(128 * 1024);
    server_config.transport_config(Arc::new(transport));
    let endpoint = Endpoint::server(server_config, addr).context("create quinn endpoint")?;

    info!("TLS endpoint created with self-signed cert");
    Ok((endpoint, cert_der))
}

/// Run the QUIC accept loop until either the endpoint closes or `shutdown` resolves.
#[instrument(level = "info", skip(wm, shutdown))]
pub async fn run_server(
    addr: std::net::SocketAddr,
    wm: &mut VoxelWorld,
    shutdown: impl std::future::Future<Output = ()>,
) -> Result<()> {
    let (endpoint, certificate) = make_server_endpoint(addr)?;
    let cert_path = std::path::PathBuf::from(
        crate::config::var_os("CERT_PATH").unwrap_or_else(|| "save/server.cert.der".into()),
    );
    if let Some(parent) = cert_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&cert_path, certificate)?;
    serve_world(endpoint, wm, shutdown).await
}

pub async fn serve_endpoint(
    endpoint: Endpoint,
    wm: Arc<Mutex<VoxelWorld>>,
    shutdown: impl std::future::Future<Output = ()>,
) -> Result<()> {
    serve_loop(endpoint, World::Shared(wm), shutdown).await
}

/// Production authority. No network task can borrow the live world.
pub async fn serve_world(
    endpoint: Endpoint,
    world: &mut VoxelWorld,
    shutdown: impl std::future::Future<Output = ()>,
) -> Result<()> {
    serve_loop(endpoint, World::Exclusive(world), shutdown).await
}

async fn serve_loop(
    endpoint: Endpoint,
    mut wm: World<'_>,
    shutdown: impl std::future::Future<Output = ()>,
) -> Result<()> {
    info!("Server listening");

    tokio::pin!(shutdown);
    let mut tick = tokio::time::interval(std::time::Duration::from_secs_f32(exa_simulation::DT));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut connections = tokio::task::JoinSet::new();
    let mut checkpoint = tokio::time::interval(std::time::Duration::from_secs(30));
    checkpoint.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    checkpoint.tick().await;
    let mut saves = checkpoint::Checkpoints::default();
    let (commands, mut inbox) = commands::channel();
    let mut industry_clock = tokio::time::interval(std::time::Duration::from_millis(200));
    industry_clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut industry_job: Option<IndustryJob> = None;
    let mut industry = Runtime::default();
    let mut designer = DesignService::default();
    let mut distant = distant::Service::default();

    loop {
        tokio::select! {
            _ = &mut shutdown => {
                info!("Shutdown signal received, stopping accept loop");
                break;
            }
            _ = tick.tick() => {
                saves.reap();
                wm.with(|world| {
                    world.tick();
                    if world.take_survival_dirty() { saves.request(); }
                    distant.tick(world);
                    saves.start(world);
                }).await;
                designer.poll().await;
                // A busy authority tick must give the QUIC writer/readers an
                // opportunity to run, including on current-thread runtimes.
                tokio::task::yield_now().await;
            }
            Some(outputs) = distant.next(), if distant.running() => {
                wm.with(|world| distant.complete(world, outputs)).await;
                tokio::task::yield_now().await;
            }
            _ = industry_clock.tick() => {
                if industry_job.as_ref().is_some_and(|job| !job.is_finished()) {
                    continue;
                }
                let completed = match industry_job.take() {
                    Some(job) => job.await.unwrap_or_else(|e| {
                        error!(error=%e, "industrial worker failed; previous facts preserved");
                        vec![]
                    }),
                    None => vec![],
                };
                let groups = wm.with(|world| industry.advance_online(world, completed)).await;
                if !groups.is_empty() {
                    industry_job = Some(tokio::task::spawn_blocking(move || {
                        groups.into_iter().map(Input::solve).collect()
                    }));
                }
            }
            _ = checkpoint.tick() => saves.request(),
            Some(command) = inbox.recv() => {
                wm.with(|world| command.apply(world, &mut designer, &mut saves)).await;
            }
            _ = connections.join_next(), if !connections.is_empty() => {}
            incoming = endpoint.accept() => {
                match incoming {
                    Some(incoming) => {
                        let commands = commands.clone();
                        let peer = incoming.remote_address();
                        connections.spawn(
                            async move {
                                match incoming.await {
                                    Ok(connection) => {
                                        let addr = connection.remote_address();
                                        info!(%addr, "New QUIC connection");
                                        if let Err(e) = handle_connection(connection, commands).await {
                                            error!(%addr, error = %e, "Connection error");
                                        }
                                    }
                                    Err(e) => {
                                        error!(%peer, error = %e, "Incoming connection accept failed");
                                    }
                                }
                            }
                            .instrument(span!(Level::INFO, "accept_conn", %peer)),
                        );
                    }
                    None => {
                        warn!("Endpoint closed, stopping server");
                        break;
                    }
                }
            }
        }
    }

    endpoint.close(0u32.into(), b"shutdown");
    // Cancel immutable previews; no preview can publish into a later session.
    distant.shutdown().await;
    // Handlers can still be waiting for a command result or trying to submit
    // Logout. Drain until the last sender is dropped before joining any of them.
    drop(commands);
    while let Some(command) = inbox.recv().await {
        wm.with(|world| command.apply(world, &mut designer, &mut saves))
            .await;
    }
    while connections.join_next().await.is_some() {}
    // A shutdown checkpoint must never race a periodic one or finish before it.
    saves.finish().await;
    if saves.ready() {
        wm.with(|world| saves.start(world)).await;
        saves.finish().await;
    }
    designer.shutdown().await;
    // The bounded worker cannot outlive its server session. Discard its result on shutdown;
    // callers persist the last atomically committed batch, never a partial transfer.
    if let Some(job) = industry_job {
        let _ = job.await;
    }
    Ok(())
}

// Keep localized feedback on the wire and the original error in server diagnostics.
fn login_rejection(error: &anyhow::Error) -> ServerMessage {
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

#[instrument(level = "debug", skip(connection, commands), fields(addr = %connection.remote_address()))]
async fn handle_connection(connection: Connection, commands: Commands) -> Result<()> {
    let (send, recv) =
        tokio::time::timeout(std::time::Duration::from_secs(10), connection.accept_bi()).await??;
    let (mut send, mut recv) = (send, recv);

    // Read login message
    let frame =
        tokio::time::timeout(std::time::Duration::from_secs(10), read_frame(&mut recv)).await??;
    let msg: ClientMessage = rmp_serde::from_slice(&frame).context("deserialize login")?;

    let (pid, player_rx, distant_rx, terrain_budget) = match msg {
        ClientMessage::Login {
            version,
            player_name,
            player_uuid,
        } => {
            anyhow::ensure!(
                version == exa_protocol::PROTOCOL_VERSION,
                "protocol version mismatch"
            );
            anyhow::ensure!(player_name.len() <= 128, "player name too long");
            let Login {
                terrain_budget,
                id: pid,
                initial,
                live,
                distant,
            } = match commands
                .login(player_name.clone(), player_uuid, connection.clone())
                .await
            {
                Ok(login) => login,
                Err(e) => {
                    write_frame(&mut send, &rmp_serde::to_vec(&login_rejection(&e))?).await?;
                    let _ = send.finish();
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), send.stopped())
                        .await;
                    return Err(e);
                }
            };
            let login_result: Result<()> = async {
                for message in initial {
                    write_frame(&mut send, &rmp_serde::to_vec(&message)?).await?;
                }
                Ok(())
            }
            .await;
            if let Err(e) = login_result {
                commands.player(pid, ClientMessage::Logout).await?;
                return Err(e);
            }
            info!(player_id = pid, %player_name, "Player logged in");
            (pid, live, distant, terrain_budget)
        }
        _ => anyhow::bail!("expected login message"),
    };

    // Spawn forwarder: authority → client
    let send_arc = Arc::new(Mutex::new(send));
    let send_clone = send_arc.clone();
    let writer_connection = connection.clone();
    let forwarder_span = span!(Level::DEBUG, "msg_forwarder", player_id = pid);
    let forwarder = tokio::spawn(
        async move {
            let mut rx = player_rx;
            let mut distant_rx = distant_rx;
            loop {
                // Display traffic has its own bounded queue and cannot consume
                // the reliable live queue's slots. Preserve far view/tile FIFO.
                let msg = tokio::select! {
                    biased;
                    msg=rx.recv()=>msg,
                    msg=distant_rx.recv()=>msg,
                };
                let Some(msg)=msg else {break;};
                let data = match rmp_serde::to_vec(&msg) {
                    Ok(d) => d,
                    Err(e) => {
                        error!(error = %e, "Serialize server message");
                        break;
                    }
                };
                let mut s = send_clone.lock().await;
                if let Err(error) = write_frame(&mut s, &data).await {
                    warn!(player_id=pid,bytes=data.len(),live_queued=rx.len(),distant_queued=distant_rx.len(),error=%error,"server message write failed");
                    break;
                }
                if matches!(msg, ServerMessage::World3d(_)) {
                    let stats = writer_connection.stats().path;
                    terrain_budget.on_snapshot(stats.cwnd, stats.rtt);
                }
            }
            debug!("Message forwarder stopped");
            writer_connection.close(0u32.into(), b"server stream ended");
        }
        .instrument(forwarder_span),
    );

    let player_id = pid;

    // Main loop: handle client messages
    let result: Result<()> = async {
        loop {
            let frame = match read_frame(&mut recv).await {
                Ok(f) => f,
                Err(_) => break,
            };

            let msg: ClientMessage = match rmp_serde::from_slice(&frame) {
                Ok(m) => m,
                Err(e) => {
                    warn!(error = %e, "Deserialize client message failed");
                    continue;
                }
            };

            match msg {
                ClientMessage::Ping { seq } => {
                    let pong = ServerMessage::Pong { seq };
                    let data = rmp_serde::to_vec(&pong)?;
                    let mut send = send_arc.lock().await;
                    write_frame(&mut send, &data).await?;
                }
                ClientMessage::Logout => {
                    info!("Player logged out");
                    break;
                }
                ClientMessage::Login { .. } => debug!("Ignoring repeated login"),
                command => commands.player(player_id, command).await?,
            }
        }
        Ok(())
    }
    .await;

    // Cleanup
    let cleanup = commands.player(player_id, ClientMessage::Logout).await;
    forwarder.abort();
    info!(player_id, "Player disconnected");
    connection.close(0u32.into(), b"bye");
    result.and(cleanup)
}

#[instrument(level = "trace")]
async fn read_frame(recv: &mut RecvStream) -> Result<Vec<u8>> {
    /* Match the client's pre-allocation bound and retain stream error contexts.
     * Origin Rust:
     * let mut len_buf = [0u8; 4];
     * recv.read_exact(&mut len_buf).await.context("read frame length")?;
     * let len = u32::from_be_bytes(len_buf) as usize;
     * if len > 1_048_576 { anyhow::bail!("frame too large: {len}"); }
     * let mut buf = vec![0u8; len];
     * recv.read_exact(&mut buf).await.context("read frame body")?;
     * Ok(buf)
     */
    let mut len_buf = [0u8; frame::HEADER];
    recv.read_exact(&mut len_buf)
        .await
        .context("read frame length")?;
    let body = frame::decode(&len_buf).map_err(|error| match error {
        frame::Error::TooLarge(len) => anyhow::anyhow!("frame too large: {len}"),
        frame::Error::ShortHeader => anyhow::anyhow!("read frame length"),
    })?;
    let mut buf = body.buffer();
    recv.read_exact(&mut buf).await.context("read frame body")?;
    body.finish(buf).context("read frame body")
}

#[instrument(level = "trace", skip(data))]
async fn write_frame(send: &mut SendStream, data: &[u8]) -> Result<()> {
    /* Reject oversized messages before either write, including lengths above u32.
     * Origin Rust:
     * let len = data.len() as u32;
     * send.write_all(&len.to_be_bytes()).await.context("write frame length")?;
     * send.write_all(data).await.context("write frame body")?;
     */
    let (prefix, body) = frame::encode(data).context("message too large")?;
    send.write_all(&prefix)
        .await
        .context("write frame length")?;
    send.write_all(body).await.context("write frame body")?;
    Ok(())
}
