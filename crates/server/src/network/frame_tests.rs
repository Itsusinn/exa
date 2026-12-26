use super::{make_server_endpoint, read_frame, write_frame};
use exa_protocol::wire::Frame;
use quinn::{ClientConfig, Endpoint, ReadExactError};
use std::{sync::Arc, time::Duration};

#[test]
fn login_rejections_keep_feedback_out_of_server_diagnostics() -> anyhow::Result<()> {
    use super::{peer::login_rejection, ServerMessage, VoxelWorld};
    let mut world = VoxelWorld::new(12345)?;
    let (tx, _rx) = tokio::sync::mpsc::channel(64);
    world.register_profile(1, [1; 16], "Alice".into(), tx.clone())?;
    for (uuid, name, diagnostic, feedback) in [
        (0, "Bob", "Invalid player UUID", "无效玩家 UUID。"),
        (2, "  ", "Invalid player name", "无效玩家昵称。"),
        (
            1,
            "Bob",
            "Player UUID already online",
            "该玩家 UUID 已在线，请关闭另一个客户端或使用不同身份文件。",
        ),
    ] {
        let error = world
            .register_profile(2, [uuid; 16], name.into(), tx.clone())
            .unwrap_err();
        assert!(
            error.to_string() == diagnostic && format!("{error:?}").is_ascii(),
            "Unexpected login diagnostic"
        );
        assert!(
            matches!(login_rejection(&error),ServerMessage::Error{code:409,text} if text==feedback),
            "Incorrect login feedback"
        );
        assert_eq!(world.player_count(), 1);
    }
    let other = anyhow::anyhow!("authority stopped");
    assert!(
        matches!(login_rejection(&other),ServerMessage::Error{code:409,text} if text=="authority stopped")
    );
    Ok(())
}

#[tokio::test]
async fn legacy_peer_checks_boundaries_and_error_order() -> anyhow::Result<()> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (server, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert.into())?;
        let mut peer = Endpoint::client("127.0.0.1:0".parse()?)?;
        peer.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
        let (remote, local) =
            tokio::try_join!(peer.connect(server.local_addr()?, "localhost")?, async {
                server.accept().await.unwrap().await
            })?;

        // A rejected length must leave the next bytes untouched, even before FIN.
        let (mut tx, mut rx) = remote.open_bi().await?;
        tx.write_all(&u32::MAX.to_be_bytes()).await?;
        let (mut send, mut recv) = local.accept_bi().await?;
        assert_eq!(
            read_frame(&mut recv).await.unwrap_err().to_string(),
            "frame too large: 4294967295"
        );
        tx.write_all(&[0, 0, 0, 0, 0, 0, 0, 1, 42]).await?;
        assert!(read_frame(&mut recv).await?.parts().1.is_empty());
        assert_eq!(read_frame(&mut recv).await?.parts().1, [42]);

        // Neither prefix nor body of an invalid write may precede the legal frames.
        let oversized = super::ServerMessage::Error {
            code: 1,
            text: "x".repeat(1_048_576),
        };
        assert_eq!(
            oversized.encode_frame().unwrap_err().to_string(),
            "message too large"
        );
        let payload = vec![0x5a; 1_048_576];
        let write = async {
            write_frame(&mut send, Frame::from_body(vec![])?).await?;
            write_frame(&mut send, Frame::from_body(payload.clone())?).await?;
            send.finish()?;
            Ok::<_, anyhow::Error>(())
        };
        let read = async {
            let bytes = rx.read_to_end(payload.len() + 8).await?;
            assert_eq!(bytes[..8], [0, 0, 0, 0, 0, 16, 0, 0]);
            assert_eq!(bytes[8..], payload);
            Ok::<_, anyhow::Error>(())
        };
        tokio::try_join!(write, read)?;

        for (bytes, context, count) in [
            (&[0, 0, 0][..], "read frame length", 3),
            (&[0, 0, 0, 2, 42][..], "read frame body", 1),
        ] {
            let mut stream = remote.open_uni().await?;
            stream.write_all(bytes).await?;
            stream.finish()?;
            let mut recv = local.accept_uni().await?;
            let error = read_frame(&mut recv).await.unwrap_err();
            assert_eq!(error.to_string(), context);
            assert!(matches!(error.downcast_ref::<ReadExactError>(),
                Some(ReadExactError::FinishedEarly(n)) if *n == count));
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}
