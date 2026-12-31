use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
use opendive_core::{
    pairing::Pairing,
    protocol::{Decision, Envelope, Message},
    safety::{Effect, Outcome, Session},
};

use std::{net::Ipv4Addr, sync::Arc};
use tokio::net::TcpStream;
use tokio_rustls::{
    rustls::{ClientConfig, RootCertStore},
    TlsConnector,
};
use tokio_tungstenite::{client_async, tungstenite::Message as Frame};

fn frame(message: Message) -> Frame {
    Frame::text(serde_json::to_string(&Envelope::new(1, message)).unwrap())
}
#[tokio::test]
async fn one_use_pinned_wss_approval() {
    let server = Pairing::bind(Ipv4Addr::LOCALHOST).await.unwrap();
    assert!(server.invite.qr().unwrap().contains("<svg"));
    let qr = serde_json::to_value(&server.invite).unwrap();
    let port = server.invite.port;
    let der = STANDARD
        .decode(qr["certificate"].as_str().unwrap())
        .unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(der.into()).unwrap();
    #[allow(deprecated)]
    let connector = TlsConnector::from(Arc::new(
        ClientConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth(),
    ));
    let task = tokio::spawn(async move {
        let mut peer = server.accept().await.unwrap();
        let mut session = Session::new(|| {});
        for effect in [Effect::Send, Effect::Delete] {
            let Outcome::Pending(a) = session.request(effect, 42, "Review").unwrap() else {
                panic!()
            };
            peer.send(Message::ActionApprovalRequest(a)).await.unwrap();
            let Message::ActionApprovalResponse {
                action_id,
                decision,
            } = peer.receive().await.unwrap()
            else {
                panic!()
            };
            assert_eq!(
                session.respond(&action_id, decision),
                Ok(Outcome::HighlightThenExecute(42))
            );
            assert!(session.respond(&action_id, decision).is_err());
        }
    });
    let pin = qr["pin"].as_str().unwrap().to_string();
    for token in ["invalid", qr["token"].as_str().unwrap()] {
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let tls = connector
            .connect("opendive.local".try_into().unwrap(), tcp)
            .await
            .unwrap();
        let (mut ws, _) = client_async("wss://opendive.local/", tls).await.unwrap();
        ws.send(frame(Message::PairHandshake {
            token: token.into(),
            device_name: "phone".into(),
            public_key: pin.clone(),
        }))
        .await
        .unwrap();
        if token == "invalid" {
            assert!(!matches!(ws.next().await, Some(Ok(Frame::Text(_)))));
            continue;
        }
        for n in 0..3 {
            let data = ws.next().await.unwrap().unwrap().into_data();
            let msg = serde_json::from_slice::<Envelope>(&data).unwrap().message;
            if n == 0 {
                assert!(matches!(msg,Message::PairAck{public_key,..} if public_key==pin));
                continue;
            }
            let Message::ActionApprovalRequest(a) = msg else {
                panic!()
            };
            ws.send(frame(Message::ActionApprovalResponse {
                action_id: a.action_id,
                decision: Decision::Approve,
            }))
            .await
            .unwrap();
        }
    }
    task.await.unwrap();
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .is_err());
}

#[tokio::test(start_paused = true)]
async fn expired_qr_closes_listener() {
    let server = Pairing::bind(Ipv4Addr::LOCALHOST).await.unwrap();
    let port = server.invite.port;
    tokio::time::advance(std::time::Duration::from_secs(121)).await;
    assert!(matches!(
        server.accept().await,
        Err(opendive_core::pairing::Error::Expired)
    ));
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .is_err());
}
