//! Scenarios: declarative JSON lists of steps, their validation, and the
//! built-in scenarios that check cookie and session behaviour against the
//! local test server.
//!
//! URLs and filled values may use placeholders that are resolved when a run
//! starts: `{{server}}` (the test server, `http://127.0.0.1:<port>`),
//! `{{server_alt}}` (the same server as `http://localhost:<port>`, a
//! different site), `{{test_user}}` and `{{test_password}}` (the test
//! server's account; the password is made fresh each time the app starts).

use super::allowlist::Allowlist;
use super::model::{Invalid, SameSite};
use serde::{Deserialize, Serialize};

pub const SERVER: &str = "{{server}}";
pub const SERVER_ALT: &str = "{{server_alt}}";
pub const TEST_USER: &str = "{{test_user}}";
pub const TEST_PASSWORD: &str = "{{test_password}}";

/// Cookies named with this prefix belong to the test server; a run removes
/// them from loopback hosts when it ends.
pub const TEST_COOKIE_PREFIX: &str = "jft_ct_";

pub const MAX_STEPS: usize = 100;
const MAX_NAME: usize = 100;
const MAX_DESCRIPTION: usize = 500;
const MAX_SELECTOR: usize = 500;
const MAX_VALUE: usize = 1000;
const MAX_URL: usize = 2048;
const MAX_WAIT_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpiryWindow {
  pub min_secs: i64,
  pub max_secs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
  Navigate {
    url: String,
  },
  Click {
    selector: String,
  },
  Fill {
    selector: String,
    value: String,
  },
  /// Waits for `selector` (up to `ms`, 10 s by default), or for `ms`.
  Wait {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selector: Option<String>,
  },
  ExpectCookie {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secure: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    http_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    same_site: Option<SameSite>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_in: Option<ExpiryWindow>,
    /// Whether the current page's script can read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    js_visible: Option<bool>,
  },
  ExpectNoCookie {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    domain: Option<String>,
  },
  ExpectElement {
    selector: String,
    #[serde(default = "yes")]
    present: bool,
  },
  /// Deletes the cookies the task may touch: those of allowed hosts, and the
  /// test server's own. `names` narrows it.
  ClearCookies {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    names: Vec<String>,
  },
  RestartBrowser,
  Logout {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selector: Option<String>,
  },
  /// `selector` is an element that shows only while signed in.
  AssertLoggedIn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    selector: String,
  },
  AssertLoggedOut {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    selector: String,
  },
  /// Opens `url` in another profile and checks it does not have `cookie`.
  /// Without `other_profile_id` a temporary empty profile is used, which is
  /// allowed for the test server only.
  CheckIsolation {
    url: String,
    cookie: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    other_profile_id: Option<String>,
  },
  /// Opens `url` and passes only when the allowlist refused a request.
  ExpectBlocked {
    url: String,
  },
}

fn yes() -> bool {
  true
}

impl Step {
  pub fn kind(&self) -> &'static str {
    match self {
      Step::Navigate { .. } => "navigate",
      Step::Click { .. } => "click",
      Step::Fill { .. } => "fill",
      Step::Wait { .. } => "wait",
      Step::ExpectCookie { .. } => "expect_cookie",
      Step::ExpectNoCookie { .. } => "expect_no_cookie",
      Step::ExpectElement { .. } => "expect_element",
      Step::ClearCookies { .. } => "clear_cookies",
      Step::RestartBrowser => "restart_browser",
      Step::Logout { .. } => "logout",
      Step::AssertLoggedIn { .. } => "assert_logged_in",
      Step::AssertLoggedOut { .. } => "assert_logged_out",
      Step::CheckIsolation { .. } => "check_isolation",
      Step::ExpectBlocked { .. } => "expect_blocked",
    }
  }

  /// What a report shows for the step. A filled-in value never appears, and
  /// a URL loses its query and fragment.
  pub fn label(&self) -> String {
    match self {
      Step::Navigate { url } | Step::ExpectBlocked { url } => safe_url(url),
      Step::Click { selector } | Step::Fill { selector, .. } => selector.clone(),
      Step::Wait { ms, selector } => match (selector, ms) {
        (Some(selector), _) => selector.clone(),
        (None, Some(ms)) => format!("{ms} ms"),
        (None, None) => String::new(),
      },
      Step::ExpectCookie { name, .. } | Step::ExpectNoCookie { name, .. } => name.clone(),
      Step::ExpectElement { selector, .. } => selector.clone(),
      Step::ClearCookies { names } => names.join(", "),
      Step::RestartBrowser => String::new(),
      Step::Logout { url, selector } => selector
        .clone()
        .or_else(|| url.as_deref().map(safe_url))
        .unwrap_or_default(),
      Step::AssertLoggedIn { selector, .. } | Step::AssertLoggedOut { selector, .. } => {
        selector.clone()
      }
      Step::CheckIsolation { cookie, .. } => cookie.clone(),
    }
  }

  /// URLs the step opens on the profile, which the allowlist must take.
  fn urls(&self) -> Vec<(&'static str, &str)> {
    match self {
      Step::Navigate { url } | Step::CheckIsolation { url, .. } => vec![("url", url)],
      Step::Logout { url: Some(url), .. }
      | Step::AssertLoggedIn { url: Some(url), .. }
      | Step::AssertLoggedOut { url: Some(url), .. } => vec![("url", url)],
      _ => Vec::new(),
    }
  }
}

