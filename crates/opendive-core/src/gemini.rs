//! Gemini REST and Live transports. Tool calls are untrusted proposals.
//! Dispatch only after local validation and a safety session decision.
use crate::router::{status, Error, Provider};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{future::BoxFuture, SinkExt, StreamExt};
use reqwest::{header::HeaderValue, Client};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
    MaybeTlsStream, WebSocketStream,
};

const LIVE: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
const KEY: &str = "x-goog-api-key";

#[derive(Serialize)]
pub struct Request {
    pub contents: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Value>,
}
impl Request {
    pub fn prompt(text: &str) -> Self {
        Self {
            contents: vec![json!({"role":"user","parts":[{"text":text}]})],
            tools: vec![],
        }
    }
    /// Preserve opaque model parts (including thought signatures) on round trips.
    pub fn continue_with(&mut self, reply: Reply, results: &[ToolResult]) {
        self.contents
            .push(json!({"role":"model","parts":reply.parts}));
        let parts: Vec<_> = results
            .iter()
            .map(|r| json!({"functionResponse":r}))
            .collect();
        self.contents.push(json!({"role":"user","parts":parts}));
    }
}

#[derive(Debug, Deserialize)]
pub struct Reply {
    pub parts: Vec<Value>,
}
impl Reply {
    pub fn calls(&self) -> Result<Vec<ToolCall>, Error> {
        self.parts
            .iter()
            .filter_map(|p| p.get("functionCall"))
            .map(|v| serde_json::from_value(v.clone()).map_err(|_| Error::InvalidResponse))
            .collect()
    }
}

#[derive(Debug, Deserialize)]
pub struct ToolCall {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub args: Map<String, Value>,
}
#[derive(Serialize)]
pub struct ToolResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub response: Map<String, Value>,
}

pub struct Gemini {
    key: HeaderValue,
    model: String,
    http: Client,
}

fn model_name(name: &str) -> Result<String, Error> {
    let name = name.strip_prefix("models/").unwrap_or(name);
    if name.is_empty()
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
    {
        return Err(Error::InvalidRequest);
    }
    Ok(format!("models/{name}"))
}

impl Gemini {
    pub fn new(key: &str, model: &str) -> Result<Self, Error> {
        if key.trim().is_empty() {
            return Err(Error::Authentication);
        }
        let mut key = HeaderValue::from_str(key).map_err(|_| Error::Authentication)?;
        key.set_sensitive(true);
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| Error::Unavailable)?;
        Ok(Self {
            key,
            model: model_name(model)?,
            http,
        })
    }

    fn request(&self, body: &Request) -> Result<reqwest::Request, Error> {
        self.http
            .post(format!(
                "https://generativelanguage.googleapis.com/v1beta/{}:generateContent",
                self.model
            ))
            .header(KEY, self.key.clone())
            .json(body)
            .build()
            .map_err(|_| Error::InvalidRequest)
    }

    async fn parse(response: reqwest::Response) -> Result<Reply, Error> {
        if !response.status().is_success() {
            return Err(status(
                response.status().as_u16(),
                response.headers().get("retry-after"),
            ));
        }
        let data: Value = response.json().await.map_err(|_| Error::InvalidResponse)?;
        if data.pointer("/promptFeedback/blockReason").is_some() {
            return Err(Error::Rejected);
        }
        let candidate = &data["candidates"][0];
        if let Some(reason) = candidate["finishReason"].as_str() {
            if reason != "STOP" {
                return Err(Error::Rejected);
            }
        }
        let reply: Reply = serde_json::from_value(candidate["content"].clone())
            .map_err(|_| Error::InvalidResponse)?;
        if reply.parts.is_empty() {
            return Err(Error::InvalidResponse);
        }
        reply.calls()?;
        Ok(reply)
    }

    pub async fn live(
        &self,
        model: &str,
        tools: &[Value],
    ) -> Result<Live<MaybeTlsStream<tokio::net::TcpStream>>, Error> {
        let model = model_name(model)?;
        let mut request = LIVE
            .into_client_request()
            .map_err(|_| Error::InvalidRequest)?;
        request.headers_mut().insert(KEY, self.key.clone());
        let (socket, _) = connect_async(request).await.map_err(|err| match err {
            tokio_tungstenite::tungstenite::Error::Http(r) => {
                status(r.status().as_u16(), r.headers().get("retry-after"))
            }
            _ => Error::Unavailable,
        })?;
        Live::setup(socket, &model, tools).await
    }
}

impl Provider for Gemini {
    fn generate<'a>(&'a self, request: &'a Request) -> BoxFuture<'a, Result<Reply, Error>> {
        Box::pin(async move {
            let response = self
                .http
                .execute(self.request(request)?)
                .await
                .map_err(|_| Error::Unavailable)?;
            Self::parse(response).await
        })
    }
}

