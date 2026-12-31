use crate::{
    vault::{self, Credentials},
    win_input,
};
use opendive_core::{
    os_traits::{Accessibility, Action, Plan, Scene, Screen, Vault},
    protocol::{Approval, Decision},
    safety::{Outcome, Session},
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow};

#[path = "pairing.rs"]
mod pairing;
use opendive_core::protocol::Message;
use pairing::Hub;
pub struct Desktop;
type Reply<T> = Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}
pub fn hud(window: &WebviewWindow) -> Reply<()> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("HUD only".into())
    }
}

#[derive(Default)]
struct Control {
    session: Mutex<Option<Session<Plan>>>,
    scene: Mutex<Option<Scene>>,
    painted: AtomicBool,
    busy: AtomicBool,
}
impl Control {
    fn stop(&self) {
        if let Ok(mut s) = self.session.lock() {
            if let Some(mut active) = s.take() {
                active.kill()
            }
        }
        if let Ok(mut scene) = self.scene.lock() {
            *scene = None
        }
    }
}

#[tauri::command]
fn status(window: WebviewWindow) -> Reply<(bool, bool)> {
    hud(&window)?;
    Ok((
        Credentials.read("gemini").map_err(err)?.is_some(),
        Credentials.read("ollama").map_err(err)?.as_deref() == Some("enabled"),
    ))
}
#[tauri::command]
fn compact(window: WebviewWindow, small: bool) -> Reply<()> {
    hud(&window)?;
    let (w, h) = if small { (266, 88) } else { (460, 620) };
    window.set_size(LogicalSize::new(w, h)).map_err(err)
}
#[tauri::command]
fn painted(window: WebviewWindow, state: State<Control>) {
    if window.label() == "overlay" {
        state.painted.store(true, Ordering::Release)
    }
}

fn stop_all(app: &tauri::AppHandle) {
    app.state::<Hub>().stop();
    app.state::<Control>().stop();
    if let Some(layer) = app.get_webview_window("overlay") {
        let _ = layer.hide();
    }
    let _ = app.emit_to("main", "stopped", ());
}
#[tauri::command]
fn stop(app: tauri::AppHandle) {
    stop_all(&app)
}

#[derive(serde::Deserialize)]
enum Request {
    Scan,
    Propose { mark: usize, action: Action },
    Respond { id: String, approve: bool },
}
#[derive(serde::Serialize)]
enum Response {
    Snapshot { scene: Scene, image: String },
    Confirm(Approval),
    Done,
}

