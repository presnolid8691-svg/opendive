//! One foreground action per session. Only trusted local code classifies effects.
//! Never accept a model-supplied tier or dispatch an approval from an unauthenticated peer.
use crate::{
    protocol::{Approval, Decision},
    AgentState,
};
use serde_repr::{Deserialize_repr, Serialize_repr};
use tokio::{
    sync::broadcast,
    task::JoinSet,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize_repr, Deserialize_repr)]
#[repr(u8)]
pub enum Tier {
    Observe = 0,
    Input = 1,
    Change = 2,
    Sensitive = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Screen,
    Accessibility,
    Recall,
    Focus,
    Scroll,
    Move,
    TypeNonSensitive,
    ReversibleClick,
    ModifyFile,
    Send,
    Submit,
    Install,
    Shell,
    Delete,
    UnverifiedInput,
    DragDrop,
    Credentials,
    Payment,
}
impl Effect {
    pub fn tier(self) -> Tier {
        use Effect::*;
        match self {
            Screen | Accessibility | Recall => Tier::Observe,
            Focus | Scroll | Move | TypeNonSensitive | ReversibleClick => Tier::Input,
            DragDrop | ModifyFile | Send | Submit | Install => Tier::Change,
            UnverifiedInput | Shell | Delete | Credentials | Payment => Tier::Sensitive,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome<T> {
    Execute(T),
    HighlightThenExecute(T),
    Pending(Approval),
    Denied,
    Killed,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("session stopped")]
    Stopped,
    #[error("another approval is pending")]
    Busy,
    #[error("unknown or expired approval")]
    Stale,
    #[error("approval requires a summary")]
    MissingSummary,
}

struct Pending<T> {
    id: String,
    expires: Instant,
    action: T,
}

/// T owns the exact arguments to dispatch. A killed session cannot be restarted.
pub struct Session<T> {
    pending: Option<Pending<T>>,
    stop: CancellationToken,
    emergency: broadcast::Sender<Decision>,
    tasks: JoinSet<()>,
    release: Option<Box<dyn FnOnce() + Send>>,
}

impl<T> Session<T> {
    pub fn new(release_input: impl FnOnce() + Send + 'static) -> Self {
        Self {
            pending: None,
            stop: CancellationToken::new(),
            emergency: broadcast::channel(1).0,
            tasks: JoinSet::new(),
            release: Some(Box::new(release_input)),
        }
    }
    /// Subscribe audio, input and peer notification handlers to the same stop signal.
    pub fn cancellation(&self) -> CancellationToken {
        self.stop.child_token()
    }

    /// A peer relay must listen outside the task group aborted by kill().
    pub fn emergency_events(&self) -> broadcast::Receiver<Decision> {
        self.emergency.subscribe()
    }

    pub fn spawn(
        &mut self,
        task: impl std::future::Future<Output = ()> + Send + 'static,
    ) -> Result<(), Error> {
        if self.stop.is_cancelled() {
            return Err(Error::Stopped);
        }
        while self.tasks.try_join_next().is_some() {}
        self.tasks.spawn(task);
        Ok(())
    }

    fn expire(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| Instant::now() >= p.expires)
        {
            self.pending = None;
        }
    }
    pub fn state(&mut self) -> AgentState {
        self.expire();
        if self.pending.is_some() {
            AgentState::WaitingApproval
        } else {
            AgentState::Idle
        }
    }
    pub fn request(
        &mut self,
        effect: Effect,
        action: T,
        summary: &str,
    ) -> Result<Outcome<T>, Error> {
        if self.stop.is_cancelled() {
            return Err(Error::Stopped);
        }
        self.expire();
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        let tier = effect.tier();
        match tier {
            Tier::Observe => Ok(Outcome::Execute(action)),
            Tier::Input => Ok(Outcome::HighlightThenExecute(action)),
            Tier::Change | Tier::Sensitive => {
                if summary.trim().is_empty() {
                    return Err(Error::MissingSummary);
                }
                let approval = Approval {
                    action_id: Uuid::new_v4().to_string(),
                    tier,
                    summary: summary.into(),
                    screenshot_b64: None,
                    timeout_ms: 30_000,
                };
                self.pending = Some(Pending {
                    id: approval.action_id.clone(),
                    expires: Instant::now() + Duration::from_millis(approval.timeout_ms),
                    action,
                });
                Ok(Outcome::Pending(approval))
            }
        }
    }
    pub fn respond(&mut self, id: &str, decision: Decision) -> Result<Outcome<T>, Error> {
        if decision == Decision::KillAll {
            self.kill();
            return Ok(Outcome::Killed);
        }
        self.expire();
        let pending = self.pending.take_if(|p| p.id == id).ok_or(Error::Stale)?;
        Ok(match decision {
            Decision::Approve => Outcome::HighlightThenExecute(pending.action),
            _ => Outcome::Denied,
        })
    }
    pub fn kill(&mut self) {
        if self.stop.is_cancelled() {
            return;
        }
        self.stop.cancel();
        let _ = self.emergency.send(Decision::KillAll);
        self.tasks.abort_all();
        self.pending = None;
        if let Some(release) = self.release.take() {
            release()
        }
    }
}
impl<T> Drop for Session<T> {
    fn drop(&mut self) {
        self.kill()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Effect::*;
    #[tokio::test(start_paused = true)]
    async fn exact_action_once_or_expire() {
        let mut s = Session::new(|| {});
        assert_eq!(s.request(Recall, 1, ""), Ok(Outcome::Execute(1)));
        assert_eq!(
            s.request(ReversibleClick, 2, ""),
            Ok(Outcome::HighlightThenExecute(2))
        );
        for effect in [
            ModifyFile,
            Send,
            Submit,
            Install,
            Shell,
            Delete,
            Credentials,
            Payment,
        ] {
            let Outcome::Pending(p) = s.request(effect, 3, "confirm").unwrap() else {
                panic!()
            };
            assert_eq!(s.state(), AgentState::WaitingApproval);
            assert_eq!(s.request(Scroll, 4, ""), Err(Error::Busy));
            assert_eq!(s.respond("incorrect", Decision::Approve), Err(Error::Stale));
            assert_eq!(
                s.respond(&p.action_id, Decision::Approve),
                Ok(Outcome::HighlightThenExecute(3))
            );
            assert_eq!(
                s.respond(&p.action_id, Decision::Approve),
                Err(Error::Stale)
            );
        }
        let Outcome::Pending(p) = s.request(Delete, 5, "delete").unwrap() else {
            panic!()
        };
        assert_eq!(p.tier, Tier::Sensitive);
        tokio::time::advance(Duration::from_secs(30)).await;
        assert_eq!(
            s.respond(&p.action_id, Decision::Approve),
            Err(Error::Stale)
        );
        let Outcome::Pending(p) = s.request(Send, 6, "send").unwrap() else {
            panic!()
        };
        assert_eq!(p.tier, Tier::Change);
        assert_eq!(s.respond(&p.action_id, Decision::Deny), Ok(Outcome::Denied));
        assert_eq!(
            s.respond(&p.action_id, Decision::Approve),
            Err(Error::Stale)
        );
    }
    #[tokio::test]
    async fn emergency_stop() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut s = Session::new(move || tx.send(()).unwrap());
        let token = s.cancellation();
        let mut relay = s.emergency_events();
        s.spawn(std::future::pending()).unwrap();
        let Outcome::Pending(p) = s.request(Payment, 1, "pay").unwrap() else {
            panic!()
        };
        assert_eq!(s.respond("", Decision::KillAll), Ok(Outcome::Killed));
        assert!(token.is_cancelled());
        assert_eq!(relay.try_recv().unwrap(), Decision::KillAll);
        assert!(s
            .tasks
            .join_next()
            .await
            .unwrap()
            .unwrap_err()
            .is_cancelled());
        rx.await.unwrap();
        assert_eq!(s.state(), AgentState::Idle);
        assert_eq!(
            s.respond(&p.action_id, Decision::Approve),
            Err(Error::Stale)
        );
        assert_eq!(s.request(Screen, 2, ""), Err(Error::Stopped));
        s.kill();
    }
}