/// Split handles allow microphone input during model playback.
pub struct Live<S> {
    pub input: LiveInput<S>,
    pub output: LiveOutput<S>,
}
pub struct LiveInput<S>(futures_util::stream::SplitSink<WebSocketStream<S>, Message>);
pub struct LiveOutput<S>(futures_util::stream::SplitStream<WebSocketStream<S>>);

impl<S: AsyncRead + AsyncWrite + Unpin> Live<S> {
    async fn setup(
        socket: WebSocketStream<S>,
        model: &str,
        tools: &[Value],
    ) -> Result<Self, Error> {
        let (input, output) = socket.split();
        let mut live = Self {
            input: LiveInput(input),
            output: LiveOutput(output),
        };
        live.input.send(json!({"setup":{"model":model,"generationConfig":{"responseModalities":["AUDIO"]},"tools":tools}})).await?;
        if !live.output.frame().await?["setupComplete"].is_object() {
            return Err(Error::InvalidResponse);
        }
        Ok(live)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> LiveInput<S> {
    async fn send(&mut self, value: Value) -> Result<(), Error> {
        self.0
            .send(Message::text(value.to_string()))
            .await
            .map_err(|_| Error::Unavailable)
    }
    pub async fn text(&mut self, text: &str) -> Result<(), Error> {
        self.send(json!({"realtimeInput":{"text":text}})).await
    }
    /// Mono signed 16-bit PCM at 16 kHz.
    pub async fn audio(&mut self, pcm: &[i16]) -> Result<(), Error> {
        let bytes: Vec<_> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.send(json!({"realtimeInput":{"audio":{"mimeType":"audio/pcm;rate=16000","data":STANDARD.encode(bytes)}}})).await
    }
    pub async fn audio_end(&mut self) -> Result<(), Error> {
        self.send(json!({"realtimeInput":{"audioStreamEnd":true}}))
            .await
    }
    pub async fn respond(&mut self, results: &[ToolResult]) -> Result<(), Error> {
        self.send(json!({"toolResponse":{"functionResponses":results}}))
            .await
    }
    pub async fn close(&mut self) -> Result<(), Error> {
        self.0.close().await.map_err(|_| Error::Unavailable)
    }
}

#[derive(Debug)]
pub enum Event {
    Content {
        audio: Vec<Vec<u8>>,
        text: String,
        interrupted: bool,
        turn_complete: bool,
    },
    Calls(Vec<ToolCall>),
    Cancel(Vec<String>),
    Metadata(Value),
}

impl<S: AsyncRead + AsyncWrite + Unpin> LiveOutput<S> {
    async fn frame(&mut self) -> Result<Value, Error> {
        loop {
            let message = self
                .0
                .next()
                .await
                .ok_or(Error::Unavailable)?
                .map_err(|_| Error::Unavailable)?;
            match message {
                Message::Text(_) | Message::Binary(_) => {}
                Message::Close(_) => return Err(Error::Unavailable),
                _ => continue,
            }
            let value: Value =
                serde_json::from_slice(&message.into_data()).map_err(|_| Error::InvalidResponse)?;
            if !value.is_object() {
                return Err(Error::InvalidResponse);
            }
            if value.get("error").is_some() {
                return Err(Error::Rejected);
            }
            return Ok(value);
        }
    }
    pub async fn receive(&mut self) -> Result<Event, Error> {
        let value = self.frame().await?;
        if let Some(tool) = value.get("toolCall") {
            return serde_json::from_value(tool["functionCalls"].clone())
                .map(Event::Calls)
                .map_err(|_| Error::InvalidResponse);
        }
        if let Some(cancel) = value.get("toolCallCancellation") {
            return serde_json::from_value(cancel["ids"].clone())
                .map(Event::Cancel)
                .map_err(|_| Error::InvalidResponse);
        }
        if let Some(content) = value.get("serverContent") {
            let mut audio = vec![];
            let mut text = String::new();
            if let Some(parts) = content
                .pointer("/modelTurn/parts")
                .and_then(Value::as_array)
            {
                for part in parts {
                    if let Some(data) = part.get("inlineData") {
                        let encoded = data["data"].as_str().ok_or(Error::InvalidResponse)?;
                        audio.push(
                            STANDARD
                                .decode(encoded)
                                .map_err(|_| Error::InvalidResponse)?,
                        );
                    }
                    if let Some(t) = part["text"].as_str() {
                        text.push_str(t)
                    }
                }
            }
            return Ok(Event::Content {
                audio,
                text,
                interrupted: content["interrupted"] == true,
                turn_complete: content["turnComplete"] == true,
            });
        }
        Ok(Event::Metadata(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::{http::Response, protocol::Role};

    #[tokio::test]
    async fn rest_tool_roundtrip() {
        let client = Gemini::new("fixture", "models/test").unwrap();
        let mut req = Request::prompt("weather");
        req.tools
            .push(json!({"functionDeclarations":[{"name":"weather"}]}));
        let http = client.request(&req).unwrap();
        assert!(http.headers()[KEY].is_sensitive());
        assert!(!format!("{http:?}").contains("fixture"));
        let body: Value = serde_json::from_slice(http.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(body["contents"][0]["parts"][0]["text"], "weather");
        let part = json!({"thoughtSignature":"opaque","functionCall":{"name":"weather","args":{"city":"Lima"}}});
        let mock = json!({"candidates":[{"finishReason":"STOP","content":{"parts":[part]}}]});
        let reply = Gemini::parse(Response::new(mock.to_string()).into())
            .await
            .unwrap();
        let call = reply.calls().unwrap().remove(0);
        assert_eq!(call.args["city"], "Lima");
        req.continue_with(
            reply,
            &[ToolResult {
                id: call.id,
                name: call.name,
                response: Map::new(),
            }],
        );
        assert_eq!(req.contents[1]["parts"][0], part);
        assert_eq!(
            req.contents[2]["parts"][0]["functionResponse"]["name"],
            "weather"
        );
    }

    #[tokio::test]
    async fn errors_do_not_expose_provider_body() {
        for (code, expected) in [
            (403, Error::Authentication),
            (429, Error::RateLimited(Duration::from_secs(9))),
            (503, Error::Unavailable),
            (200, Error::InvalidResponse),
        ] {
            let response = Response::builder()
                .status(code)
                .header("retry-after", "9")
                .body("private")
                .unwrap();
            assert_eq!(Gemini::parse(response.into()).await.unwrap_err(), expected);
        }
    }

    type Socket = WebSocketStream<tokio::io::DuplexStream>;
    async fn read(socket: &mut Socket) -> Value {
        serde_json::from_slice(&socket.next().await.unwrap().unwrap().into_data()).unwrap()
    }

    #[tokio::test]
    async fn duplex_live_session() {
        let (a, b) = tokio::io::duplex(4096);
        let client = Socket::from_raw_socket(a, Role::Client, None).await;
        let mut server = Socket::from_raw_socket(b, Role::Server, None).await;
        let mock = async {
            assert_eq!(read(&mut server).await["setup"]["model"], "models/mock");
            server
                .send(Message::text(r#"{"setupComplete":{}}"#))
                .await
                .unwrap();
            assert_eq!(
                read(&mut server).await["realtimeInput"]["audio"]["data"],
                "AQD//w=="
            );
            for frame in [
                json!({"serverContent":{"modelTurn":{"parts":[{"inlineData":{"data":"AQI="}}]},"turnComplete":true}}),
                json!({"serverContent":{"interrupted":true}}),
                json!({"toolCall":{"functionCalls":[{"id":"1","name":"lookup","args":{}}]}}),
            ] {
                server
                    .send(Message::binary(frame.to_string().into_bytes()))
                    .await
                    .unwrap();
            }
            assert_eq!(
                read(&mut server).await["toolResponse"]["functionResponses"][0]["id"],
                "1"
            );
            server
                .send(Message::text(r#"{"toolCallCancellation":{"ids":["1"]}}"#))
                .await
                .unwrap();
            server.send(Message::text("broken")).await.unwrap();
        };
        let session = async {
            let mut live = Live::setup(client, "models/mock", &[]).await.unwrap();
            live.input.audio(&[1, -1]).await.unwrap();
            assert!(
                matches!(live.output.receive().await.unwrap(),Event::Content{audio,turn_complete:true,..} if audio[0]==[1,2])
            );
            assert!(matches!(
                live.output.receive().await.unwrap(),
                Event::Content {
                    interrupted: true,
                    ..
                }
            ));
            let Event::Calls(mut calls) = live.output.receive().await.unwrap() else {
                panic!()
            };
            let call = calls.remove(0);
            live.input
                .respond(&[ToolResult {
                    id: call.id,
                    name: call.name,
                    response: Map::new(),
                }])
                .await
                .unwrap();
            assert!(
                matches!(live.output.receive().await.unwrap(),Event::Cancel(ids) if ids==["1"])
            );
            assert_eq!(
                live.output.receive().await.unwrap_err(),
                Error::InvalidResponse
            );
        };
        tokio::join!(mock, session);
    }
}
