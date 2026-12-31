//! The routes of Donut cloud for orders. Everything in an order is sealed.

use crate::agent_tasks::chat_sync::CODES;
use crate::cloud_errors::BackendFailure;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

/// A browser that the person lets in.
#[derive(Debug, Clone, PartialEq)]
pub struct Browser {
  pub device_id: String,
  pub link_key: String,
  pub label: Option<String>,
}

/// An order that nobody took yet.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
  pub id: String,
  pub browser_id: String,
  pub data: String,
}

async fn call<T: DeserializeOwned>(
  method: Method,
  path: &str,
  body: Option<Value>,
) -> Result<T, BackendFailure> {
  let base = crate::cloud_auth::CLOUD_API_URL.trim_end_matches('/');
  crate::cloud_api::call(method, format!("{base}/api/agent{path}"), body, CODES).await
}

pub async fn waiting(computer_id: &str) -> Result<Vec<Waiting>, BackendFailure> {
  #[derive(Deserialize)]
  struct Answer {
    orders: Vec<Waiting>,
  }
  let path = format!("/orders?computerId={}", urlencoding::encode(computer_id));
  let answer: Answer = call(Method::GET, &path, None).await?;
  Ok(answer.orders)
}

/// Whether `claim` has the order now. It may ask again.
pub async fn take(order_id: &str, computer_id: &str, claim: &str) -> Result<bool, BackendFailure> {
  #[derive(Deserialize)]
  struct Answer {
    taken: bool,
  }
  let path = format!("/orders/{}/take", urlencoding::encode(order_id));
  let body = json!({ "computerId": computer_id, "claim": claim });
  let answer: Answer = call(Method::POST, &path, Some(body)).await?;
  Ok(answer.taken)
}
