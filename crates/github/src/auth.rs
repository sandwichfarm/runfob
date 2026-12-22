//! The installation token used to register workers never goes to a worker.
//! Optional history requests get a separate read-only token for one repository.
use crate::{
    Error, Result,
    http::{Transport, now, request, timestamp},
};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use runfob_core::{Credential, Scope, Secret};
use serde::Deserialize;
use serde_json::{Value, json};
use ureq::http::Method;

#[derive(Deserialize)]
struct Installation {
    id: u64,
}

#[derive(Deserialize)]
struct AccessToken {
    token: Secret,
    expires_at: String,
}

struct CachedToken {
    token: Secret,
    expires: i64,
    repo: Option<String>,
}

pub(super) struct Auth {
    credential: Credential,
    management: Option<CachedToken>,
    history: Option<CachedToken>,
}

pub(super) fn app_jwt(client_id: &str, private_key: &Secret, issued: i64) -> Result<Secret> {
    let pem = private_key.expose();
    if issued < 60 {
        return Err(Error::Clock);
    }
    if pem.len() > 32 * 1024 {
        return Err(Error::InvalidCredential);
    }
    let key = EncodingKey::from_rsa_pem(pem.as_bytes()).map_err(|_| Error::InvalidCredential)?;
    let claims = json!({"iss":client_id,"iat":issued - 60,"exp":issued + 540});
    encode(&Header::new(Algorithm::RS256), &claims, &key)
        .map(Secret::new)
        .map_err(|_| Error::InvalidCredential)
}

pub(super) fn discover(
    transport: &dyn Transport,
    scope: &Scope,
    client_id: &str,
    private_key: &Secret,
) -> Result<u64> {
    let target = match scope {
        Scope::Organization { org, .. } => Scope::Organization {
            org: org.clone(),
            group_id: 1,
        },
        _ => scope.clone(),
    };
    target.validate().map_err(|_| Error::InvalidScope)?;
    Credential::App {
        client_id: client_id.to_owned(),
        installation_id: 1,
        private_key: private_key.clone(),
    }
    .validate()
    .map_err(|_| Error::InvalidCredential)?;
    let jwt = app_jwt(client_id, private_key, now())?;
    let path = format!("{}/installation", crate::scope_path(&target));
    let installation: Installation = request(transport, Method::GET, &path, &jwt, None)?;
    if installation.id == 0 {
        return Err(Error::Malformed);
    }
    Ok(installation.id)
}

fn grants(scope: &Scope, history_repo: Option<&str>) -> Value {
    match (scope, history_repo) {
        (_, Some(repo)) => json!({"repositories":[repo],"permissions":{"actions":"read"}}),
        (Scope::Repository { repo, .. }, None) => {
            json!({"repositories":[repo],"permissions":{"administration":"write"}})
        }
        (Scope::Organization { .. }, None) => {
            json!({"permissions":{"organization_self_hosted_runners":"write"}})
        }
    }
}

impl Auth {
    pub(super) fn new(credential: &Credential) -> Self {
        Self {
            credential: credential.clone(),
            management: None,
            history: None,
        }
    }

    pub(super) fn token(
        &mut self,
        transport: &dyn Transport,
        scope: &Scope,
        history_repo: Option<&str>,
    ) -> Result<&Secret> {
        self.token_at(transport, scope, history_repo, now())
    }

    pub(super) fn token_at(
        &mut self,
        transport: &dyn Transport,
        scope: &Scope,
        history_repo: Option<&str>,
        current: i64,
    ) -> Result<&Secret> {
        let (client_id, installation_id, key) = match &self.credential {
            Credential::Token { token } => return Ok(token),
            Credential::App {
                client_id,
                installation_id,
                private_key,
            } => (client_id, installation_id, private_key),
        };
        let cache = if history_repo.is_some() {
            &mut self.history
        } else {
            &mut self.management
        };
        if cache.as_ref().is_none_or(|entry| {
            entry.repo.as_deref() != history_repo || entry.expires <= current + 60
        }) {
            let jwt = app_jwt(client_id, key, current)?;
            let access: AccessToken = request(
                transport,
                Method::POST,
                &format!("/app/installations/{installation_id}/access_tokens"),
                &jwt,
                Some(grants(scope, history_repo)),
            )
            .map_err(|error| match error {
                // A missing installation must not be interpreted by status()
                // as confirmation that a particular runner disappeared.
                Error::NotFound => Error::Authentication,
                other => other,
            })?;
            let expires = timestamp(&access.expires_at).ok_or(Error::Malformed)?;
            if expires <= current + 60 || access.token.expose().is_empty() {
                return Err(Error::Malformed);
            }
            *cache = Some(CachedToken {
                token: access.token,
                expires,
                repo: history_repo.map(String::from),
            });
        }
        Ok(&cache.as_ref().ok_or(Error::Authentication)?.token)
    }
}
