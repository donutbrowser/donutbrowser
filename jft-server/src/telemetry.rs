//! Logs: JSON lines by default (one object per event), plain text with
//! `JFT_LOG_FORMAT=text`. The level comes from `JFT_LOG` or `RUST_LOG`
//! (default `info`).

use tracing_subscriber::EnvFilter;

pub fn init() {
  let filter = std::env::var("JFT_LOG")
    .ok()
    .or_else(|| std::env::var("RUST_LOG").ok())
    .unwrap_or_else(|| "info,sqlx=warn".to_string());
  let filter = EnvFilter::try_new(filter).unwrap_or_else(|_| EnvFilter::new("info"));
  let builder = tracing_subscriber::fmt()
    .with_env_filter(filter)
    .with_writer(std::io::stderr);
  let result = match std::env::var("JFT_LOG_FORMAT").as_deref() {
    Ok("text") => builder.try_init(),
    _ => builder
      .json()
      .flatten_event(true)
      .with_current_span(true)
      .with_span_list(false)
      .try_init(),
  };
  // A second init (tests) keeps the first subscriber.
  let _ = result;
}
