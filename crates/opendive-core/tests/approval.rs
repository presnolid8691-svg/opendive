use opendive_core::{
    gemini::Reply,
    protocol::{Decision, Envelope, Message},
    safety::{Effect, Error, Outcome, Session},
};
use serde_json::json;

#[test]
fn approval_round_trip_preserves_the_original_call() {
    let reply: Reply = serde_json::from_value(json!({"parts":[{
        "functionCall":{"name":"send","args":{"recipient":"Ada","tier":0}}
    }]}))
    .unwrap();
    let call = reply.calls().unwrap().remove(0);
    let mut session = Session::new(|| {});
    // Local classification ignores the model's suggested tier.
    let effect = match call.name.as_str() {
        "send" => Effect::Send,
        _ => panic!("unexpected tool"),
    };
    let Outcome::Pending(approval) = session.request(effect, call, "Send to Ada").unwrap() else {
        panic!("missing approval")
    };
    let frame = Envelope::new(100, Message::ActionApprovalRequest(approval));
    let wire = serde_json::to_value(frame).unwrap();
    assert_eq!(wire["payload"]["tier"], 2);
    let response: Envelope = serde_json::from_value(json!({
        "id":"cfb7294f-5b67-4463-a72a-f2c5e34b87f8","v":1,"ts":101,
        "type":"ACTION_APPROVAL_RESPONSE",
        "payload":{"action_id":wire["payload"]["action_id"],"decision":"APPROVE"}
    }))
    .unwrap();
    let Message::ActionApprovalResponse {
        action_id,
        decision,
    } = response.message
    else {
        panic!()
    };
    let Outcome::HighlightThenExecute(original) = session.respond(&action_id, decision).unwrap()
    else {
        panic!()
    };
    assert_eq!(original.args["recipient"], "Ada");
    assert!(matches!(
        session.respond(&action_id, Decision::Approve),
        Err(Error::Stale)
    ));
}
