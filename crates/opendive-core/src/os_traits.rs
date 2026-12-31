//! Physical desktop pixels, including negative virtual desktop origins.
use serde::{Deserialize, Serialize};
use std::future::Future;
use tokio_util::sync::CancellationToken;

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("Windows Credential Manager is unavailable.")]
    Vault,
    #[error("Key rejected. Check your Google AI Studio key.")]
    Invalid,
    #[error("Could not reach Google AI Studio. Try again later.")]
    Network,
    #[error("The foreground target changed or is unavailable. Scan again.")]
    Target,
    #[error("Screen capture failed.")]
    Capture,
    #[error("Input was interrupted or blocked by Windows.")]
    Input,
}
pub type Result<T> = std::result::Result<T, Error>;
pub trait Vault {
    fn read(&self, account: &str) -> Result<Option<String>>;
    fn write(&self, account: &str, value: &str) -> Result<()>;
}
pub async fn enroll(
    vault: &impl Vault,
    key: &str,
    ollama: bool,
    validate: impl Future<Output = Result<()>>,
) -> Result<()> {
    if !(16..=256).contains(&key.len())
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(Error::Invalid);
    }
    validate.await?;
    vault.write("ollama", if ollama { "enabled" } else { "disabled" })?;
    vault.write("gemini", key)
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn center(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    pub fn clip(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let w = self
            .x
            .saturating_add(self.w)
            .min(other.x.saturating_add(other.w))
            .saturating_sub(x);
        let h = self
            .y
            .saturating_add(self.h)
            .min(other.y.saturating_add(other.h))
            .saturating_sub(y);
        (w > 0 && h > 0).then_some(Self { x, y, w, h })
    }
}
#[derive(Clone, PartialEq, Serialize, Debug)]
pub struct Mark {
    pub label: String,
    pub rect: Rect,
    pub sensitive: bool,
}
#[derive(Clone, PartialEq, Serialize)]
pub struct Scene {
    #[serde(skip)]
    pub window: isize,
    pub bounds: Rect,
    pub marks: Vec<Mark>,
}
#[derive(Clone, Deserialize, Serialize, Debug)]
pub enum Action {
    Left,
    Right,
    Double,
    Scroll(i32),
    Drag(usize),
    Type(String),
}
#[derive(Clone)]
pub struct Plan {
    pub scene: Scene,
    pub target: Mark,
    pub end: Option<Mark>,
    pub action: Action,
}
impl Scene {
    pub fn ground(&self, id: usize, action: Action) -> Result<Plan> {
        let lookup = |i: usize| {
            self.marks
                .get(i.checked_sub(1).ok_or(Error::Target)?)
                .cloned()
                .ok_or(Error::Target)
        };
        let end = match &action {
            Action::Drag(i) if *i != id => Some(lookup(*i)?),
            Action::Drag(_) | Action::Scroll(0) => return Err(Error::Input),
            Action::Scroll(n) if n.unsigned_abs() > 20 => return Err(Error::Input),
            Action::Type(s)
                if s.is_empty() || s.len() > 1024 || s.chars().any(char::is_control) =>
            {
                return Err(Error::Input)
            }
            _ => None,
        };
        Ok(Plan {
            scene: self.clone(),
            target: lookup(id)?,
            end,
            action,
        })
    }
}
pub trait Accessibility {
    fn scan(&self) -> Result<Scene>;
}
pub trait Screen {
    fn capture(&self, bounds: Rect) -> Result<String>;
}
pub trait Input {
    fn send(&self, plan: &Plan, stop: &CancellationToken) -> Result<()>;
}
impl Plan {
    pub fn execute(
        &self,
        desktop: &(impl Accessibility + Input),
        stop: &CancellationToken,
    ) -> Result<()> {
        if stop.is_cancelled() {
            return Err(Error::Input);
        }
        let now = desktop.scan()?;
        if now.window != self.scene.window
            || now.bounds != self.scene.bounds
            || !now.marks.contains(&self.target)
            || self.end.as_ref().is_some_and(|m| !now.marks.contains(m))
        {
            return Err(Error::Target);
        }
        if stop.is_cancelled() {
            return Err(Error::Input);
        }
        desktop.send(self, stop)
    }
    pub fn effect(&self) -> crate::safety::Effect {
        use crate::safety::Effect;
        if self.target.sensitive || self.end.as_ref().is_some_and(|m| m.sensitive) {
            return Effect::Credentials;
        }
        match self.action {
            Action::Scroll(_) => Effect::Scroll,
            Action::Type(_) => Effect::UnverifiedInput,
            Action::Drag(_) => Effect::DragDrop,
            _ => {
                let name = self.target.label.to_lowercase();
                if ["send", "submit", "install", "save"].contains(&name.as_str()) {
                    Effect::Submit
                } else {
                    Effect::UnverifiedInput
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::{Outcome, Session, Tier};
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
    };

    #[derive(Default)]
    struct MockVault(RefCell<HashMap<String, String>>);
    impl Vault for MockVault {
        fn read(&self, k: &str) -> Result<Option<String>> {
            Ok(self.0.borrow().get(k).cloned())
        }
        fn write(&self, k: &str, v: &str) -> Result<()> {
            self.0.borrow_mut().insert(k.into(), v.into());
            Ok(())
        }
    }
    #[tokio::test]
    async fn only_store_after_validation() -> Result<()> {
        let vault = MockVault::default();
        let key = "mock-provider-key";
        assert!(enroll(&vault, key, true, async { Err(Error::Network) })
            .await
            .is_err());
        assert!(vault.0.borrow().is_empty());
        enroll(&vault, key, true, async { Ok(()) }).await?;
        assert_eq!(vault.read("gemini")?.as_deref(), Some(key));
        assert_eq!(vault.read("ollama")?.as_deref(), Some("enabled"));
        assert!(enroll(&vault, "", false, async { Ok(()) }).await.is_err());
        assert_eq!(vault.read("gemini")?.as_deref(), Some(key));
        Ok(())
    }
    struct MockDesktop {
        scene: Scene,
        sends: Cell<usize>,
    }
    impl Accessibility for MockDesktop {
        fn scan(&self) -> Result<Scene> {
            Ok(self.scene.clone())
        }
    }
    impl Screen for MockDesktop {
        fn capture(&self, b: Rect) -> Result<String> {
            if b != self.scene.bounds {
                return Err(Error::Capture);
            }
            Ok("frame".into())
        }
    }
    impl Input for MockDesktop {
        fn send(&self, _: &Plan, _: &CancellationToken) -> Result<()> {
            self.sends.set(self.sends.get() + 1);
            Ok(())
        }
    }
    fn mock() -> MockDesktop {
        let bounds = Rect {
            x: -300,
            y: 0,
            w: 300,
            h: 400,
        };
        let a = Mark {
            label: "Send".into(),
            rect: Rect {
                x: -300,
                y: 120,
                w: 100,
                h: 40,
            },
            sensitive: false,
        };
        let b = Mark {
            label: "Password".into(),
            rect: Rect { x: -100, ..a.rect },
            sensitive: true,
        };
        MockDesktop {
            scene: Scene {
                window: 4,
                bounds,
                marks: vec![a, b],
            },
            sends: Cell::new(0),
        }
    }
    #[test]
    fn marked_actions() -> Result<()> {
        let d = mock();
        let s = d.scan()?;
        assert_eq!(d.capture(s.bounds)?, "frame");
        assert_eq!(
            s.ground(1, Action::Drag(2))?
                .end
                .ok_or(Error::Target)?
                .rect
                .center(),
            (-50, 140)
        );
        for a in [
            Action::Left,
            Action::Double,
            Action::Right,
            Action::Scroll(-3),
            Action::Type("λ".into()),
            Action::Drag(2),
        ] {
            let p = s.ground(1, a)?;
            let tier = p.effect().tier();
            assert_eq!(
                tier,
                match p.action {
                    Action::Scroll(_) => Tier::Input,
                    Action::Type(_) | Action::Drag(_) => Tier::Sensitive,
                    _ => Tier::Change,
                }
            );
        }
        for a in [
            Action::Scroll(0),
            Action::Scroll(i32::MIN),
            Action::Drag(1),
            Action::Drag(3),
            Action::Type("a\n".into()),
        ] {
            assert!(s.ground(1, a).is_err())
        }
        assert!(s.ground(0, Action::Left).is_err());
        Ok(())
    }
    #[test]
    fn stale_and_killed_actions_never_dispatch() -> Result<()> {
        let mut d = mock();
        let mut session = Session::new(|| {});
        let token = session.cancellation();
        let p = d.scan()?.ground(1, Action::Scroll(1))?;
        let Ok(Outcome::HighlightThenExecute(p)) = session.request(p.effect(), p, "scroll") else {
            panic!()
        };
        p.execute(&d, &token)?;
        d.scene.window += 1;
        assert!(p.execute(&d, &token).is_err());
        d.scene.window -= 1;
        d.scene.marks[0].rect.x += 1;
        assert!(p.execute(&d, &token).is_err());
        d.scene.marks[0].rect.x -= 1;
        session.kill();
        assert!(p.execute(&d, &token).is_err());
        assert_eq!(d.sends.get(), 1);
        Ok(())
    }
}
