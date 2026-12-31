use super::{control, err, hud, stop_all, Reply, Request};
use crate::vault::Credentials;
use mdns_sd::{ServiceDaemon, ServiceInfo};
use opendive_core::{
    os_traits::Vault,
    pairing::{Invitation, Pairing},
    protocol::{Decision, Message},
    voice,
};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::Mutex,
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tokio::sync::mpsc::{self, Sender};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(super) struct Hub(Mutex<Connections>);
#[derive(Default)]
struct Connections {
    link: Option<CancellationToken>,
    peer: Option<Sender<Message>>,
    voice: Option<Stream>,
}
struct Stream {
    remote: bool,
    stop: CancellationToken,
    input: Sender<Message>,
}
impl Hub {
    pub(super) fn stop(&self) {
        if let Ok(mut c) = self.0.lock() {
            if let Some(token) = c.link.take() {
                token.cancel()
            }
            if let Some(stream) = c.voice.take() {
                stream.stop.cancel()
            }
            c.peer = None;
        }
    }
    pub(super) fn send(&self, msg: Message) -> Reply<()> {
        self.0
            .lock()
            .map_err(err)?
            .peer
            .as_ref()
            .ok_or("No companion")?
            .try_send(msg)
            .map_err(|_| "Companion busy".into())
    }
}

struct Advertisement(ServiceDaemon);
impl Drop for Advertisement {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}
fn advertise(i: &Invitation) -> Option<Advertisement> {
    let daemon = Advertisement(ServiceDaemon::new().ok()?);
    let info = ServiceInfo::new(
        "_opendive._tcp.local.",
        &i.service,
        &format!("{}.local.", i.service),
        i.host.to_string().as_str(),
        i.port,
        None,
    )
    .ok()?;
    daemon.0.register(info).ok()?;
    Some(daemon)
}

#[tauri::command]
pub(super) fn addresses(window: WebviewWindow) -> Reply<Vec<Ipv4Addr>> {
    hud(&window)?;
    Ok(if_addrs::get_if_addrs()
        .map_err(err)?
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if ip.is_private() => Some(ip),
            _ => None,
        })
        .collect())
}

#[tauri::command]
pub(super) async fn pair(window: WebviewWindow, host: Ipv4Addr) -> Reply<(String, bool)> {
    if !addresses(window.clone())?.contains(&host) {
        return Err("Select a local network".into());
    }
    let server = Pairing::bind(host).await.map_err(err)?;
    let qr = server.invite.qr().map_err(err)?;
    let ad = advertise(&server.invite);
    let discovery = ad.is_some();
    let app = window.app_handle().clone();
    let token = CancellationToken::new();
    {
        let hub = app.state::<Hub>();
        let mut c = hub.inner().0.lock().map_err(err)?;
        if c.link.is_some() {
            return Err("Already pairing or connected".into());
        }
        c.link = Some(token.clone());
    }
    tauri::async_runtime::spawn(async move {
        let paired = tokio::select! {
            _ = token.cancelled() => return,
            result = server.accept() => result,
        };
        drop(ad);
        if let Ok(mut peer) = paired {
            let (tx, mut rx) = mpsc::channel(64);
            if let Ok(mut c) = app.state::<Hub>().inner().0.lock() {
                if token.is_cancelled() {
                    return;
                }
                c.peer = Some(tx);
                let _ = app.emit_to("main", "link", "Connected");
            }
            loop {
                tokio::select! {
                    biased;
                    _ = token.cancelled() => {
                        let _ = peer.send(Message::ActionApprovalResponse {
                            action_id: String::new(),
                            decision: Decision::KillAll,
                        }).await;
                        return
                    }
                    outgoing = rx.recv() => {
                        let Some(msg) = outgoing else { break };
                        if peer.send(msg).await.is_err() { break }
                    }
                    incoming = peer.receive() => match incoming {
                        Ok(msg) => dispatch(&app, msg),
                        Err(_) => break,
                    },
                }
            }
        }
        if let Ok(mut c) = app.state::<Hub>().inner().0.lock() {
            if token.is_cancelled() {
                return;
            }
            c.link = None;
            c.peer = None;
            if c.voice.as_ref().is_some_and(|s| s.remote) {
                if let Some(s) = c.voice.take() {
                    s.stop.cancel()
                }
                let _ = app.emit_to("main", "voice-status", "Off");
            }
            let _ = app.emit_to("main", "link", "Disconnected");
        };
    });
    Ok((qr, discovery))
}
fn dispatch(app: &AppHandle, msg: Message) {
    match msg {
        Message::ActionApprovalResponse {
            decision: Decision::KillAll,
            ..
        } => stop_all(app),
        Message::ActionApprovalResponse {
            action_id,
            decision,
        } => {
            if let Some(window) = app.get_webview_window("main") {
                tauri::async_runtime::spawn(async move {
                    let result = control(
                        window.clone(),
                        Request::Respond {
                            id: action_id.clone(),
                            approve: decision == Decision::Approve,
                        },
                    )
                    .await;
                    let _ = window.emit_to("main", "remote-result", (action_id, result.err()));
                });
            }
        }
        Message::ClipboardSync { text } if text.len() <= 16384 => {
            let _ = app.emit_to("main", "incoming-text", text);
        }
        Message::VoiceStart {}
        | Message::VoiceStop {}
        | Message::AudioChunk { .. }
        | Message::AudioBargeIn {} => {
            if route(app, msg, true).is_err() {
                let _ = app.state::<Hub>().send(Message::VoiceStop {});
            }
        }
        _ => {}
    }
}

