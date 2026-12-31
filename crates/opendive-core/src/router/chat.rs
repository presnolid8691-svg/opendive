//! Chat Completions adapters for the explicitly enabled reasoning fallbacks.
use super::{status, Error, Provider, Reply, Request};
use futures_util::future::BoxFuture;
use reqwest::{header::HeaderValue, Client};
use serde_json::{json, Map, Value};
use std::time::Duration;

pub enum Backend<'a> {
    Groq(&'a str),
    Cerebras(&'a str),
    OpenRouter(&'a str),
    Ollama,
}

pub struct Chat {
    client: Client,
    endpoint: &'static str,
    auth: Option<HeaderValue>,
    model: String,
}

impl Chat {
    pub fn new(backend: Backend<'_>, model: &str) -> Result<Self, Error> {
        let (endpoint, key) = match backend {
            Backend::Groq(k) => ("https://api.groq.com/openai/v1/chat/completions", Some(k)),
            Backend::Cerebras(k) => ("https://api.cerebras.ai/v1/chat/completions", Some(k)),
            Backend::OpenRouter(k) => ("https://openrouter.ai/api/v1/chat/completions", Some(k)),
            Backend::Ollama => ("http://127.0.0.1:11434/v1/chat/completions", None),
        };
        let mut builder = Client::builder()
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none());
        let auth = if let Some(key) = key {
            if key.trim().is_empty() {
                return Err(Error::Authentication);
            }
            let mut value = HeaderValue::from_str(&format!("Bearer {key}"))
                .map_err(|_| Error::Authentication)?;
            value.set_sensitive(true);
            Some(value)
        } else {
            builder = builder.no_proxy();
            None
        };
        Ok(Self {
            client: builder.build().map_err(|_| Error::Unavailable)?,
            endpoint,
            auth,
            model: model.into(),
        })
    }

    fn body(&self, request: &Request) -> Result<Value, Error> {
        let mut messages = vec![];
        for turn in &request.contents {
            let role = match turn["role"].as_str() {
                Some("model") => "assistant",
                Some("user") => "user",
                _ => return Err(Error::InvalidRequest),
            };
            let mut calls = vec![];
            let mut text = String::new();
            for part in turn["parts"].as_array().ok_or(Error::InvalidRequest)? {
                if let Some(t) = part["text"].as_str() {
                    if part["thought"] != true {
                        text.push_str(t)
                    }
                } else if let Some(call) = part.get("functionCall") {
                    let id = call["id"].as_str().ok_or(Error::InvalidRequest)?;
                    calls.push(json!({"type":"function","id":id,"function":{"name":call["name"],"arguments":call["args"].to_string()}}));
                } else if let Some(result) = part.get("functionResponse") {
                    let id = result["id"].as_str().ok_or(Error::InvalidRequest)?;
                    messages.push(json!({"role":"tool","tool_call_id":id,"content":result["response"].to_string()}));
                } else {
                    return Err(Error::InvalidRequest);
                }
            }
            if !calls.is_empty() {
                messages.push(json!({"role":role,"content":text,"tool_calls":calls}));
            } else if !text.is_empty() {
                messages.push(json!({"role":role,"content":text}));
            }
        }
        let mut tools = vec![];
        for group in &request.tools {
            for declaration in group["functionDeclarations"]
                .as_array()
                .ok_or(Error::InvalidRequest)?
            {
                tools.push(json!({"type":"function","function":declaration}));
            }
        }
        let mut body = json!({"model":self.model,"messages":messages});
        if !tools.is_empty() {
            body["tools"] = Value::Array(tools)
        }
        Ok(body)
    }

    fn reply(data: Value) -> Result<Reply, Error> {
        let choice = &data["choices"][0];
        if !matches!(
            choice["finish_reason"].as_str(),
            Some("stop" | "tool_calls")
        ) {
            return Err(Error::Rejected);
        }
        let message = &choice["message"];
        let mut parts = vec![];
        if let Some(text) = message["content"].as_str() {
            parts.push(json!({"text":text}));
        }
        if let Some(calls) = message["tool_calls"].as_array() {
            for call in calls {
                let id = call["id"].as_str().ok_or(Error::InvalidResponse)?;
                let function = &call["function"];
                let name = function["name"].as_str().ok_or(Error::InvalidResponse)?;
                let args: Map<String, Value> = serde_json::from_str(
                    function["arguments"]
                        .as_str()
                        .ok_or(Error::InvalidResponse)?,
                )
                .map_err(|_| Error::InvalidResponse)?;
                parts.push(json!({"functionCall":{"name":name,"id":id,"args":args}}));
            }
        }
        if parts.is_empty() {
            return Err(Error::InvalidResponse);
        }
        Ok(Reply { parts })
    }
}

impl Provider for Chat {
    fn generate<'a>(&'a self, request: &'a Request) -> BoxFuture<'a, Result<Reply, Error>> {
        Box::pin(async move {
            let mut post = self.client.post(self.endpoint).json(&self.body(request)?);
            if let Some(auth) = &self.auth {
                post = post.header("authorization", auth.clone())
            }
            let response = post.send().await.map_err(|_| Error::Unavailable)?;
            if !response.status().is_success() {
                return Err(status(
                    response.status().as_u16(),
                    response.headers().get("retry-after"),
                ));
            }
            Self::reply(response.json().await.map_err(|_| Error::InvalidResponse)?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gemini::ToolResult;
    #[test]
    fn translates_tool_history() {
        let chat = Chat::new(Backend::Ollama, "local").unwrap();
        assert!(chat.auth.is_none());
        let mut req = Request::prompt("lookup");
        req.tools
            .push(json!({"functionDeclarations":[{"name":"lookup"}]}));
        let reply = Chat::reply(
            json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[
                {"id":"act","function":{"name":"lookup","arguments":"{}"}}
            ]}}]}),
        )
        .unwrap();
        let call = reply.calls().unwrap().remove(0);
        req.continue_with(
            reply,
            &[ToolResult {
                name: call.name,
                id: call.id,
                response: Map::new(),
            }],
        );
        let body = chat.body(&req).unwrap();
        assert_eq!(body["tools"][0]["function"]["name"], "lookup");
        assert_eq!(body["messages"][1]["tool_calls"][0]["id"], "act");
        assert_eq!(body["messages"][2]["tool_call_id"], "act");
    }
}
