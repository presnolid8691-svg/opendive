//! Single-use LAN invitations. The QR is the trust root. Discovery carries no secrets.
use crate::protocol::{Envelope, Message};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    net::Ipv4Addr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_rustls::{
    rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig},
    TlsAcceptor,
};
use tokio_tungstenite::{
    accept_async_with_config,
    tungstenite::{protocol::WebSocketConfig, Message as Frame},
    WebSocketStream,
};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cannot open LAN listener")]
    Bind,
    #[error("Cannot create invitation")]
    Identity,
    #[error("Pairing expired")]
    Expired,
    #[error("Companion disconnected or invalid message")]
    Closed,
}

#[derive(Serialize)]
pub struct Invitation {
    v: u8,
    pub host: Ipv4Addr,
    pub port: u16,
    pub service: String,
    certificate: String,
    pin: String,
    token: String,
}
impl Invitation {
    pub fn qr(&self) -> Result<String, Error> {
        let bytes = serde_json::to_vec(self).map_err(|_| Error::Identity)?;
        let code = qrcode::QrCode::new(bytes).map_err(|_| Error::Identity)?;
        Ok(code
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(330, 330)
            .build())
    }
}
pub struct Pairing {
    pub invite: Invitation,
    listener: TcpListener,
    tls: TlsAcceptor,
    pin: String,
    deadline: tokio::time::Instant,
}
type Socket = WebSocketStream<tokio_rustls::server::TlsStream<TcpStream>>;
pub struct Peer(Socket);

impl Pairing {
    pub async fn bind(host: Ipv4Addr) -> Result<Self, Error> {
        if !(host.is_private() || host.is_loopback()) {
            return Err(Error::Bind);
        }
        let listener = TcpListener::bind((host, 0))
            .await
            .map_err(|_| Error::Bind)?;
        let port = listener.local_addr().map_err(|_| Error::Bind)?.port();
        let identity = rcgen::generate_simple_self_signed(vec!["opendive.local".into()])
            .map_err(|_| Error::Identity)?;
        let certificate = STANDARD.encode(identity.cert.der());
        let pin = STANDARD.encode(Sha256::digest(identity.key_pair.public_key_der()));
        // Keep the same TLS provider as the existing Gemini transport.
        #[allow(deprecated)]
        let config = ServerConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|_| Error::Identity)?
        .with_no_client_auth()
        .with_single_cert(
            vec![identity.cert.der().clone()],
            PrivatePkcs8KeyDer::from(identity.key_pair.serialize_der()).into(),
        )
        .map_err(|_| Error::Identity)?;
        let invite = Invitation {
            v: 1,
            host,
            port,
            service: format!("OpenDive-{}", Uuid::new_v4().simple()),
            certificate,
            pin: pin.clone(),
            token: Uuid::new_v4().to_string(),
        };
        Ok(Self {
            invite,
            listener,
            tls: TlsAcceptor::from(Arc::new(config)),
            pin,
            deadline: tokio::time::Instant::now() + Duration::from_secs(120),
        })
    }
    // Consuming self closes the listener and invalidates the token on success.
    pub async fn accept(self) -> Result<Peer, Error> {
        tokio::time::timeout_at(self.deadline, self.wait_for_phone())
            .await
            .map_err(|_| Error::Expired)?
    }

    async fn wait_for_phone(&self) -> Result<Peer, Error> {
        loop {
            let (stream, addr) = self.listener.accept().await.map_err(|_| Error::Bind)?;
            if !matches!(addr.ip(), std::net::IpAddr::V4(ip) if ip.is_private() || ip.is_loopback())
            {
                continue;
            }
            if let Ok(Ok(peer)) = timeout(Duration::from_secs(5), self.authenticate(stream)).await {
                return Ok(peer);
            }
        }
    }
    async fn authenticate(&self, stream: TcpStream) -> Result<Peer, Error> {
        let _ = stream.set_nodelay(true);
        let tls = self.tls.accept(stream).await.map_err(|_| Error::Closed)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(98304))
            .max_frame_size(Some(98304));
        let mut peer = Peer(
            accept_async_with_config(tls, Some(config))
                .await
                .map_err(|_| Error::Closed)?,
        );
        match peer.receive().await? {
            Message::PairHandshake {
                token,
                device_name,
                public_key,
            } if token == self.invite.token
                && public_key == self.pin
                && (1..=128).contains(&device_name.len()) =>
            {
                peer.send(Message::PairAck {
                    device_name: "OpenDive".into(),
                    public_key: self.pin.clone(),
                })
                .await?;
                Ok(peer)
            }
            _ => Err(Error::Closed),
        }
    }
}
impl Peer {
    pub async fn send(&mut self, message: Message) -> Result<(), Error> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::Closed)?;
        let data = serde_json::to_string(&Envelope::new(now.as_millis() as u64, message))
            .map_err(|_| Error::Closed)?;
        timeout(Duration::from_secs(3), self.0.send(Frame::text(data)))
            .await
            .map_err(|_| Error::Closed)?
            .map_err(|_| Error::Closed)
    }
    pub async fn receive(&mut self) -> Result<Message, Error> {
        loop {
            match self.0.next().await {
                Some(Ok(Frame::Text(data))) => {
                    return serde_json::from_str::<Envelope>(&data)
                        .map(|e| e.message)
                        .map_err(|_| Error::Closed)
                }
                Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => continue,
                _ => return Err(Error::Closed),
            }
        }
    }
}
