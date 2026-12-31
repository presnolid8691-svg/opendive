//! Version-one messages. Authenticate the peer before dispatching any frame.
use crate::{safety::Tier, AgentState};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Envelope {
    #[serde(deserialize_with = "version")]
    v: u8,
    #[serde(deserialize_with = "message_id")]
    id: Uuid,
    pub ts: u64,
    #[serde(flatten)]
    pub message: Message,
}

fn version<'de, D: Deserializer<'de>>(de: D) -> Result<u8, D::Error> {
    match u8::deserialize(de)? {
        1 => Ok(1),
        _ => Err(serde::de::Error::custom("unsupported protocol version")),
    }
}

fn message_id<'de, D: Deserializer<'de>>(de: D) -> Result<Uuid, D::Error> {
    let id = Uuid::deserialize(de)?;
    if id.get_version_num() != 4 || id.get_variant() != uuid::Variant::RFC4122 {
        return Err(serde::de::Error::custom("expected UUID v4"));
    }
    Ok(id)
}

impl Envelope {
    pub fn new(timestamp_ms: u64, message: Message) -> Self {
        Self {
            v: 1,
            id: Uuid::new_v4(),
            ts: timestamp_ms,
            message,
        }
    }
    pub fn id(&self) -> Uuid {
        self.id
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "payload", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Message {
    PairHandshake {
        token: String,
        device_name: String,
        public_key: String,
    },
    PairAck {
        device_name: String,
        public_key: String,
    },
    AudioChunk {
        codec: Codec,
        sample_rate_hz: u32,
        data_b64: String,
    },
    AudioBargeIn {},
    VoiceStart {},
    VoiceStop {},
    AgentState {
        state: AgentState,
    },
    ActionApprovalRequest(Approval),
    ActionApprovalResponse {
        action_id: String,
        decision: Decision,
    },
    ClipboardSync {
        text: String,
    },
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Codec {
    Pcm,
    Opus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Approval {
    pub action_id: String,
    pub tier: Tier,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot_b64: Option<String>,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Decision {
    Approve,
    Deny,
    KillAll,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blueprint_wire_format() {
        let mut wire = json!({"v":1,"id":"e04d81b3-2ab2-4d30-b1fb-17338f1640cb","ts":1735641600000_u64,
            "type":"ACTION_APPROVAL_REQUEST","payload":{"action_id":"act_9182","tier":2,"summary":"Send","timeout_ms":30000}});
        let msg: Envelope = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(msg).unwrap(), wire);
        for (field, value) in [
            ("id", json!(Uuid::nil())),
            ("v", json!(2)),
            ("type", json!("UNKNOWN")),
        ] {
            let mut bad = wire.clone();
            bad[field] = value;
            assert!(serde_json::from_value::<Envelope>(bad).is_err());
        }
        wire["payload"]["tier"] = json!(4);
        assert!(serde_json::from_value::<Envelope>(wire).is_err());
    }

    #[test]
    fn round_trip() {
        use Message::*;
        for message in [
            PairHandshake {
                token: "fixture".into(),
                device_name: "phone".into(),
                public_key: "a".into(),
            },
            PairAck {
                device_name: "desktop".into(),
                public_key: "b".into(),
            },
            AudioChunk {
                codec: Codec::Pcm,
                sample_rate_hz: 16000,
                data_b64: "AAA=".into(),
            },
            AudioBargeIn {},
            VoiceStart {},
            VoiceStop {},
            AgentState {
                state: crate::AgentState::WaitingApproval,
            },
            ActionApprovalResponse {
                action_id: "a".into(),
                decision: Decision::KillAll,
            },
            ClipboardSync {
                text: "こんにちは".into(),
            },
        ] {
            let frame = Envelope::new(12, message);
            let bytes = serde_json::to_vec(&frame).unwrap();
            assert!(serde_json::from_slice::<Envelope>(&bytes).unwrap() == frame);
        }
    }
}
