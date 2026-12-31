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
        let w = (self.x + self.w).min(other.x + other.w) - x;
        let h = (self.y + self.h).min(other.y + other.h) - y;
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
            Action::Type(_) => Effect::Shell,
            Action::Drag(_) => Effect::ModifyFile,
            _ => {
                let name = self.target.label.to_lowercase();
                if ["send", "submit", "install", "save"].contains(&name.as_str()) {
                    Effect::Submit
                } else {
                    Effect::Delete
                }
            }
        }
    }
}