#[tauri::command]
pub(super) fn media(window: WebviewWindow, msg: Message) -> Reply<()> {
    hud(&window)?;
    match msg {
        Message::ClipboardSync { ref text } if text.len() <= 16384 => {
            window.state::<Hub>().send(msg)
        }
        _ => route(window.app_handle(), msg, false),
    }
}
fn route(app: &AppHandle, msg: Message, remote: bool) -> Reply<()> {
    let hub = app.state::<Hub>();
    let mut c = hub.inner().0.lock().map_err(err)?;
    if remote && c.peer.is_none() {
        return Err("Companion disconnected".into());
    }
    match msg {
        Message::VoiceStart {} => {
            if c.voice.is_some() {
                return Err("Voice already active".into());
            }
            let key = Credentials
                .read("gemini")
                .map_err(err)?
                .ok_or("Setup required")?;
            let stop = CancellationToken::new();
            let (input, rx) = mpsc::channel(16);
            c.voice = Some(Stream {
                remote,
                stop: stop.clone(),
                input,
            });
            let app = app.clone();
            let peer = if remote { c.peer.clone() } else { None };
            let _ = app.emit_to(
                "main",
                "voice-status",
                if remote { "Phone" } else { "Desktop" },
            );
            tauri::async_runtime::spawn(async move {
                let relay = voice::run(&key, "gemini-3.1-flash-live-preview", rx, |output| {
                    if let Some(tx) = &peer {
                        let _ = tx.try_send(output);
                    } else {
                        let _ = app.emit_to("main", "playback", output);
                    }
                });
                tokio::select! {
                    biased;
                    _ = stop.cancelled() => return,
                    _ = relay => {}
                }
                if let Ok(mut c) = app.state::<Hub>().inner().0.lock() {
                    if stop.is_cancelled() {
                        return;
                    }
                    c.voice = None;
                    if let Some(tx) = &peer {
                        let _ = tx.try_send(Message::VoiceStop {});
                    }
                    let _ = app.emit_to("main", "voice-status", "Live connection ended");
                };
            });
        }
        Message::VoiceStop {} => {
            if remote && !c.voice.as_ref().is_some_and(|s| s.remote) {
                return Ok(());
            }
            if let Some(s) = c.voice.take() {
                s.stop.cancel();
                if s.remote {
                    if let Some(tx) = &c.peer {
                        let _ = tx.try_send(Message::VoiceStop {});
                    }
                }
                let _ = app.emit_to("main", "voice-status", "Off");
            }
        }
        Message::AudioChunk { .. } | Message::AudioBargeIn {} => {
            let stream = c
                .voice
                .as_ref()
                .filter(|s| s.remote == remote)
                .ok_or("Inactive microphone")?;
            let _ = stream.input.try_send(msg);
        }
        _ => return Err("Invalid message or clipboard too large".into()),
    }
    Ok(())
}
