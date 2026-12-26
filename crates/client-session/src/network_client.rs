//! Desktop QUIC adapter. A persistent reader owns the receive stream; sending
//! actions cannot cancel a partially consumed length-prefixed frame.
use exa_codec::frame;

use anyhow::{Context, Result};
use exa_protocol::{ClientMessage, ServerMessage, PROTOCOL_VERSION};
use quinn::{Connection, Endpoint, RecvStream, SendStream};
use std::{net::SocketAddr, path::PathBuf, sync::Arc, thread::JoinHandle, time::Duration};
use tokio::sync::{mpsc, oneshot};

mod inbox;

pub enum NetworkEvent {
    Message(ServerMessage),
    Disconnected(String),
}
pub trait Transport {
    fn send(&self, message: ClientMessage) -> Result<(), String>;
    fn poll(&mut self) -> Option<NetworkEvent>;
    fn close(&mut self) {}
    fn finished(&self) -> bool {
        true
    }
}

// Delivery and thread completion are independent. A finished worker can
// still have unread events, and a closed session can still be shutting down.
enum Delivery {
    Open {
        outgoing: mpsc::Sender<ClientMessage>,
        incoming: inbox::Receiver,
        shutdown: oneshot::Sender<()>,
    },
    Closed,
    Reported,
}

struct Worker<'a> {
    outgoing: mpsc::Receiver<ClientMessage>,
    incoming: &'a inbox::Sender,
    shutdown: oneshot::Receiver<()>,
}

pub struct QuicSession {
    delivery: Delivery,
    worker: JoinHandle<()>,
}
impl QuicSession {
    pub fn connect_identity(
        address: SocketAddr,
        name: String,
        certificate: Vec<u8>,
        identity: PathBuf,
    ) -> Result<Self> {
        Self::connect_with(address, name, identity, move || Ok(certificate))
    }
    pub fn connect_file_identity(
        address: SocketAddr,
        name: String,
        path: String,
        identity: PathBuf,
    ) -> Result<Self> {
        Self::connect_with(address, name, identity, move || {
            std::fs::read(&path).with_context(|| format!("read server certificate: {path}"))
        })
    }
    fn connect_with(
        address: SocketAddr,
        name: String,
        identity: PathBuf,
        certificate: impl FnOnce() -> Result<Vec<u8>> + Send + 'static,
    ) -> Result<Self> {
        Self::spawn(move |worker| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(run_session(address, name, identity, certificate, worker))
        })
    }

    fn spawn(run: impl FnOnce(Worker<'_>) -> Result<()> + Send + 'static) -> Result<Self> {
        let (outgoing, outgoing_rx) = mpsc::channel(64);
        let (incoming_tx, incoming) = inbox::channel();
        let (shutdown, shutdown_rx) = oneshot::channel();
        let worker = std::thread::Builder::new()
            .name("exa-network".into())
            .spawn(move || {
                let result = run(Worker {
                    outgoing: outgoing_rx,
                    incoming: &incoming_tx,
                    shutdown: shutdown_rx,
                });
                let reason = match result {
                    Ok(()) => "Connection closed".into(),
                    Err(e) => format!("{e:#}"),
                };
                incoming_tx.disconnect(reason);
            })?;
        Ok(Self {
            delivery: Delivery::Open {
                outgoing,
                incoming,
                shutdown,
            },
            worker,
        })
    }
}
impl Transport for QuicSession {
    fn send(&self, message: ClientMessage) -> Result<(), String> {
        match &self.delivery {
            Delivery::Open { outgoing, .. } => outgoing.try_send(message),
            _ => Err(mpsc::error::TrySendError::Closed(message)),
        }
        .map_err(|e| format!("Unable to queue action: {e}"))
    }
    fn poll(&mut self) -> Option<NetworkEvent> {
        let Delivery::Open { incoming, .. } = &mut self.delivery else {
            return None;
        };
        let event = match incoming.try_recv() {
            Ok((event, _permit)) => event,
            Err(mpsc::error::TryRecvError::Empty) => return None,
            // A worker that stopped before publishing its terminal event
            // must not leave the menu waiting for a connection forever.
            Err(mpsc::error::TryRecvError::Disconnected) => {
                NetworkEvent::Disconnected("网络任务意外结束，请重新连接。".into())
            }
        };
        if matches!(event, NetworkEvent::Disconnected(_)) {
            self.delivery = Delivery::Reported;
        }
        Some(event)
    }
    fn close(&mut self) {
        if let Delivery::Open { shutdown, .. } =
            std::mem::replace(&mut self.delivery, Delivery::Closed)
        {
            let _ = shutdown.send(());
        }
    }
    fn finished(&self) -> bool {
        self.worker.is_finished()
    }
}
impl Drop for QuicSession {
    fn drop(&mut self) {
        // Also wakes a reader waiting for inbox capacity. Never join the
        // network runtime on the UI thread.
        self.close();
    }
}

