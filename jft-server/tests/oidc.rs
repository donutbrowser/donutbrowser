//! OIDC sign-in against a local identity provider that behaves like Keycloak:
//! discovery, authorization with PKCE, the token endpoint with client secret
//! (HTTP Basic), RS256 ID tokens with a key id, and a JWKS document.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode as AxumStatus};
use axum::response::{IntoResponse, Redirect};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use base64::Engine;
use common::{PASSWORD, TestServer, error_code};
use jft_server::config::OidcConfig;
use jsonwebtoken::jwk::{Jwk, JwkSet};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sha2::Digest;

const IDP_KEY: &str = include_str!("fixtures/test-idp-private.pem");
const CLIENT_ID: &str = "jft-browser";
const CLIENT_SECRET: &str = "idp-client-secret";

/// (sub, email, email_verified)
type Identity = (String, String, bool);
/// code -> (PKCE challenge, nonce, identity)
type Codes = HashMap<String, (String, String, Identity)>;

#[derive(Clone, Default)]
struct Idp {
  issuer: Arc<Mutex<String>>,
  /// The identity the next sign-in authenticates as: (sub, email, email_verified).
  next_identity: Arc<Mutex<Identity>>,
  /// code -> (challenge, nonce, identity)
  codes: Arc<Mutex<Codes>>,
  /// Overrides the nonce in the next ID token (to test the check).
  forged_nonce: Arc<Mutex<Option<String>>>,
}

async fn discovery(State(idp): State<Idp>) -> Json<Value> {
  let issuer = idp.issuer.lock().unwrap().clone();
  Json(json!({
    "issuer": issuer,
    "authorization_endpoint": format!("{issuer}/protocol/openid-connect/auth"),
    "token_endpoint": format!("{issuer}/protocol/openid-connect/token"),
    "jwks_uri": format!("{issuer}/protocol/openid-connect/certs"),
  }))
}

async fn certs() -> Json<JwkSet> {
  let key = EncodingKey::from_rsa_pem(IDP_KEY.as_bytes()).unwrap();
  let mut jwk = Jwk::from_encoding_key(&key, Algorithm::RS256).unwrap();
  jwk.common.key_id = Some("kc-key-1".to_string());
  Json(JwkSet { keys: vec![jwk] })
}

async fn authorize(
  State(idp): State<Idp>,
  Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
  assert_eq!(params["response_type"], "code");
  assert_eq!(params["client_id"], CLIENT_ID);
  assert_eq!(params["code_challenge_method"], "S256");
  assert!(params["scope"].split(' ').any(|s| s == "openid"));
  let code = uuid::Uuid::new_v4().to_string();
  let identity = idp.next_identity.lock().unwrap().clone();
  idp.codes.lock().unwrap().insert(
    code.clone(),
    (
      params["code_challenge"].clone(),
      params["nonce"].clone(),
      identity,
    ),
  );
  Redirect::to(&format!(
    "{}?code={code}&state={}",
    params["redirect_uri"], params["state"]
  ))
}

async fn token(
  State(idp): State<Idp>,
  headers: HeaderMap,
  Form(form): Form<HashMap<String, String>>,
) -> impl IntoResponse {
  let expected = format!(
    "Basic {}",
    base64::engine::general_purpose::STANDARD.encode(format!("{CLIENT_ID}:{CLIENT_SECRET}"))
  );
  if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(expected.as_str()) {
    return (
      AxumStatus::UNAUTHORIZED,
      Json(json!({ "error": "invalid_client" })),
    )
      .into_response();
  }
  let Some((challenge, nonce, (sub, email, verified))) =
    idp.codes.lock().unwrap().remove(&form["code"])
  else {
    return (
      AxumStatus::BAD_REQUEST,
      Json(json!({ "error": "invalid_grant" })),
    )
      .into_response();
  };
  let computed = jft_server::util::b64url(&sha2::Sha256::digest(form["code_verifier"].as_bytes()));
  if computed != challenge {
    return (
      AxumStatus::BAD_REQUEST,
      Json(json!({ "error": "invalid_grant", "error_description": "PKCE" })),
    )
      .into_response();
  }
  let issuer = idp.issuer.lock().unwrap().clone();
  let nonce = idp.forged_nonce.lock().unwrap().take().unwrap_or(nonce);
  let now = jsonwebtoken::get_current_timestamp();
  let mut header = Header::new(Algorithm::RS256);
  header.kid = Some("kc-key-1".to_string());
  let id_token = jsonwebtoken::encode(
    &header,
    &json!({ "iss": issuer, "aud": CLIENT_ID, "sub": sub, "email": email, "email_verified": verified,
             "nonce": nonce, "iat": now, "exp": now + 300 }),
    &EncodingKey::from_rsa_pem(IDP_KEY.as_bytes()).unwrap(),
  )
  .unwrap();
  Json(json!({ "access_token": "opaque", "token_type": "Bearer", "id_token": id_token }))
    .into_response()
}

async fn start_idp() -> Idp {
  let idp = Idp::default();
  let router = Router::new()
    .route(
      "/realms/jft/.well-known/openid-configuration",
      get(discovery),
    )
    .route("/realms/jft/protocol/openid-connect/auth", get(authorize))
    .route("/realms/jft/protocol/openid-connect/token", post(token))
    .route("/realms/jft/protocol/openid-connect/certs", get(certs))
    .with_state(idp.clone());
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  *idp.issuer.lock().unwrap() = format!("http://{}/realms/jft", listener.local_addr().unwrap());
  tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
  idp
}

