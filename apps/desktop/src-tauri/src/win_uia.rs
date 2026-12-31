use super::Desktop;
use opendive_core::os_traits::*;
use windows::Win32::{
    Foundation::RECT,
    System::Com::*,
    UI::{Accessibility::*, WindowsAndMessaging::*},
};

fn rect(r: RECT) -> Rect {
    Rect {
        x: r.left,
        y: r.top,
        w: r.right.saturating_sub(r.left),
        h: r.bottom.saturating_sub(r.top),
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

impl Accessibility for Desktop {
    fn scan(&self) -> Result<Scene> {
        // Called on a worker thread. Keep every COM reference within this apartment.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|_| Error::Target)?;
            let _guard = Apartment;
            let window = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid == 0 || pid == std::process::id() {
                return Err(Error::Target);
            }
            let mut frame = RECT::default();
            GetWindowRect(window, &mut frame).map_err(|_| Error::Target)?;
            let bounds = rect(frame)
                .clip(Rect {
                    x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                    y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                    w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
                })
                .ok_or(Error::Target)?;
            let api: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                .map_err(|_| Error::Target)?;
            let root = api.ElementFromHandle(window).map_err(|_| Error::Target)?;
            let walker = api.ControlViewWalker().map_err(|_| Error::Target)?;
            let mut stack = vec![(root, 0)];
            let mut marks = Vec::new();
            // Bound visits even for malformed or cyclic accessibility providers.
            for _ in 0..512 {
                let Some((node, depth)) = stack.pop() else {
                    break;
                };
                if depth > 0 {
                    if let Ok(next) = walker.GetNextSiblingElement(&node) {
                        stack.push((next, depth))
                    }
                }
                if node.CurrentIsOffscreen().is_ok_and(|v| v.as_bool()) {
                    continue;
                }
                if depth < 32 {
                    if let Ok(child) = walker.GetFirstChildElement(&node) {
                        stack.push((child, depth + 1))
                    }
                }
                if depth == 0 || !node.CurrentIsEnabled().is_ok_and(|v| v.as_bool()) {
                    continue;
                }
                let Some(area) = node
                    .CurrentBoundingRectangle()
                    .ok()
                    .and_then(|r| rect(r).clip(bounds))
                else {
                    continue;
                };
                let sensitive = node.CurrentIsPassword().map_or(true, |v| v.as_bool());
                let label = if sensitive {
                    "Protected field".into()
                } else {
                    node.CurrentName()
                        .map(|s| s.to_string().chars().take(100).collect::<String>())
                        .unwrap_or_default()
                };
                if label.trim().is_empty()
                    && !node.CurrentIsKeyboardFocusable().is_ok_and(|v| v.as_bool())
                {
                    continue;
                }
                marks.push(Mark {
                    label: if label.is_empty() {
                        "Unnamed control".into()
                    } else {
                        label
                    },
                    rect: area,
                    sensitive,
                });
                if marks.len() == 100 {
                    break;
                }
            }
            if marks.is_empty() || GetForegroundWindow() != window {
                return Err(Error::Target);
            }
            Ok(Scene {
                window: window.0 as isize,
                bounds,
                marks,
            })
        }
    }
}

// A click may change focus within the same HWND. Don't type into a different field.
pub fn verify_focus(plan: &Plan) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| Error::Target)?;
        let _guard = Apartment;
        let api: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| Error::Target)?;
        let field = api.GetFocusedElement().map_err(|_| Error::Target)?;
        let bounds = field
            .CurrentBoundingRectangle()
            .map_err(|_| Error::Target)?;
        let protected = field
            .CurrentIsPassword()
            .map_err(|_| Error::Target)?
            .as_bool();
        if rect(bounds).clip(plan.scene.bounds) != Some(plan.target.rect)
            || protected != plan.target.sensitive
        {
            return Err(Error::Target);
        }
        Ok(())
    }
}
