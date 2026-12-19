use super::{make_server_endpoint, read_frame, write_frame};
use quinn::{ClientConfig, Endpoint, ReadExactError};
use std::{sync::Arc, time::Duration};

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
        assert!(read_frame(&mut recv).await?.is_empty());
        assert_eq!(read_frame(&mut recv).await?, [42]);

        // Neither prefix nor body of an invalid write may precede the legal frames.
        let data = vec![0x5a; 1_048_577];
        assert_eq!(
            write_frame(&mut send, &data).await.unwrap_err().to_string(),
            "message too large"
        );
        let payload = &data[..1_048_576];
        let write = async {
            write_frame(&mut send, &[]).await?;
            write_frame(&mut send, payload).await?;
            send.finish()?;
            Ok::<_, anyhow::Error>(())
        };
        let read = async {
            let bytes = rx.read_to_end(payload.len() + 8).await?;
            assert_eq!(bytes[..8], [0, 0, 0, 0, 0, 16, 0, 0]);
            assert_eq!(&bytes[8..], payload);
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