fn hidden<T>(hud: &WebviewWindow, work: impl FnOnce() -> Reply<T>) -> Reply<T> {
    hud.hide().map_err(err)?;
    thread::sleep(Duration::from_millis(220));
    let result = work();
    hud.show().map_err(err)?;
    hud.set_focus().map_err(err)?;
    result
}
fn process(window: WebviewWindow, req: Request) -> Reply<Response> {
    hud(&window)?;
    let state = window.state::<Control>();
    if state.busy.swap(true, Ordering::AcqRel) {
        return Err("Already working".into());
    }
    struct Reset<'a>(&'a AtomicBool);
    impl Drop for Reset<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release)
        }
    }
    let _reset = Reset(&state.busy);
    let stopped = "Stopped. Scan again.";
    if matches!(req, Request::Scan) {
        if Credentials.read("gemini").map_err(err)?.is_none() {
            return Err("Setup required".into());
        }
        state.stop();
        let session = Session::new(|| {});
        let token = session.cancellation();
        *state.session.lock().map_err(err)? = Some(session);
        return hidden(&window, || {
            if token.is_cancelled() {
                return Err(stopped.into());
            }
            let scene = Desktop.scan().map_err(err)?;
            if token.is_cancelled() {
                return Err(stopped.into());
            }
            let image = Desktop.capture(scene.bounds).map_err(err)?;
            if unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize
                != scene.window
            {
                return Err(stopped.into());
            }
            let mut saved = state.scene.lock().map_err(err)?;
            if token.is_cancelled() {
                return Err(stopped.into());
            }
            *saved = Some(scene.clone());
            Ok(Response::Snapshot { scene, image })
        });
    }
    let (plan, token) = {
        let mut guard = state.session.lock().map_err(err)?;
        let session = guard.as_mut().ok_or(stopped)?;
        let outcome = match req {
            Request::Propose { mark, action } => {
                let scene = state.scene.lock().map_err(err)?.take().ok_or(stopped)?;
                let plan = scene.ground(mark, action).map_err(err)?;
                let verb = match &plan.action {
                    Action::Type(s) => format!("Type {} characters", s.chars().count()),
                    other => format!("{other:?}"),
                };
                let summary = match (&plan.action, &plan.end) {
                    (Action::Drag(id), Some(end)) => format!(
                        "Drag #{mark} · {} to #{id} · {}",
                        plan.target.label, end.label
                    ),
                    _ => format!("{verb} on #{mark} · {}", plan.target.label),
                };
                session.request(plan.effect(), plan, &summary)
            }
            Request::Respond { id, approve } => session.respond(
                &id,
                if approve {
                    Decision::Approve
                } else {
                    Decision::Deny
                },
            ),
            Request::Scan => return Err(stopped.into()),
        }
        .map_err(err)?;
        if let Outcome::Denied | Outcome::HighlightThenExecute(_) = &outcome {
            let _ = window.state::<Hub>().send(Message::AgentState {
                state: opendive_core::AgentState::Idle,
            });
        }
        match outcome {
            Outcome::Pending(a) => {
                let _ = window
                    .state::<Hub>()
                    .send(Message::ActionApprovalRequest(a.clone()));
                return Ok(Response::Confirm(a));
            }
            Outcome::HighlightThenExecute(p) => (p, session.cancellation()),
            _ => return Ok(Response::Done),
        }
    };
    let layer = window
        .get_webview_window("overlay")
        .ok_or("Missing overlay")?;
    hidden(&window, || {
        let b = plan.scene.bounds;
        if token.is_cancelled() {
            return Err(stopped.into());
        }
        layer
            .set_position(PhysicalPosition::new(b.x, b.y))
            .map_err(err)?;
        layer
            .set_size(PhysicalSize::new(b.w as u32, b.h as u32))
            .map_err(err)?;
        state.painted.store(false, Ordering::Release);
        let label = match &plan.action {
            Action::Type(_) => "Type".into(),
            a => format!("{a:?}"),
        };
        layer
            .emit_to(
                "overlay",
                "highlight",
                (
                    b,
                    plan.target.rect,
                    plan.end.as_ref().map(|m| m.rect),
                    label,
                ),
            )
            .map_err(err)?;
        layer.show().map_err(err)?;
        for _ in 0..100 {
            if token.is_cancelled() || state.painted.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        let ready = state.painted.load(Ordering::Acquire);
        if ready && !token.is_cancelled() {
            thread::sleep(Duration::from_millis(550))
        }
        layer.hide().map_err(err)?;
        if !ready || token.is_cancelled() {
            return Err("Preview interrupted".into());
        }
        plan.execute(&Desktop, &token).map_err(err)?;
        Ok(Response::Done)
    })
}

#[tauri::command]
async fn control(window: WebviewWindow, req: Request) -> Reply<Response> {
    tauri::async_runtime::spawn_blocking(move || process(window, req))
        .await
        .map_err(err)?
}
pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .manage(Control::default())
        .manage(Hub::default())
        .setup(|app| {
            let layer = app.get_webview_window("overlay").ok_or("Missing overlay")?;
            layer.set_ignore_cursor_events(true)?;
            layer.set_focusable(false)?;
            let handle = app.handle().clone();
            thread::Builder::new()
                .name("emergency-stop".into())
                .spawn(move || {
                    let mut last = false;
                    loop {
                        let pressed = win_input::emergency_pressed();
                        if pressed && !last {
                            stop_all(&handle)
                        }
                        last = pressed;
                        thread::sleep(Duration::from_millis(8));
                    }
                })?;
            Ok(())
        })
        .on_window_event(|w, event| {
            if w.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                w.state::<Hub>().stop();
                w.state::<Control>().stop();
                w.app_handle().exit(0)
            }
        })
        .invoke_handler(tauri::generate_handler![
            status,
            compact,
            control,
            painted,
            stop,
            pairing::addresses,
            pairing::pair,
            pairing::media,
            vault::setup_key
        ])
        .run(tauri::generate_context!())
}
