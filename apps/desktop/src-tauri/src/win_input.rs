use super::Desktop;
use opendive_core::os_traits::*;
use std::{thread::sleep, time::Duration};
use tokio_util::sync::CancellationToken;
use windows::Win32::{
    Foundation::POINT,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub fn emergency_pressed() -> bool {
    // Ctrl+Shift+Esc is also a system shortcut. Observe it without consuming Task Manager.
    [VK_CONTROL, VK_SHIFT, VK_ESCAPE]
        .iter()
        .all(|k| unsafe { GetAsyncKeyState(k.0.into()) < 0 })
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                mouseData: data as u32,
                ..Default::default()
            },
        },
    }
}
fn key(code: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wScan: code,
                dwFlags: KEYEVENTF_UNICODE | flags,
                ..Default::default()
            },
        },
    }
}
fn inject(events: &[INPUT]) -> Result<()> {
    let count = unsafe { SendInput(events, size_of::<INPUT>() as i32) } as usize;
    if count != events.len() {
        // A short write of a down/up pair must not strand the down event.
        if count == 1 {
            unsafe {
                SendInput(&events[1..], size_of::<INPUT>() as i32);
            }
        }
        return Err(Error::Input);
    }
    Ok(())
}
struct Held;
impl Drop for Held {
    fn drop(&mut self) {
        let _ = inject(&[mouse(MOUSEEVENTF_LEFTUP, 0)]);
    }
}

impl Input for Desktop {
    fn send(&self, plan: &Plan, stop: &CancellationToken) -> Result<()> {
        let check = || {
            if stop.is_cancelled()
                || emergency_pressed()
                || unsafe { GetForegroundWindow() }.0 as isize != plan.scene.window
            {
                return Err(Error::Input);
            }
            Ok(())
        };
        let point = |(x, y)| {
            check()?;
            unsafe {
                if GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT).0 as isize
                    != plan.scene.window
                {
                    return Err(Error::Target);
                }
                SetCursorPos(x, y).map_err(|_| Error::Input)
            }
        };
        let click = |down, up| {
            check()?;
            inject(&[mouse(down, 0), mouse(up, 0)])
        };
        let (x, y) = plan.target.rect.center();
        point((x, y))?;
        match &plan.action {
            Action::Right => click(MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            Action::Scroll(lines) => {
                check()?;
                inject(&[mouse(MOUSEEVENTF_WHEEL, lines * 120)])
            }
            Action::Drag(_) => {
                let (ex, ey) = plan.end.as_ref().ok_or(Error::Target)?.rect.center();
                check()?;
                inject(&[mouse(MOUSEEVENTF_LEFTDOWN, 0)])?;
                let _held = Held;
                for i in 1..=24 {
                    sleep(Duration::from_millis(10));
                    point((x + (ex - x) * i / 24, y + (ey - y) * i / 24))?;
                }
                Ok(())
            }
            other => {
                click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)?;
                match other {
                    Action::Double => click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                    Action::Type(text) => {
                        sleep(Duration::from_millis(80));
                        crate::win_uia::verify_focus(plan)?;
                        for unit in text.encode_utf16() {
                            check()?;
                            inject(&[key(unit, KEYBD_EVENT_FLAGS(0)), key(unit, KEYEVENTF_KEYUP)])?;
                        }
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
        }
    }
}
