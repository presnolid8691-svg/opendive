//! Ordered, opt-in providers. Only transient failures can forward a request.
mod chat;
use crate::gemini::{Reply, Request};
pub use chat::{Backend, Chat};
use futures_util::future::BoxFuture;
use reqwest::header::HeaderValue;
use tokio::time::{Duration, Instant};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("provider rate limited")]
    RateLimited(Duration),
    #[error("provider unavailable")]
    Unavailable,
    #[error("authentication rejected")]
    Authentication,
    #[error("invalid request")]
    InvalidRequest,
    #[error("provider rejected request")]
    Rejected,
    #[error("invalid provider response")]
    InvalidResponse,
    #[error("no configured providers")]
    Empty,
}

pub(crate) fn status(code: u16, retry: Option<&HeaderValue>) -> Error {
    match code {
        401 | 403 => Error::Authentication,
        429 => Error::RateLimited(Duration::from_secs(
            retry
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .unwrap_or(60),
        )),
        408 | 500..=599 => Error::Unavailable,
        _ => Error::Rejected,
    }
}

pub trait Provider: Send + Sync {
    fn generate<'a>(&'a self, request: &'a Request) -> BoxFuture<'a, Result<Reply, Error>>;
}
struct Route {
    provider: Box<dyn Provider>,
    retry_at: Option<Instant>,
}

#[derive(Default)]
pub struct Router {
    routes: Vec<Route>,
}

impl Router {
    pub fn add(&mut self, provider: impl Provider + 'static) {
        self.routes.push(Route {
            provider: Box::new(provider),
            retry_at: None,
        });
    }
    pub async fn generate(&mut self, request: &Request) -> Result<Reply, Error> {
        let mut earliest: Option<Instant> = None;
        let mut unavailable = false;
        for route in &mut self.routes {
            let retry = match route.retry_at {
                Some(at) if at > Instant::now() => at,
                _ => match route.provider.generate(request).await {
                    Err(Error::RateLimited(delay)) => {
                        let at = Instant::now()
                            + delay.clamp(Duration::from_secs(1), Duration::from_secs(86400));
                        route.retry_at = Some(at);
                        at
                    }
                    Err(Error::Unavailable) => {
                        unavailable = true;
                        continue;
                    }
                    result => return result,
                },
            };
            earliest = Some(earliest.map_or(retry, |at| at.min(retry)));
        }
        if unavailable {
            return Err(Error::Unavailable);
        }
        Err(earliest.map_or(Error::Empty, |at| {
            Error::RateLimited(at.saturating_duration_since(Instant::now()))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, sync::Mutex};
    struct Mock(Mutex<VecDeque<Result<&'static str, Error>>>);
    impl Provider for Mock {
        fn generate<'a>(&'a self, _: &'a Request) -> BoxFuture<'a, Result<Reply, Error>> {
            Box::pin(async {
                let text = self
                    .0
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("unexpected request")?;
                Ok(Reply {
                    parts: vec![serde_json::json!({"text":text})],
                })
            })
        }
    }
    #[tokio::test(start_paused = true)]
    async fn cooldown_failover_and_recovery() {
        let mut router = Router::default();
        let req = Request::prompt("hello");
        assert_eq!(router.generate(&req).await.unwrap_err(), Error::Empty);
        let wait = Duration::from_secs(10);
        router.add(Mock(Mutex::new(
            [
                Err(Error::RateLimited(wait)),
                Ok("primary"),
                Err(Error::Authentication),
            ]
            .into(),
        )));
        router.add(Mock(Mutex::new(
            [Err(Error::Unavailable), Ok("fallback")].into(),
        )));
        router.add(Mock(Mutex::new([Ok("last")].into())));
        assert_eq!(
            router.generate(&req).await.unwrap().parts[0]["text"],
            "last"
        );
        assert_eq!(
            router.generate(&req).await.unwrap().parts[0]["text"],
            "fallback"
        );
        tokio::time::advance(wait).await;
        assert_eq!(
            router.generate(&req).await.unwrap().parts[0]["text"],
            "primary"
        );
        assert_eq!(
            router.generate(&req).await.unwrap_err(),
            Error::Authentication
        );
    }

    #[tokio::test(start_paused = true)]
    async fn exhausted_routes_do_not_spin() {
        let mut router = Router::default();
        let req = Request::prompt("hello");
        for secs in [15, 5] {
            router.add(Mock(Mutex::new(
                [Err(Error::RateLimited(Duration::from_secs(secs)))].into(),
            )));
        }
        for _ in 0..2 {
            assert_eq!(
                router.generate(&req).await.unwrap_err(),
                Error::RateLimited(Duration::from_secs(5))
            );
        }
    }
}
