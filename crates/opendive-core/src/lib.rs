//! Shared, platform-independent OpenDive contracts.

pub mod gemini;
pub mod memory;
pub mod protocol;
pub mod router;
pub mod safety;

pub const APP_NAME: &str = "OpenDive";

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentState {
    #[default]
    Idle,
    Listening,
    Thinking,
    Acting,
    WaitingApproval,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_starts_idle() {
        assert_eq!(AgentState::default(), AgentState::Idle);
    }
}
pub mod os_traits;
pub mod pairing;
pub mod voice;
