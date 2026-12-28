//! How the extension asks a profile's worker for models.
//!
//! The request is plain HTTP to a random name under `.invalid`, which only
//! this device's extension knows. For any other name the worker does what it
//! always does, so a web page cannot find out that this exists. The request
//! names two languages and never carries page text.

use super::{models, Settings};
use http_body_util::Full;
use hyper::body::Bytes;
use hyper::{Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};

const DOMAIN: &str = ".invalid";
const NAME_LENGTH: usize = 48;

pub fn new_name() -> String {
  use rand::RngExt;
  let bytes: [u8; NAME_LENGTH / 2] = rand::rng().random();
  bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether `host` is the extension's name on this device.
pub fn is_channel(host: &str) -> bool {
  let Some(name) = host.strip_suffix(DOMAIN) else {
    return false;
  };
  if name.len() != NAME_LENGTH {
    return false;
  }
  let settings = Settings::load();
  settings.enabled && settings.channel == name
}

pub fn answer(uri: &Uri) -> Response<Full<Bytes>> {
  let query = uri.query().unwrap_or_default();
  let value = |name: &str| {
    url::form_urlencoded::parse(query.as_bytes())
      .find(|(key, _)| key == name)
      .map(|(_, value)| value.into_owned())
      .unwrap_or_default()
  };
  let need = models::need(&value("from"), &value("to"));
  let mut response = Response::new(Full::new(Bytes::from(
    serde_json::to_vec(&need).unwrap_or_default(),
  )));
  *response.status_mut() = StatusCode::OK;
  let headers = response.headers_mut();
  headers.insert(
    hyper::header::CONTENT_TYPE,
    hyper::header::HeaderValue::from_static("application/json"),
  );
  headers.insert(
    hyper::header::CACHE_CONTROL,
    hyper::header::HeaderValue::from_static("no-store"),
  );
  response
}

/// Serve one connection that the browser opened to the channel's name.
pub async fn serve<S>(stream: S)
where
  S: AsyncRead + AsyncWrite + Unpin,
{
  let service = hyper::service::service_fn(|request: Request<hyper::body::Incoming>| async move {
    Ok::<_, std::convert::Infallible>(answer(request.uri()))
  });
  let _ = hyper::server::conn::http1::Builder::new()
    .serve_connection(TokioIo::new(stream), service)
    .await;
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_the_exact_name_is_the_channel() {
    let root = tempfile::tempdir().unwrap();
    let _dir = crate::app_dirs::set_test_data_dir(root.path().to_path_buf());
    let name = super::super::change(|settings| settings.enabled = true)
      .unwrap()
      .channel;
    assert_eq!(name.len(), NAME_LENGTH);
    assert_ne!(name, new_name());
    assert!(is_channel(&format!("{name}.invalid")));
    for host in [
      name.clone(),
      format!("{name}.example"),
      format!("a.{name}.invalid"),
      format!("{}.invalid", new_name()),
      ".invalid".to_string(),
      "donut.invalid".to_string(),
    ] {
      assert!(!is_channel(&host), "{host}");
    }
    super::super::change(|settings| settings.enabled = false).unwrap();
    assert!(!is_channel(&format!("{name}.invalid")));
  }

  #[test]
  fn an_unset_channel_matches_nothing() {
    let root = tempfile::tempdir().unwrap();
    let _dir = crate::app_dirs::set_test_data_dir(root.path().to_path_buf());
    assert!(!is_channel(".invalid"));
  }
}