/// A URL for display and logs: scheme, host, port and path, nothing after.
pub fn safe_url(raw: &str) -> String {
  let cut = raw.find(['?', '#']).unwrap_or(raw.len());
  let head = &raw[..cut];
  // Credentials in the authority are dropped too.
  match head.find("://") {
    Some(scheme_end) => {
      let rest = &head[scheme_end + 3..];
      let authority_end = rest.find('/').unwrap_or(rest.len());
      let authority = &rest[..authority_end];
      let host = authority.rsplit('@').next().unwrap_or(authority);
      format!(
        "{}://{}{}",
        &head[..scheme_end],
        host,
        &rest[authority_end..]
      )
    }
    None => head.to_string(),
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scenario {
  pub id: String,
  pub name: String,
  #[serde(default)]
  pub description: String,
  #[serde(default)]
  pub builtin: bool,
  pub steps: Vec<Step>,
  #[serde(default)]
  pub updated_at: u64,
}

/// A scenario as written in the editor: the id is absent for a new one.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioDraft {
  #[serde(default)]
  pub id: Option<String>,
  pub name: String,
  #[serde(default)]
  pub description: String,
  pub steps: Vec<Step>,
}

/// Parse editor JSON. A syntax or shape error names where it is.
pub fn parse_draft(json: &str) -> Result<ScenarioDraft, Invalid> {
  let mut deserializer = serde_json::Deserializer::from_str(json);
  serde_path_to_error::deserialize(&mut deserializer).map_err(|e| {
    let path = e.path().to_string();
    Invalid::new(
      if path == "." {
        "json".to_string()
      } else {
        path
      },
      "invalid_json",
    )
  })
}

/// Whether a cookie name is an RFC 6265 token.
pub fn valid_cookie_name(name: &str) -> bool {
  !name.is_empty()
    && name.len() <= 256
    && name.bytes().all(|b| {
      b.is_ascii_graphic()
        && !matches!(
          b,
          b'('
            | b')'
            | b'<'
            | b'>'
            | b'@'
            | b','
            | b';'
            | b':'
            | b'\\'
            | b'"'
            | b'/'
            | b'['
            | b']'
            | b'?'
            | b'='
            | b'{'
            | b'}'
        )
    })
}

/// The URL with placeholders put in, for validation only.
fn resolved_for_check(url: &str) -> String {
  url
    .replace(SERVER, "http://127.0.0.1:1")
    .replace(SERVER_ALT, "http://localhost:1")
}

fn check_url(field: &str, url: &str) -> Result<url::Url, Invalid> {
  if url.trim().is_empty() {
    return Err(Invalid::new(field, "empty"));
  }
  if url.len() > MAX_URL {
    return Err(Invalid::new(field, "too_long"));
  }
  let parsed =
    url::Url::parse(&resolved_for_check(url)).map_err(|_| Invalid::new(field, "invalid_url"))?;
  if !matches!(parsed.scheme(), "http" | "https") {
    return Err(Invalid::new(field, "scheme_not_allowed"));
  }
  if !parsed.username().is_empty() || parsed.password().is_some() {
    return Err(Invalid::new(field, "url_has_credentials"));
  }
  if parsed.host().is_none() {
    return Err(Invalid::new(field, "invalid_url"));
  }
  Ok(parsed)
}

fn check_text(field: &str, value: &str, max: usize) -> Result<(), Invalid> {
  if value.trim().is_empty() {
    Err(Invalid::new(field, "empty"))
  } else if value.chars().count() > max {
    Err(Invalid::new(field, "too_long"))
  } else {
    Ok(())
  }
}

fn check_cookie(field: &str, name: &str) -> Result<(), Invalid> {
  if valid_cookie_name(name) {
    Ok(())
  } else {
    Err(Invalid::new(field, "invalid_cookie_name"))
  }
}

fn uses_test_server(url: &str) -> bool {
  url.starts_with(SERVER) || url.starts_with(SERVER_ALT)
}

/// Check a scenario's shape: names, selectors, URLs, cookie names, limits.
pub fn validate(name: &str, description: &str, steps: &[Step]) -> Result<(), Invalid> {
  check_text("name", name, MAX_NAME)?;
  if description.chars().count() > MAX_DESCRIPTION {
    return Err(Invalid::new("description", "too_long"));
  }
  if steps.is_empty() {
    return Err(Invalid::new("steps", "empty"));
  }
  if steps.len() > MAX_STEPS {
    return Err(Invalid::new("steps", "too_many"));
  }
  for (index, step) in steps.iter().enumerate() {
    let at = |field: &str| format!("steps[{index}].{field}");
    match step {
      Step::Navigate { url } | Step::ExpectBlocked { url } => {
        check_url(&at("url"), url)?;
      }
      Step::Click { selector } | Step::ExpectElement { selector, .. } => {
        check_text(&at("selector"), selector, MAX_SELECTOR)?;
      }
      Step::Fill { selector, value } => {
        check_text(&at("selector"), selector, MAX_SELECTOR)?;
        if value.chars().count() > MAX_VALUE {
          return Err(Invalid::new(at("value"), "too_long"));
        }
      }
      Step::Wait { ms, selector } => {
        if let Some(selector) = selector {
          check_text(&at("selector"), selector, MAX_SELECTOR)?;
        }
        match ms {
          Some(0) => return Err(Invalid::new(at("ms"), "out_of_range")),
          Some(ms) if *ms > MAX_WAIT_MS => return Err(Invalid::new(at("ms"), "out_of_range")),
          None if selector.is_none() => return Err(Invalid::new(at("ms"), "empty")),
          _ => {}
        }
      }
      Step::ExpectCookie {
        name,
        path,
        domain,
        expires_in,
        ..
      } => {
        check_cookie(&at("name"), name)?;
        if let Some(path) = path {
          if !path.starts_with('/') {
            return Err(Invalid::new(at("path"), "invalid_path"));
          }
        }
        if let Some(domain) = domain {
          check_text(&at("domain"), domain, 253)?;
        }
        if let Some(window) = expires_in {
          if window.min_secs > window.max_secs {
            return Err(Invalid::new(at("expires_in"), "out_of_range"));
          }
        }
      }
      Step::ExpectNoCookie { name, domain } => {
        check_cookie(&at("name"), name)?;
        if let Some(domain) = domain {
          check_text(&at("domain"), domain, 253)?;
        }
      }
      Step::ClearCookies { names } => {
        for (n, name) in names.iter().enumerate() {
          check_cookie(&at(&format!("names[{n}]")), name)?;
        }
      }
      Step::RestartBrowser => {}
      Step::Logout { url, selector } => {
        match (url, selector) {
          (None, None) => return Err(Invalid::new(at("selector"), "empty")),
          (Some(url), _) => {
            check_url(&at("url"), url)?;
          }
          _ => {}
        }
        if let Some(selector) = selector {
          check_text(&at("selector"), selector, MAX_SELECTOR)?;
        }
      }
      Step::AssertLoggedIn { url, selector } | Step::AssertLoggedOut { url, selector } => {
        if let Some(url) = url {
          check_url(&at("url"), url)?;
        }
        check_text(&at("selector"), selector, MAX_SELECTOR)?;
      }
      Step::CheckIsolation {
        url,
        cookie,
        other_profile_id,
      } => {
        check_url(&at("url"), url)?;
        check_cookie(&at("cookie"), cookie)?;
        match other_profile_id {
          Some(id) if uuid::Uuid::parse_str(id).is_err() => {
            return Err(Invalid::new(at("other_profile_id"), "invalid_profile"))
          }
          None if !uses_test_server(url) => {
            return Err(Invalid::new(
              at("other_profile_id"),
              "isolation_needs_profile",
            ))
          }
          _ => {}
        }
      }
    }
  }
  Ok(())
}

/// Every URL a scenario opens must be on the task's allowlist (the test
/// server always is). `expect_blocked` URLs are exempt: they exist to show
/// the list refusing something.
pub fn check_against_allowlist(steps: &[Step], allowlist: &Allowlist) -> Result<(), Invalid> {
  for (index, step) in steps.iter().enumerate() {
    for (field, url) in step.urls() {
      if uses_test_server(url) {
        continue;
      }
      let Ok(parsed) = url::Url::parse(url) else {
        continue;
      };
      let host = parsed.host_str().unwrap_or_default();
      if !allowlist.allows_host(
        host.trim_start_matches('[').trim_end_matches(']'),
        parsed.port_or_known_default(),
      ) {
        return Err(Invalid::new(
          format!("steps[{index}].{field}"),
          "host_not_allowed",
        ));
      }
    }
  }
  Ok(())
}

/// The values placeholders stand for in one run.
#[derive(Debug, Clone)]
pub struct Placeholders {
  pub server: String,
  pub server_alt: String,
  pub test_user: String,
  pub test_password: String,
}

impl Placeholders {
  pub fn url(&self, raw: &str) -> String {
    raw
      .replace(SERVER_ALT, &self.server_alt)
      .replace(SERVER, &self.server)
  }

  pub fn value(&self, raw: &str) -> String {
    raw
      .replace(TEST_USER, &self.test_user)
      .replace(TEST_PASSWORD, &self.test_password)
  }
}

// ---- Built-in scenarios ----

pub const BUILTIN_PREFIX: &str = "builtin:";

fn nav(path: &str) -> Step {
  Step::Navigate {
    url: format!("{SERVER}{path}"),
  }
}

fn nav_alt(path: &str) -> Step {
  Step::Navigate {
    url: format!("{SERVER_ALT}{path}"),
  }
}

fn set_cookie(query: &str) -> Step {
  nav(&format!("/cookies/set?{query}"))
}

fn cookie(name: &str) -> Step {
  Step::ExpectCookie {
    name: name.into(),
    domain: None,
    path: None,
    secure: None,
    http_only: None,
    same_site: None,
    session: None,
    host_only: None,
    expires_in: None,
    js_visible: None,
  }
}

/// `cookie(name)` with some expectations filled in.
fn cookie_with(name: &str, edit: impl FnOnce(&mut CookieFields)) -> Step {
  let mut fields = CookieFields::default();
  edit(&mut fields);
  Step::ExpectCookie {
    name: name.into(),
    domain: fields.domain,
    path: fields.path,
    secure: fields.secure,
    http_only: fields.http_only,
    same_site: fields.same_site,
    session: fields.session,
    host_only: fields.host_only,
    expires_in: fields.expires_in,
    js_visible: fields.js_visible,
  }
}

#[derive(Default)]
struct CookieFields {
  domain: Option<String>,
  path: Option<String>,
  secure: Option<bool>,
  http_only: Option<bool>,
  same_site: Option<SameSite>,
  session: Option<bool>,
  host_only: Option<bool>,
  expires_in: Option<ExpiryWindow>,
  js_visible: Option<bool>,
}

fn no_cookie(name: &str) -> Step {
  Step::ExpectNoCookie {
    name: name.into(),
    domain: None,
  }
}

fn element(selector: &str, present: bool) -> Step {
  Step::ExpectElement {
    selector: selector.into(),
    present,
  }
}

fn received(name: &str, present: bool) -> Step {
  element(&format!("[data-cookie-name='{name}']"), present)
}

fn window(min_secs: i64, max_secs: i64) -> Option<ExpiryWindow> {
  Some(ExpiryWindow { min_secs, max_secs })
}

fn login() -> Vec<Step> {
  vec![
    nav("/login"),
    Step::Fill {
      selector: "#username".into(),
      value: TEST_USER.into(),
    },
    Step::Fill {
      selector: "#password".into(),
      value: TEST_PASSWORD.into(),
    },
    Step::Click {
      selector: "#login-submit".into(),
    },
    Step::AssertLoggedIn {
      url: Some(format!("{SERVER}/account")),
      selector: "[data-auth='in']".into(),
    },
  ]
}

fn builtin(id: &str, name: &str, description: &str, steps: Vec<Step>) -> Scenario {
  Scenario {
    id: format!("{BUILTIN_PREFIX}{id}"),
    name: name.into(),
    description: description.into(),
    builtin: true,
    steps,
    updated_at: 0,
  }
}

/// The built-in scenarios. Their names and descriptions here are English
/// defaults; the UI shows `sessionTests.builtin.<id>.*`.
pub fn builtin_scenarios() -> Vec<Scenario> {
  vec![
    builtin(
      "cookie_creation",
      "Cookie creation",
      "Cookies with every attribute combination are stored with those attributes.",
      vec![
        nav("/cookies/matrix"),
        cookie_with("jft_ct_m_ma_s_h_strict", |c| {
          c.secure = Some(true);
          c.http_only = Some(true);
          c.same_site = Some(SameSite::Strict);
          c.session = Some(false);
          c.expires_in = window(3500, 3700);
          c.js_visible = Some(false);
        }),
        cookie_with("jft_ct_m_sess_n_n_lax", |c| {
          c.secure = Some(false);
          c.http_only = Some(false);
          c.same_site = Some(SameSite::Lax);
          c.session = Some(true);
          c.js_visible = Some(true);
        }),
        cookie_with("jft_ct_m_exp_n_h_unset", |c| {
          c.http_only = Some(true);
          c.same_site = Some(SameSite::Unspecified);
          c.session = Some(false);
          c.expires_in = window(3500, 3700);
        }),
        cookie_with("jft_ct_m_ma_s_n_none", |c| {
          c.secure = Some(true);
          c.same_site = Some(SameSite::None);
        }),
        no_cookie("jft_ct_m_ma_n_n_none"),
        nav("/echo"),
        received("jft_ct_m_sess_n_n_lax", true),
        received("jft_ct_m_ma_s_h_strict", true),
      ],
    ),
    builtin(
      "persistence_restart",
      "Persistence after restart",
      "A persistent cookie survives a browser restart; a session cookie does not.",
      vec![
        set_cookie("name=jft_ct_persist&max_age=86400"),
        set_cookie("name=jft_ct_session_only"),
        cookie_with("jft_ct_persist", |c| c.session = Some(false)),
        cookie_with("jft_ct_session_only", |c| c.session = Some(true)),
        Step::RestartBrowser,
        cookie_with("jft_ct_persist", |c| {
          c.session = Some(false);
          c.expires_in = window(85_000, 86_500);
        }),
        no_cookie("jft_ct_session_only"),
        nav("/echo"),
        received("jft_ct_persist", true),
        received("jft_ct_session_only", false),
      ],
    ),
    builtin(
      "expiry",
      "Expiry",
      "Max-Age and Expires set the expiry; an expired cookie is gone.",
      vec![
        set_cookie("name=jft_ct_short&max_age=2"),
        cookie_with("jft_ct_short", |c| c.expires_in = window(0, 3)),
        set_cookie("name=jft_ct_future&expires=future"),
        cookie_with("jft_ct_future", |c| {
          c.session = Some(false);
          c.expires_in = window(3500, 3700);
        }),
        set_cookie("name=jft_ct_past&expires=past"),
        no_cookie("jft_ct_past"),
        Step::Wait {
          ms: Some(3000),
          selector: None,
        },
        no_cookie("jft_ct_short"),
        nav("/echo"),
        received("jft_ct_short", false),
        received("jft_ct_future", true),
      ],
    ),
    builtin(
      "secure",
      "Secure",
      "A Secure cookie is stored as Secure; loopback counts as a secure context.",
      vec![
        set_cookie("name=jft_ct_secure&secure=1&max_age=600"),
        set_cookie("name=jft_ct_plain&max_age=600"),
        cookie_with("jft_ct_secure", |c| c.secure = Some(true)),
        cookie_with("jft_ct_plain", |c| c.secure = Some(false)),
        nav("/echo"),
        received("jft_ct_secure", true),
        received("jft_ct_plain", true),
      ],
    ),
    builtin(
      "http_only",
      "HttpOnly",
      "An HttpOnly cookie is sent to the server but hidden from page scripts.",
      vec![
        set_cookie("name=jft_ct_httponly&httponly=1&max_age=600"),
        set_cookie("name=jft_ct_script&max_age=600"),
        cookie_with("jft_ct_httponly", |c| {
          c.http_only = Some(true);
          c.js_visible = Some(false);
        }),
        cookie_with("jft_ct_script", |c| {
          c.http_only = Some(false);
          c.js_visible = Some(true);
        }),
        nav("/echo"),
        received("jft_ct_httponly", true),
      ],
    ),
    builtin(
      "same_site",
      "SameSite",
      "Strict, Lax and None cookies are sent or withheld on cross-site requests.",
      vec![
        nav("/cookies/samesite"),
        cookie_with("jft_ct_ss_strict", |c| c.same_site = Some(SameSite::Strict)),
        cookie_with("jft_ct_ss_lax", |c| c.same_site = Some(SameSite::Lax)),
        cookie_with("jft_ct_ss_none", |c| {
          c.same_site = Some(SameSite::None);
          c.secure = Some(true);
        }),
        cookie_with("jft_ct_ss_default", |c| {
          c.same_site = Some(SameSite::Unspecified)
        }),
        nav_alt("/cross/fetch"),
        Step::Wait {
          ms: Some(10_000),
          selector: Some("#fetch-done[data-ok='1']".into()),
        },
        received("jft_ct_ss_strict", false),
        received("jft_ct_ss_lax", false),
        received("jft_ct_ss_default", false),
        nav_alt("/cross/link"),
        Step::Click {
          selector: "#cross-link".into(),
        },
        element("#echo", true),
        received("jft_ct_ss_strict", false),
        received("jft_ct_ss_lax", true),
        received("jft_ct_ss_none", true),
        received("jft_ct_ss_default", true),
        nav("/echo"),
        received("jft_ct_ss_strict", true),
      ],
    ),
    builtin(
      "domain",
      "Domain",
      "A host-only cookie stays on its host; a foreign Domain attribute is refused.",
      vec![
        set_cookie("name=jft_ct_dom_host&max_age=600"),
        cookie_with("jft_ct_dom_host", |c| {
          c.domain = Some("127.0.0.1".into());
          c.host_only = Some(true);
        }),
        set_cookie("name=jft_ct_dom_foreign&domain=example.org&max_age=600"),
        no_cookie("jft_ct_dom_foreign"),
        nav_alt("/echo"),
        received("jft_ct_dom_host", false),
        nav_alt("/cookies/set?name=jft_ct_dom_alt&max_age=600"),
        cookie_with("jft_ct_dom_alt", |c| c.domain = Some("localhost".into())),
        nav("/echo"),
        received("jft_ct_dom_alt", false),
        received("jft_ct_dom_host", true),
      ],
    ),
    builtin(
      "path",
      "Path",
      "A cookie with a Path is sent under that path only.",
      vec![
        set_cookie("name=jft_ct_path&path=/scoped&max_age=600"),
        cookie_with("jft_ct_path", |c| c.path = Some("/scoped".into())),
        nav("/scoped/echo"),
        received("jft_ct_path", true),
        nav("/echo"),
        received("jft_ct_path", false),
      ],
    ),
    builtin(
      "consent",
      "Consent banner",
      "No analytics cookie before consent or after a refusal; one after accepting.",
      vec![
        nav("/consent"),
        element("#consent-banner", true),
        no_cookie("jft_ct_analytics"),
        Step::Click {
          selector: "#consent-reject".into(),
        },
        cookie("jft_ct_consent"),
        no_cookie("jft_ct_analytics"),
        element("#consent-banner", false),
        Step::ClearCookies {
          names: vec!["jft_ct_consent".into()],
        },
        nav("/consent"),
        element("#consent-banner", true),
        Step::Click {
          selector: "#consent-accept".into(),
        },
        cookie("jft_ct_consent"),
        cookie("jft_ct_analytics"),
        element("#consent-banner", false),
      ],
    ),
    builtin(
      "clear_cookies",
      "Clearing cookies",
      "Clearing removes the cookies from the jar and from requests.",
      vec![
        set_cookie("name=jft_ct_clear_a&max_age=600"),
        set_cookie("name=jft_ct_clear_b"),
        cookie("jft_ct_clear_a"),
        cookie("jft_ct_clear_b"),
        Step::ClearCookies { names: Vec::new() },
        no_cookie("jft_ct_clear_a"),
        no_cookie("jft_ct_clear_b"),
        nav("/echo"),
        received("jft_ct_clear_a", false),
        received("jft_ct_clear_b", false),
      ],
    ),
    builtin(
      "auth_persistence",
      "Test user sign-in persistence",
      "The test user's sign-in cookie is HttpOnly and survives a restart.",
      [
        login(),
        vec![
          cookie_with("jft_ct_auth", |c| {
            c.http_only = Some(true);
            c.same_site = Some(SameSite::Lax);
            c.session = Some(false);
            c.expires_in = window(3500, 3700);
            c.js_visible = Some(false);
          }),
          Step::RestartBrowser,
          Step::AssertLoggedIn {
            url: Some(format!("{SERVER}/account")),
            selector: "[data-auth='in']".into(),
          },
          Step::Logout {
            url: Some(format!("{SERVER}/logout")),
            selector: None,
          },
        ],
      ]
      .concat(),
    ),
    builtin(
      "session_end",
      "Session end",
      "Signing out ends the session and removes its cookie.",
      [
        login(),
        vec![
          Step::Logout {
            url: None,
            selector: Some("#logout".into()),
          },
          Step::AssertLoggedOut {
            url: Some(format!("{SERVER}/account")),
            selector: "[data-auth='in']".into(),
          },
          no_cookie("jft_ct_auth"),
          element("[data-auth='out']", true),
        ],
      ]
      .concat(),
    ),
    builtin(
      "isolation",
      "Cross-profile isolation",
      "A cookie set in this profile is not visible in another profile.",
      vec![
        set_cookie("name=jft_ct_isolated&max_age=600"),
        cookie("jft_ct_isolated"),
        Step::CheckIsolation {
          url: format!("{SERVER}/echo"),
          cookie: "jft_ct_isolated".into(),
          other_profile_id: None,
        },
      ],
    ),
    builtin(
      "allowlist_redirect",
      "Allowlist and redirects",
      "Redirects inside the allowlist work; requests and redirects outside it are blocked.",
      vec![
        nav("/redirect/in"),
        element("#echo", true),
        Step::ExpectBlocked {
          url: format!("{SERVER}/redirect/out"),
        },
        Step::ExpectBlocked {
          url: "http://cookie-bot-blocked.invalid/".into(),
        },
      ],
    ),
  ]
}

pub fn builtin_by_id(id: &str) -> Option<Scenario> {
  builtin_scenarios().into_iter().find(|s| s.id == id)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::session_tests::allowlist::Entry;

  #[test]
  fn every_builtin_scenario_is_valid_and_needs_no_allowlist() {
    let scenarios = builtin_scenarios();
    assert_eq!(scenarios.len(), 14);
    let empty = Allowlist::default();
    for scenario in &scenarios {
      validate(&scenario.name, &scenario.description, &scenario.steps)
        .unwrap_or_else(|e| panic!("{}: {e:?}", scenario.id));
      check_against_allowlist(&scenario.steps, &empty)
        .unwrap_or_else(|e| panic!("{}: {e:?}", scenario.id));
      assert!(scenario.id.starts_with(BUILTIN_PREFIX));
    }
    let mut ids: Vec<_> = scenarios.iter().map(|s| &s.id).collect();
    ids.dedup();
    assert_eq!(ids.len(), 14);
  }

  #[test]
  fn scenario_json_round_trips_and_names_the_bad_field() {
    let json = r##"{
      "name": "Login check",
      "steps": [
        { "type": "navigate", "url": "https://app.example.com/login?next=/" },
        { "type": "fill", "selector": "#user", "value": "{{test_user}}" },
        { "type": "expect_cookie", "name": "sid", "secure": true, "same_site": "lax",
          "expires_in": { "min_secs": 60, "max_secs": 7200 } },
        { "type": "restart_browser" },
        { "type": "expect_element", "selector": ".ok" }
      ]
    }"##;
    let draft = parse_draft(json).unwrap();
    assert_eq!(draft.steps.len(), 5);
    assert_eq!(
      draft.steps[4],
      Step::ExpectElement {
        selector: ".ok".into(),
        present: true
      }
    );
    validate(&draft.name, &draft.description, &draft.steps).unwrap();
    let again: Vec<Step> =
      serde_json::from_value(serde_json::to_value(&draft.steps).unwrap()).unwrap();
    assert_eq!(again, draft.steps);

    let unknown_step = r#"{"name":"x","steps":[{"type":"teleport"}]}"#;
    assert_eq!(
      parse_draft(unknown_step).unwrap_err().reason,
      "invalid_json"
    );
    let unknown_field = r#"{"name":"x","steps":[{"type":"click","selector":"a","force":true}]}"#;
    let error = parse_draft(unknown_field).unwrap_err();
    assert_eq!(error.reason, "invalid_json");
    assert!(error.field.starts_with("steps[0]"), "{error:?}");
    assert_eq!(parse_draft("{").unwrap_err().reason, "invalid_json");
    let bad_same_site =
      r#"{"name":"x","steps":[{"type":"expect_cookie","name":"a","same_site":"Sometimes"}]}"#;
    assert_eq!(
      parse_draft(bad_same_site).unwrap_err().reason,
      "invalid_json"
    );
  }

  fn invalid(steps: Vec<Step>) -> Invalid {
    validate("name", "", &steps).unwrap_err()
  }

  #[test]
  fn validation_refuses_what_a_run_could_not_do() {
    assert_eq!(
      validate(" ", "", &[Step::RestartBrowser])
        .unwrap_err()
        .field,
      "name"
    );
    assert_eq!(invalid(vec![]), Invalid::new("steps", "empty"));
    assert_eq!(
      invalid(vec![Step::RestartBrowser; MAX_STEPS + 1]),
      Invalid::new("steps", "too_many")
    );
    assert_eq!(
      invalid(vec![Step::Navigate {
        url: "ftp://example.com/".into()
      }]),
      Invalid::new("steps[0].url", "scheme_not_allowed")
    );
    assert_eq!(
      invalid(vec![Step::Navigate {
        url: "https://user:pw@example.com/".into()
      }]),
      Invalid::new("steps[0].url", "url_has_credentials")
    );
    assert_eq!(
      invalid(vec![Step::Navigate {
        url: "not a url".into()
      }]),
      Invalid::new("steps[0].url", "invalid_url")
    );
    assert_eq!(
      invalid(vec![
        Step::RestartBrowser,
        Step::Click {
          selector: "  ".into()
        }
      ]),
      Invalid::new("steps[1].selector", "empty")
    );
    assert_eq!(
      invalid(vec![Step::Wait {
        ms: Some(0),
        selector: None
      }]),
      Invalid::new("steps[0].ms", "out_of_range")
    );
    assert_eq!(
      invalid(vec![Step::Wait {
        ms: Some(MAX_WAIT_MS + 1),
        selector: None
      }]),
      Invalid::new("steps[0].ms", "out_of_range")
    );
    assert_eq!(
      invalid(vec![Step::Wait {
        ms: None,
        selector: None
      }]),
      Invalid::new("steps[0].ms", "empty")
    );
    assert_eq!(
      invalid(vec![no_cookie("bad name")]),
      Invalid::new("steps[0].name", "invalid_cookie_name")
    );
    assert_eq!(
      invalid(vec![cookie_with("ok", |c| c.expires_in = window(10, 5))]),
      Invalid::new("steps[0].expires_in", "out_of_range")
    );
    assert_eq!(
      invalid(vec![cookie_with("ok", |c| c.path = Some("scoped".into()))]),
      Invalid::new("steps[0].path", "invalid_path")
    );
    assert_eq!(
      invalid(vec![Step::Logout {
        url: None,
        selector: None
      }]),
      Invalid::new("steps[0].selector", "empty")
    );
    assert_eq!(
      invalid(vec![Step::CheckIsolation {
        url: "https://example.com/".into(),
        cookie: "sid".into(),
        other_profile_id: None
      }]),
      Invalid::new("steps[0].other_profile_id", "isolation_needs_profile")
    );
    assert_eq!(
      invalid(vec![Step::CheckIsolation {
        url: "https://example.com/".into(),
        cookie: "sid".into(),
        other_profile_id: Some("not-a-uuid".into())
      }]),
      Invalid::new("steps[0].other_profile_id", "invalid_profile")
    );
    assert_eq!(
      invalid(vec![Step::Fill {
        selector: "#a".into(),
        value: "x".repeat(MAX_VALUE + 1)
      }]),
      Invalid::new("steps[0].value", "too_long")
    );
    assert!(valid_cookie_name("__Host-sid"));
    assert!(!valid_cookie_name("a=b"));
    assert!(!valid_cookie_name(""));
    assert!(!valid_cookie_name("naïve"));
  }

  #[test]
  fn scenario_urls_must_be_on_the_allowlist() {
    let allowlist = Allowlist::new(vec![Entry::parse("*.example.com").unwrap()]);
    let steps = vec![
      nav("/echo"),
      Step::Navigate {
        url: "https://app.example.com/".into(),
      },
      Step::ExpectBlocked {
        url: "https://elsewhere.net/".into(),
      },
      Step::AssertLoggedIn {
        url: Some("https://example.com/account".into()),
        selector: ".me".into(),
      },
    ];
    assert_eq!(
      check_against_allowlist(&steps, &allowlist).unwrap_err(),
      Invalid::new("steps[3].url", "host_not_allowed")
    );
    assert!(check_against_allowlist(&steps[..3], &allowlist).is_ok());
  }

  #[test]
  fn labels_never_carry_filled_values_or_queries() {
    let fill = Step::Fill {
      selector: "#password".into(),
      value: "hunter2".into(),
    };
    assert_eq!(fill.label(), "#password");
    assert_eq!(
      Step::Navigate {
        url: "https://u:p@app.example.com:8443/cb?code=SECRET#frag".into()
      }
      .label(),
      "https://app.example.com:8443/cb"
    );
    assert_eq!(safe_url("{{server}}/echo?x=1"), "{{server}}/echo");
  }

  #[test]
  fn placeholders_resolve_per_run() {
    let p = Placeholders {
      server: "http://127.0.0.1:4100".into(),
      server_alt: "http://localhost:4100".into(),
      test_user: "tester".into(),
      test_password: "pw".into(),
    };
    assert_eq!(p.url("{{server}}/a"), "http://127.0.0.1:4100/a");
    assert_eq!(p.url("{{server_alt}}/a"), "http://localhost:4100/a");
    assert_eq!(p.value("{{test_user}}:{{test_password}}"), "tester:pw");
  }
}