/// Walks the browser part of the flow: our login → IdP → our callback.
async fn sign_in(
  server: &TestServer,
  idp: &Idp,
  identity: (&str, &str, bool),
) -> (StatusCode, Value) {
  *idp.next_identity.lock().unwrap() = (identity.0.to_string(), identity.1.to_string(), identity.2);
  let browser = reqwest::Client::builder()
    .redirect(reqwest::redirect::Policy::none())
    .build()
    .unwrap();
  let start = browser
    .get(format!("{}/api/v1/auth/oidc/login", server.url))
    .send()
    .await
    .unwrap();
  assert_eq!(start.status(), StatusCode::SEE_OTHER);
  let to_idp = start.headers()["location"].to_str().unwrap().to_string();
  let at_idp = browser.get(&to_idp).send().await.unwrap();
  let back = at_idp.headers()["location"].to_str().unwrap().to_string();
  let callback = browser.get(&back).send().await.unwrap();
  let status = callback.status();
  (status, callback.json().await.unwrap())
}

#[tokio::test]
async fn oidc_authorization_code_with_pkce_signs_in_existing_accounts_only() {
  let idp = start_idp().await;
  let issuer = idp.issuer.lock().unwrap().clone();
  let server = TestServer::start_at(|config, url| {
    config.oidc = Some(OidcConfig {
      issuer: issuer.clone(),
      client_id: CLIENT_ID.to_string(),
      client_secret: Some(CLIENT_SECRET.to_string()),
      redirect_uri: format!("{url}/api/v1/auth/oidc/callback"),
      scopes: "openid email profile".to_string(),
      link_by_email: true,
    })
  })
  .await;

  let root = server.super_admin().await;
  let (org, owner) = server.org_with_owner(&root).await;
  let (_, created) = server
    .post(
      &format!("/api/v1/orgs/{org}/users"),
      &owner,
      json!({ "email": "sso.user@example.test", "role": "manager" }),
    )
    .await;
  let user_id = created["id"].as_str().unwrap().to_string();
  assert_eq!(created["has_password"], false);

  // JSON start for non-browser clients.
  let (status, started) = server
    .call(
      Method::GET,
      "/api/v1/auth/oidc/login?format=json",
      None,
      None,
    )
    .await;
  assert_eq!(status, StatusCode::OK);
  let url = started["authorization_url"].as_str().unwrap();
  assert!(url.starts_with(&format!("{issuer}/protocol/openid-connect/auth?")));
  assert!(url.contains("code_challenge_method=S256"));

  // An unverified email does not link an account.
  let (status, body) = sign_in(&server, &idp, ("kc-sub-1", "sso.user@example.test", false)).await;
  assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
  // A verified email links the existing account, and the subject sticks.
  let (status, tokens) = sign_in(&server, &idp, ("kc-sub-1", "SSO.User@example.test", true)).await;
  assert_eq!(status, StatusCode::OK, "{tokens}");
  let access = tokens["access_token"].as_str().unwrap();
  let (_, me) = server.get("/api/v1/auth/me", access).await;
  assert_eq!(me["id"], user_id);
  let (_, sessions) = server.get("/api/v1/auth/sessions", access).await;
  assert_eq!(sessions[0]["auth_method"], "oidc");
  let (status, _) = sign_in(&server, &idp, ("kc-sub-1", "changed@example.test", false)).await;
  assert_eq!(status, StatusCode::OK);

  // No account, no sign-up.
  let (status, body) = sign_in(&server, &idp, ("kc-sub-2", "stranger@example.test", true)).await;
  assert_eq!(status, StatusCode::FORBIDDEN);
  assert_eq!(error_code(&body), "forbidden");

  // A replayed or unknown state is refused.
  let (status, _) = server
    .call(
      Method::GET,
      "/api/v1/auth/oidc/callback?code=x&state=never-issued",
      None,
      None,
    )
    .await;
  assert_eq!(status, StatusCode::BAD_REQUEST);

  // An ID token with the wrong nonce is refused.
  *idp.forged_nonce.lock().unwrap() = Some("attacker-nonce".to_string());
  let (status, body) = sign_in(&server, &idp, ("kc-sub-1", "sso.user@example.test", true)).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  assert_eq!(error_code(&body), "oidc_failed");

  // A disabled account cannot sign in through OIDC either.
  server
    .patch(
      &format!("/api/v1/orgs/{org}/users/{user_id}"),
      &owner,
      json!({ "is_active": false }),
    )
    .await;
  let (status, _) = sign_in(&server, &idp, ("kc-sub-1", "sso.user@example.test", true)).await;
  assert_eq!(status, StatusCode::UNAUTHORIZED);
  let _ = PASSWORD;
}

#[tokio::test]
async fn oidc_is_off_unless_configured() {
  let server = TestServer::start().await;
  let (status, body) = server
    .call(Method::GET, "/api/v1/auth/oidc/login", None, None)
    .await;
  assert_eq!(status, StatusCode::NOT_FOUND);
  assert_eq!(error_code(&body), "not_found");
}
