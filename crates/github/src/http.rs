//! Blocking GitHub.com transport. The caller supplies only validated paths,
//! never a host or an API-provided pagination or redirect URL.
use crate::{Error, Result};
use runfob_core::Secret;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::time::Duration;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use ureq::{
    Agent, Body,
    http::{HeaderValue, Method, Request, Response},
    tls::TlsConfig,
};
use zeroize::Zeroizing;

const MAX_BODY: u64 = 8 * 1024 * 1024;

pub(super) trait Transport: Send + Sync {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Body>>;
}

impl Transport for Agent {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Body>> {
        self.run(request).map_err(|_| Error::Network)
    }
}

pub(super) fn agent() -> Agent {
    #[allow(
        deprecated,
        reason = "The ring provider supports all setup and live OS cross-build targets"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .unversioned_rustls_crypto_provider(provider.into())
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .user_agent(concat!("runfob/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .max_redirects(0)
        .proxy(None)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent()
}

pub(super) fn timestamp(text: &str) -> Option<i64> {
    OffsetDateTime::parse(text, &Rfc3339)
        .ok()
        .map(|date| date.unix_timestamp())
}

pub(super) fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

pub(super) fn request<T: DeserializeOwned>(
    transport: &dyn Transport,
    method: Method,
    path: &str,
    bearer: &Secret,
    data: Option<Value>,
) -> Result<T> {
    let bytes = exchange(transport, method, path, bearer, data)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::Malformed)
}

fn exchange(
    transport: &dyn Transport,
    method: Method,
    path: &str,
    bearer: &Secret,
    data: Option<Value>,
) -> Result<Zeroizing<Vec<u8>>> {
    if !path.starts_with('/') || path.starts_with("//") {
        return Err(Error::InvalidInput);
    }
    let header = Zeroizing::new(format!("Bearer {}", bearer.expose()));
    let mut auth = HeaderValue::from_str(&header).map_err(|_| Error::InvalidCredential)?;
    auth.set_sensitive(true);
    let expected = match method {
        Method::POST => 201,
        Method::DELETE => 204,
        _ => 200,
    };
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("https://api.github.com{path}"))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10")
        .header("Authorization", auth);
    let body = if let Some(data) = data {
        builder = builder.header("Content-Type", "application/json");
        data.to_string().into_bytes()
    } else {
        Vec::new()
    };
    let request = builder.body(body).map_err(|_| Error::InvalidInput)?;
    let mut response = transport.send(request)?;
    if response.status().as_u16() != expected {
        return Err(http_error(response));
    }
    if expected == 204 {
        return Ok(Zeroizing::new(b"null".to_vec()));
    }
    Ok(Zeroizing::new(
        response
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_vec()
            .map_err(|_| Error::Network)?,
    ))
}

fn http_error(mut response: Response<Body>) -> Error {
    let status = response.status().as_u16();
    match status {
        401 => Error::Authentication,
        403 | 429 => {
            let number = |name| {
                response
                    .headers()
                    .get(name)?
                    .to_str()
                    .ok()?
                    .parse::<u64>()
                    .ok()
            };
            let retry = number("retry-after");
            let exhausted = number("x-ratelimit-remaining") == Some(0);
            let reset = number("x-ratelimit-reset").map(|reset| reset.saturating_sub(now() as u64));
            if status == 403 && !exhausted && retry.is_none() {
                // Secondary limits sometimes only identify themselves in the message.
                // Discard the body and never include GitHub-supplied text in errors.
                let message = response
                    .body_mut()
                    .with_config()
                    .limit(16_384)
                    .read_to_string()
                    .unwrap_or_default();
                if !message.to_ascii_lowercase().contains("rate limit") {
                    return Error::Forbidden;
                }
            }
            let wait = retry.or(if exhausted { reset } else { None }).unwrap_or(60);
            Error::RateLimited(Duration::from_secs(wait.max(1)))
        }
        404 => Error::NotFound,
        408 | 500..=599 => Error::Server(status),
        200..=299 => Error::Malformed,
        other => Error::Rejected(other),
    }
}
