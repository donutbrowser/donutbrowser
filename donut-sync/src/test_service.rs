//! A sync service over a store in memory, for unit tests.

use std::sync::Arc;

use serde_json::Value;

use crate::auth::{Mode, TeamRole, UserContext};
use crate::jsval::Body;
use crate::s3::{Location, Presigner};
use crate::sigv4::Credentials;
use crate::store::Store;
use crate::sync::{SyncOptions, SyncService};

pub const PREFIX: &str = "users/owner/";

pub fn service(store: Arc<dyn Store>) -> Arc<SyncService> {
  let presigner = Presigner::new(
    Location::parse("http://s3.invalid:9000", "b", true).unwrap(),
    Credentials {
      access_key_id: "a".to_string(),
      secret_access_key: "s".to_string(),
    },
    "us-east-1".to_string(),
  );
  Arc::new(SyncService::new(
    store,
    SyncOptions {
      presigner,
      transfer: None,
      public_endpoint: "http://s3.invalid:9000".to_string(),
      public_endpoint_configured: false,
      cloud: true,
      backend: None,
    },
  ))
}

pub fn owner() -> UserContext {
  UserContext {
    mode: Mode::Cloud,
    prefix: PREFIX.to_string(),
    profile_limit: 0.0,
    sub: Some("owner".to_string()),
    team_role: None,
    group_ids: None,
    rules: None,
  }
}

pub fn member(role: TeamRole, groups: Option<&[&str]>) -> UserContext {
  UserContext {
    sub: Some("member".to_string()),
    team_role: Some(role),
    group_ids: groups.map(|ids| ids.iter().map(|id| id.to_string()).collect()),
    ..owner()
  }
}

pub fn body(value: Value) -> Body {
  Body(Some(value))
}

pub fn scoped(key: &str) -> String {
  format!("{PREFIX}{key}")
}