pub async fn connect_endpoint(
    address: SocketAddr,
    certificate: Vec<u8>,
) -> Result<(Endpoint, Connection)> {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(rustls::pki_types::CertificateDer::from(certificate))
        .context("load server certificate")?;
    let tls = rustls::ClientConfig::builder_with_provider(
        rustls::crypto::aws_lc_rs::default_provider().into(),
    )
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls)?;
    let bind = if address.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let mut endpoint = Endpoint::client(bind.parse()?)?;
    endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(crypto)));
    let connection = tokio::time::timeout(
        Duration::from_secs(5),
        endpoint.connect(address, "localhost")?,
    )
    .await??;
    Ok((endpoint, connection))
}

async fn receive_messages(mut recv: RecvStream, incoming: &inbox::Sender) -> Result<()> {
    loop {
        let message = read_message(&mut recv).await?;
        if let ServerMessage::Error { text, .. } = &message {
            anyhow::bail!("{text}");
        }
        incoming.send(message).await?;
    }
}

async fn send_actions(
    mut send: SendStream,
    mut outgoing: mpsc::Receiver<ClientMessage>,
) -> Result<()> {
    while let Some(message) = outgoing.recv().await {
        write_message(&mut send, &message).await?;
    }
    Ok(())
}

async fn run_session(
    address: SocketAddr,
    name: String,
    identity: PathBuf,
    certificate: impl FnOnce() -> Result<Vec<u8>>,
    worker: Worker<'_>,
) -> Result<()> {
    let Worker {
        outgoing,
        incoming,
        mut shutdown,
    } = worker;
    let Some(player_uuid) = crate::identity::load_or_create_cancellable(&identity, &mut shutdown)
        .await
        .context("client identity")?
    else {
        return Ok(());
    };
    if shutdown.try_recv() != Err(oneshot::error::TryRecvError::Empty) {
        return Ok(());
    }
    let certificate = certificate()?;
    let (endpoint, connection) = tokio::select! {
        biased;
        _ = &mut shutdown => return Ok(()),
        result = connect_endpoint(address, certificate) => result?,
    };
    let io = async {
        let (mut send, recv) = connection.open_bi().await?;
        write_message(
            &mut send,
            &ClientMessage::Login {
                version: PROTOCOL_VERSION,
                player_name: name,
                player_uuid,
            },
        )
        .await?;
        // Keep the reader alive across every action, including partial frames.
        tokio::select! {
            result = receive_messages(recv, incoming) => result,
            result = send_actions(send, outgoing) => result,
        }
    };
    let result = tokio::select! {
        biased;
        _ = &mut shutdown => Ok(()),
        result = io => result,
    };
    connection.close(0u32.into(), b"client shutdown");
    // Keep the runtime alive long enough to transmit CONNECTION_CLOSE.
    let _ = tokio::time::timeout(Duration::from_secs(1), endpoint.wait_idle()).await;
    result
}

pub async fn write_message(send: &mut SendStream, message: &ClientMessage) -> Result<()> {
    let data = rmp_serde::to_vec(message)?;
    /* Send the original slice paired with its checked prefix.
     * Origin Rust:
     * anyhow::ensure!(data.len() <= 1_048_576, "message too large");
     * send.write_all(&(data.len() as u32).to_be_bytes()).await?;
     * send.write_all(&data).await?;
     */
    let (prefix, body) = frame::encode(&data).context("message too large")?;
    send.write_all(&prefix).await?;
    send.write_all(body).await?;
    Ok(())
}
pub async fn read_message(recv: &mut RecvStream) -> Result<ServerMessage> {
    /* Preserve Quinn errors and decode only the checked body.
     * Origin Rust:
     * let mut prefix = [0; 4];
     * recv.read_exact(&mut prefix).await?;
     * let size = u32::from_be_bytes(prefix) as usize;
     * anyhow::ensure!(size <= 1_048_576, "frame too large: {size}");
     * let mut data = vec![0; size];
     * recv.read_exact(&mut data).await?;
     */
    let mut prefix = [0; frame::HEADER];
    recv.read_exact(&mut prefix).await?;
    let body = frame::decode(&prefix).map_err(|error| match error {
        frame::Error::TooLarge(size) => anyhow::anyhow!("frame too large: {size}"),
        frame::Error::ShortHeader => anyhow::anyhow!("read frame length"),
    })?;
    let mut data = body.buffer();
    recv.read_exact(&mut data).await?;
    let data = body.finish(data).context("read frame body")?;
    Ok(rmp_serde::from_slice(&data)?)
}

#[cfg(test)]
mod tests;
