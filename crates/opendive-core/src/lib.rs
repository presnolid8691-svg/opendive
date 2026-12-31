//! Shared, platform-independent OpenDive contracts.

pub const APP_NAME: &str = "OpenDive";

#[derive(Debug, Default, PartialEq, Eq)]
pub enum AgentState {
    #[default]
    Idle,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_starts_idle() {
        assert_eq!(AgentState::default(), AgentState::Idle);
    }
}
