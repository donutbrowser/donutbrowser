//! OpenID Connect sign-in (authorization code flow with PKCE, S256), for
//! Keycloak or any provider that publishes a discovery document. It signs in
//! accounts that already exist here; it never creates one.

use std::time::{Duration, Instant};

use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use crate::config::OidcConfig;
use crate::util::b64url;

const CACHE_TTL: Duration = Duration::from_secs(3600);

#[derive(Clone, Debug, Deserialize)]
pub struct Discovery {
  pub issuer: String,
  pub authorization_endpoint: String,
  pub token_endpoint: String,
  pub jwks_uri: String,
}

#[derive(Debug, Deserialize)]
pub struct IdClaims {
  pub sub: String,
  pub iss: String,
  #[serde(default)]
  pub email: Option<String>,
  #[serde(default)]
  pub email_verified: Option<bool>,
  #[serde(default)]
  pub nonce: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
  id_token: Option<String>,
}

pub struct OidcClient {
  pub config: OidcConfig,
  http: reqwest::Client,
  discovery: RwLock<Option<(Discovery, Instant)>>,
  jwks: RwLock<Option<(JwkSet, Instant)>>,
}

pub fn pkce_challenge(verifier: &str) -> String {
  b64url(&Sha256::digest(verifier.as_bytes()))
}

impl OidcClient {
  pub fn new(config: OidcConfig, http: reqwest::Client) -> Self {
    Self {
      config,
      http,
      discovery: RwLock::new(None),
      jwks: RwLock::new(None),
    }
  }

  pub async fn discovery(&self) -> anyhow::Result<Discovery> {
    if let Some((doc, at)) = self.discovery.read().await.as_ref()
      && at.elapsed() < CACHE_TTL
    {
      return Ok(doc.clone());
    }
    let url = format!("{}/.well-known/openid-configuration", self.config.issuer);
    let doc: Discovery = self
      .http
      .get(&url)
      .send()
      .await?
      .error_for_status()?
      .json()
      .await?;
    if doc.issuer.trim_end_matches('/') != self.config.issuer {
      anyhow::bail!(
        "the discovery document names issuer {} instead of {}",
        doc.issuer,
        self.config.issuer
      );
    }
    *self.discovery.write().await = Some((doc.clone(), Instant::now()));
    Ok(doc)
  }

  pub async fn authorization_url(
    &self,
    state: &str,
    nonce: &str,
    verifier: &str,
  ) -> anyhow::Result<String> {
    let doc = self.discovery().await?;
    let mut url = url::Url::parse(&doc.authorization_endpoint)?;
    url
      .query_pairs_mut()
      .append_pair("response_type", "code")
      .append_pair("client_id", &self.config.client_id)
      .append_pair("redirect_uri", &self.config.redirect_uri)
      .append_pair("scope", &self.config.scopes)
      .append_pair("state", state)
      .append_pair("nonce", nonce)
      .append_pair("code_challenge", &pkce_challenge(verifier))
      .append_pair("code_challenge_method", "S256");
    Ok(url.to_string())
  }

  async fn jwks(&self, uri: &str, refresh: bool) -> anyhow::Result<JwkSet> {
    if !refresh
      && let Some((set, at)) = self.jwks.read().await.as_ref()
      && at.elapsed() < CACHE_TTL
    {
      return Ok(set.clone());
    }
    let set: JwkSet = self
      .http
      .get(uri)
      .send()
      .await?
      .error_for_status()?
      .json()
      .await?;
    *self.jwks.write().await = Some((set.clone(), Instant::now()));
    Ok(set)
  }

  /// Trades the code for tokens and returns the verified ID token claims.
  pub async fn exchange(
    &self,
    code: &str,
    verifier: &str,
    expected_nonce: &str,
  ) -> anyhow::Result<IdClaims> {
    let doc = self.discovery().await?;
    let mut form = vec![
      ("grant_type", "authorization_code"),
      ("code", code),
      ("redirect_uri", self.config.redirect_uri.as_str()),
      ("code_verifier", verifier),
    ];
    let mut request = self.http.post(&doc.token_endpoint);
    match &self.config.client_secret {
      Some(secret) => request = request.basic_auth(&self.config.client_id, Some(secret)),
      None => form.push(("client_id", self.config.client_id.as_str())),
    }
    let response = request.form(&form).send().await?;
    if !response.status().is_success() {
      anyhow::bail!("the token endpoint answered {}", response.status());
    }
    let tokens: TokenResponse = response.json().await?;
    let id_token = tokens
      .id_token
      .ok_or_else(|| anyhow::anyhow!("the token response has no id_token"))?;

    let header = jsonwebtoken::decode_header(&id_token)?;
    if !matches!(
      header.alg,
      Algorithm::RS256
        | Algorithm::RS384
        | Algorithm::RS512
        | Algorithm::PS256
        | Algorithm::ES256
        | Algorithm::ES384
    ) {
      anyhow::bail!("unsupported ID token algorithm {:?}", header.alg);
    }
    let kid = header.kid.clone().unwrap_or_default();
    let mut set = self.jwks(&doc.jwks_uri, false).await?;
    if set.find(&kid).is_none() {
      set = self.jwks(&doc.jwks_uri, true).await?;
    }
    let jwk = match set.find(&kid) {
      Some(jwk) => jwk.clone(),
      None if kid.is_empty() && set.keys.len() == 1 => set.keys[0].clone(),
      None => anyhow::bail!("no signing key {kid} at the provider"),
    };
    let key = DecodingKey::from_jwk(&jwk)?;
    let mut validation = Validation::new(header.alg);
    validation.set_issuer(&[&doc.issuer]);
    validation.set_audience(&[&self.config.client_id]);
    validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    validation.leeway = 30;
    let claims = jsonwebtoken::decode::<IdClaims>(&id_token, &key, &validation)?.claims;
    if claims.nonce.as_deref() != Some(expected_nonce) {
      anyhow::bail!("the ID token nonce does not match");
    }
    Ok(claims)
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn pkce_s256_matches_rfc7636_example() {
    assert_eq!(
      super::pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
      "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
  }
}
