use crate::{INDEX, MAX_INDEX, Release, SIGNATURE, public_key, storage::bounded};
use anyhow::{Context, Result, anyhow, ensure};
use runfob_core::{Secret, VERSION};
use serde::Deserialize;
use std::{
    io::{self, Read},
    sync::Arc,
    time::Duration,
};
use ureq::{
    Agent, Body,
    http::{HeaderValue, Response, Uri},
    tls::TlsConfig,
};
use zeroize::Zeroizing;

const API: &str = "https://api.github.com/repos/sandwichfarm/runfob/releases";
const PUBLIC: &str = "https://github.com/sandwichfarm/runfob/releases/download";
const BINARY: &str = "application/octet-stream";
const JSON: &str = "application/vnd.github+json";

#[derive(Debug, thiserror::Error)]
pub(crate) enum NetworkError {
    #[error("could not reach GitHub Releases")]
    Transport,
    #[error("GitHub Releases returned HTTP {0}")]
    Http(u16),
    #[error("GitHub Releases stream failed ({0:?})")]
    Read(io::ErrorKind),
}

/// Identify transport or HTTP failures without exposing a signed URL. Invalid
/// metadata, integrity failures and local storage errors remain distinct.
pub fn is_network_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause.is::<NetworkError>()
            || cause
                .downcast_ref::<io::Error>()
                .and_then(io::Error::get_ref)
                .is_some_and(|inner| inner.is::<NetworkError>())
    })
}

pub(crate) fn agent() -> Agent {
    #[allow(
        deprecated,
        reason = "use the same ring provider across host and setup build targets"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(provider))
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .user_agent(concat!("runfob/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .timeout_global(Some(Duration::from_secs(3600)))
        .build()
        .into()
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    id: u64,
}

#[derive(Deserialize)]
struct Tag {
    tag_name: String,
    assets: Vec<Asset>,
}

pub(crate) struct Source {
    agent: Agent,
    private: Option<(HeaderValue, Vec<Asset>)>,
}

impl Release {
    /// Public downloads are anonymous. For private releases supply a dedicated
    /// token with read-only access to the runfob repository's contents.
    pub fn fetch(token: Option<&Secret>) -> Result<Self> {
        Self::fetch_from(agent(), token, &public_key()?)
    }

    pub(crate) fn fetch_from(agent: Agent, token: Option<&Secret>, key: &[u8; 32]) -> Result<Self> {
        let source = Source::new(agent, token)?;
        let json = bounded(source.asset(INDEX)?, MAX_INDEX)?;
        let sig = bounded(source.asset(SIGNATURE)?, 64)?;
        Self::verify_with_key(&json, &sig, key)
    }
}

// Neither API errors nor transport errors should expose the response body,
// Authorization, or a redirect URL containing a temporary signed query.
fn get(
    agent: &Agent,
    url: &str,
    accept: &str,
    auth: Option<&HeaderValue>,
) -> Result<Response<Body>> {
    let mut req = agent
        .get(url)
        .header("Accept", accept)
        .header("Accept-Encoding", "identity");
    if let Some(value) = auth {
        req = req
            .header("Authorization", value.clone())
            .header("X-GitHub-Api-Version", "2026-03-10");
    }
    req.call().map_err(|_| anyhow!(NetworkError::Transport))
}

struct Download<R>(R);

impl<R: Read> Read for Download<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0
            .read(buf)
            .map_err(|error| io::Error::new(error.kind(), NetworkError::Read(error.kind())))
    }
}

fn success(response: Response<Body>) -> Result<impl Read> {
    let status = response.status().as_u16();
    ensure!(status == 200, NetworkError::Http(status));
    Ok(Download(response.into_body().into_reader()))
}

impl Source {
    pub(crate) fn new(agent: Agent, token: Option<&Secret>) -> Result<Self> {
        let private = if let Some(token) = token {
            let text = token.expose();
            ensure!(
                !text.is_empty() && text.bytes().all(|c| c.is_ascii_graphic()),
                "invalid release token"
            );
            let secret = Zeroizing::new(format!("Bearer {text}"));
            let mut auth =
                HeaderValue::from_bytes(secret.as_bytes()).context("invalid release token")?;
            auth.set_sensitive(true);
            let url = format!("{API}/tags/v{VERSION}");
            let listing = success(get(&agent, &url, JSON, Some(&auth))?)?;
            let tag: Tag = serde_json::from_slice(&bounded(listing, 1024 * 1024)?)
                .map_err(|_| anyhow!("invalid GitHub release metadata"))?;
            ensure!(
                tag.tag_name == format!("v{VERSION}"),
                "unexpected GitHub release tag"
            );
            Some((auth, tag.assets))
        } else {
            None
        };
        Ok(Self { agent, private })
    }

    pub(crate) fn asset(&self, name: &str) -> Result<impl Read + use<>> {
        let mut response = if let Some((auth, assets)) = &self.private {
            // Derive the endpoint only from the numeric ID. Never authorize
            // server-supplied URLs, including browser_download_url.
            let mut matches = assets.iter().filter(|a| a.name == name);
            let asset = matches
                .next()
                .with_context(|| format!("missing GitHub asset {name}"))?;
            ensure!(
                asset.id > 0 && matches.next().is_none(),
                "ambiguous GitHub asset {name}"
            );
            let url = format!("{API}/assets/{}", asset.id);
            get(&self.agent, &url, BINARY, Some(auth))?
        } else {
            let url = format!("{PUBLIC}/v{VERSION}/{name}");
            get(&self.agent, &url, BINARY, None)?
        };

        if matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            let location = response
                .headers()
                .get("location")
                .context("missing GitHub redirect")?
                .to_str()
                .context("invalid GitHub redirect")?;
            let uri: Uri = location
                .parse()
                .map_err(|_| anyhow!("invalid GitHub redirect"))?;
            ensure!(
                uri.scheme_str() == Some("https")
                    && matches!(
                        uri.authority().map(|a| a.as_str()),
                        Some(
                            "release-assets.githubusercontent.com"
                                | "objects.githubusercontent.com"
                                | "github-releases.githubusercontent.com"
                        )
                    ),
                "untrusted GitHub redirect"
            );
            response = get(&self.agent, location, BINARY, None)?;
        }
        success(response)
    }
}
