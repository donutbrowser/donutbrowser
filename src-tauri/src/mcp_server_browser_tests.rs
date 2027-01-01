//! The locator and perception tools against a real Wayfern build, on a feed
//! built the way web-component sites build one: each card a custom element
//! with an open shadow root, its title link slotted in, a full-card link
//! under it, a sticky header and more cards loaded as the page scrolls.
//!
//! `DONUT_TEST_WAYFERN_DIR` names the build and `WAYFERN_TEST_TOKEN` an
//! entitled token; `DONUT_TEST_WAYFERN_VERSION` the version, when the
//! directory's name is not it.

use super::*;
use crate::browser::{create_browser, BrowserType};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const FEED: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Feed</title>
<style>
  body { margin: 0; font-family: sans-serif; }
  feed-header { display: block; position: sticky; top: 0; z-index: 5; background: #fff; height: 56px; border-bottom: 1px solid #ddd; }
  feed-header nav { display: flex; gap: 12px; align-items: center; height: 56px; padding: 0 16px; }
  .grid { display: flex; }
  side-nav { display: block; width: 200px; position: sticky; top: 57px; height: calc(100vh - 57px); }
  main { flex: 1; max-width: 700px; padding: 0 16px; }
  article { display: block; }
</style></head>
<body>
  <feed-header><nav>
    <a href="/" aria-label="Home">home</a>
    <search-box placeholder="Search"></search-box>
    <a id="login-button" href="/login">Log In</a>
  </nav></feed-header>
  <div class="grid">
    <side-nav><nav-link href="/popular">Popular</nav-link><nav-link href="/all">All</nav-link></side-nav>
    <main><div id="feed"></div><div id="more">Loading more</div></main>
  </div>
<script>
  customElements.define('feed-post', class extends HTMLElement {
    constructor() {
      super();
      this.attachShadow({ mode: 'open' }).innerHTML = `<style>
        :host { display: block; position: relative; padding: 8px 16px; }
        ::slotted([slot="full-post-link"]) { position: absolute; inset: 0; z-index: 0; }
        ::slotted([slot="title"]) { position: relative; z-index: 1; display: block; font-weight: 600; font-size: 18px; margin: 4px 0; }
        ::slotted([slot="text-body"]), .actions { position: relative; z-index: 1; }
      </style>
      <slot name="full-post-link"></slot>
      <div><slot name="credit-bar"></slot><slot name="title"></slot><slot name="text-body"></slot>
      <div class="actions"><button aria-label="Upvote">up</button><button>Share</button></div></div>`;
    }
  });
  customElements.define('screen-reader-text', class extends HTMLElement {
    constructor() {
      super();
      this.attachShadow({ mode: 'open' }).innerHTML = '<style>:host { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }</style><slot></slot>';
    }
  });
  customElements.define('search-box', class extends HTMLElement {
    constructor() {
      super();
      this.attachShadow({ mode: 'open' }).innerHTML = '<input type="search" name="q">';
    }
  });
  customElements.define('nav-link', class extends HTMLElement {
    constructor() {
      super();
      this.attachShadow({ mode: 'open' }).innerHTML = `<a style="display:block;padding:8px" href="${this.getAttribute('href')}"><slot></slot></a>`;
    }
  });
  let next = 0;
  const feed = document.getElementById('feed');
  const add = (n) => {
    for (let k = 0; k < n; k++) {
      const i = next++;
      const id = 't3_' + (1000 + i).toString(36);
      const title = 'Post ' + i + ': a thread' + (i % 3 === 0 ? ' with a longer title that wraps onto a second line of the card' : '');
      const href = '/post?id=' + id;
      const article = document.createElement('article');
      article.innerHTML = `<feed-post id="${id}">
        <a slot="full-post-link" href="${href}"><screen-reader-text>${title}</screen-reader-text></a>
        <span slot="credit-bar"><a href="/r/${i}/">r/${i}</a> ${i + 1} hr. ago</span>
        <a id="post-title-${id}" slot="title" href="${href}">
          ${title}
        </a>
        <div slot="text-body"><p>Body of post ${i}. Words to make the card tall enough to scroll past.</p><p>Second paragraph.</p></div>
      </feed-post>`;
      feed.appendChild(article);
    }
  };
  add(120);
  new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting)) add(10); }, { rootMargin: '800px' })
    .observe(document.getElementById('more'));
</script></body></html>"#;

const POST: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Thread</title></head>
<body><h1>Thread</h1><a href="/feed">Back</a></body></html>"#;

const PROFILE: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Profile</title></head>
<body><main>
  <h1>u/someone</h1>
  <profile-stats><span slot="label">Account Age</span> <span slot="age">15 y</span></profile-stats>
  <p>After the stats.</p>
</main>
<script>
  customElements.define('profile-stats', class extends HTMLElement {
    constructor() {
      super();
      this.attachShadow({ mode: 'open' }).innerHTML = '<div><slot name="label"></slot> <slot name="age"></slot></div><div>Cake day <time datetime="2010-03-03">Mar 3, 2010</time></div>';
    }
  });
</script></body></html>"#;

/// A sign-up form that mirrors what is typed in the `value` attribute, as many
/// frameworks do, with one password shown as plain text.
const FORM: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Sign up</title></head>
<body><form>
  <label>Email <input name="email" type="email"></label>
  <label>Password <input name="password" type="password" autocomplete="new-password"></label>
  <label>Again <input name="confirm_password" type="text"></label>
  <label>Code <input name="otp" type="text" autocomplete="one-time-code"></label>
  <button type="submit">Sign up</button>
</form>
<script>
  for (const input of document.querySelectorAll('input')) {
    input.addEventListener('input', () => input.setAttribute('value', input.value));
  }
</script></body></html>"#;

/// A slide-to-fit check that refuses what no hand does, a range input, and a
/// card that moves by the page's own drag and drop.
const SLIDERS: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Sliders</title>
<style>
  body { margin: 40px; font-family: sans-serif; }
  #track { position: relative; width: 340px; height: 44px; background: #eee; }
  #handle { position: absolute; left: 0; top: 2px; width: 40px; height: 40px; background: #36c; touch-action: none; }
  #volume { display: block; width: 300px; margin: 40px 0; }
  #card, #zone { width: 120px; height: 60px; background: #fc6; }
  #zone { margin: 60px 0 0 260px; width: 200px; height: 120px; background: #cfc; }
</style></head>
<body>
  <div id="track"><div id="handle" role="slider" aria-label="Slide to fit" tabindex="0"></div></div>
  <input id="volume" type="range" min="0" max="100" value="0">
  <div id="card" draggable="true">Card</div>
  <div id="zone">Zone</div>
<script>
  const GAP = 187;
  window.verdict = null;
  const handle = document.getElementById('handle');
  let start = null, moves = [];
  handle.addEventListener('pointerdown', (e) => { start = e.clientX; moves = [{ t: performance.now(), x: e.clientX, y: e.clientY }]; handle.setPointerCapture(e.pointerId); });
  handle.addEventListener('pointermove', (e) => { if (start === null) return; moves.push({ t: performance.now(), x: e.clientX, y: e.clientY }); handle.style.left = (e.clientX - start) + 'px'; });
  handle.addEventListener('pointerup', (e) => {
    const at = e.clientX - start, last = moves[moves.length - 1];
    const steps = moves.slice(1).map((m, i) => m.x - moves[i].x);
    window.verdict = {
      off: Math.abs(at - GAP), moves: moves.length, trusted: e.isTrusted,
      ms: performance.now() - moves[0].t, rest: performance.now() - last.t,
      paces: new Set(steps.map((d) => Math.round(d * 10))).size,
      sideways: new Set(moves.map((m) => Math.round(m.y * 10))).size,
    };
    start = null;
  });
  const zone = document.getElementById('zone');
  document.getElementById('card').addEventListener('dragstart', (e) => e.dataTransfer.setData('text/plain', 'card 7'));
  zone.addEventListener('dragover', (e) => e.preventDefault());
  zone.addEventListener('drop', (e) => { e.preventDefault(); zone.textContent = 'Got ' + e.dataTransfer.getData('text/plain'); });
</script></body></html>"#;

/// Links and a script that open tabs, and a field that leads away from the
/// page when it takes the focus.
const LINKS: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Links</title></head>
<body>
  <a id="blank" href="/post?id=blank" target="_blank" rel="noopener">New tab</a>
  <button id="script" onclick="window.open('/post?id=script')">Script</button>
  <button id="plain">Plain</button>
  <input id="secret" type="password">
</body></html>"#;

/// A long page with a mark in two corners of the window, and one on the page.
const TALL: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Tall</title>
<style>
  html { scrollbar-width: none; }
  body { margin: 0; height: 6000px; background: #fff; }
  div { position: fixed; width: 60px; height: 60px; }
  #first { left: 0; top: 0; background: #f00; }
  #last { right: 0; bottom: 0; background: #00f; }
  #page { position: absolute; left: 200px; top: 1700px; background: #0a0; }
</style></head>
<body><div id="first"></div><div id="last"></div><div id="page"></div></body></html>"#;

/// Its own rules let it connect to nobody.
const STRICT: &str = r#"<!doctype html><title>Strict</title>
<meta http-equiv="Content-Security-Policy" content="default-src 'none'">"#;

/// A payment page: card fields of its own, and frames of its own site and of
/// another one, with and without a card.
const PAY: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Pay</title>
<style>
  body { margin: 0; background: #fff; }
  input, p, iframe { position: absolute; margin: 0; border: 0; padding: 0; box-sizing: border-box; }
  input, p { left: 20px; width: 300px; height: 40px; background: #0f0; }
  iframe { width: 300px; height: 180px; }
</style></head>
<body>
  <input id="cardNumber" autocomplete="billing cc-number" style="top: 20px" value="4242 4242 4242 4242">
  <input id="cardCvc" style="top: 80px" value="123">
  <input name="cardExpiry" style="top: 140px">
  <input name="city" style="top: 200px" value="Lisbon">
  <p style="top: 260px">5555555555554444</p>
  <p style="top: 320px">Order 100482913777</p>
  <iframe data-host="localhost" data-path="/card-frame" style="left: 500px; top: 20px"></iframe>
  <iframe data-host="localhost" data-path="/plain-frame" style="left: 500px; top: 220px"></iframe>
  <iframe data-host="127.0.0.1" data-path="/card-frame" style="left: 500px; top: 420px"></iframe>
  <iframe data-host="localhost" data-path="/nest-frame" style="left: 20px; top: 420px"></iframe>
  <iframe class="written" style="left: 820px; top: 20px"></iframe>
<script>
  document.querySelector('.written').srcdoc = '<body style="margin: 0; background: #00f"><input name=cvc value=123>';
  for (const frame of document.querySelectorAll('iframe[data-host]'))
    frame.src = `http://${frame.dataset.host}:${location.port}${frame.dataset.path}`;
</script></body></html>"#;

const CARD_FRAME: &str = r#"<!doctype html><title>Card</title>
<body style="margin: 0; background: #00f"><input name="cc-csc" value="123"></body>"#;

const PLAIN_FRAME: &str = r#"<!doctype html><title>Plain</title>
<body style="margin: 0; background: #00f"><input name="coupon"><p>Free returns</p></body>"#;

/// Its own page shows nothing private, the frame in it does.
const NEST_FRAME: &str = r#"<!doctype html><title>Nest</title>
<body style="margin: 0; background: #00f"><iframe style="width: 200px; height: 60px"></iframe>
<script>document.querySelector('iframe').src = `http://127.0.0.1:${location.port}/card-frame`;</script></body>"#;

/// Serve the fixture pages on a loopback port.
async fn serve_fixture() -> u16 {
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let port = listener.local_addr().unwrap().port();
  tokio::spawn(async move {
    while let Ok((mut stream, _)) = listener.accept().await {
      tokio::spawn(async move {
        let mut request = Vec::new();
        let mut buffer = [0u8; 2048];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
          match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(n) => request.extend_from_slice(&buffer[..n]),
          }
        }
        let head = String::from_utf8_lossy(&request);
        let path = head.split_whitespace().nth(1).unwrap_or("/");
        let (status, body) = if path.starts_with("/feed") {
          ("200 OK", FEED)
        } else if path.starts_with("/post") {
          ("200 OK", POST)
        } else if path.starts_with("/profile") {
          ("200 OK", PROFILE)
        } else if path.starts_with("/form") {
          ("200 OK", FORM)
        } else if path.starts_with("/sliders") {
          ("200 OK", SLIDERS)
        } else if path.starts_with("/tall") {
          ("200 OK", TALL)
        } else if path.starts_with("/links") {
          ("200 OK", LINKS)
        } else if path.starts_with("/strict") {
          ("200 OK", STRICT)
        } else if path.starts_with("/pay") {
          ("200 OK", PAY)
        } else if path.starts_with("/card-frame") {
          ("200 OK", CARD_FRAME)
        } else if path.starts_with("/plain-frame") {
          ("200 OK", PLAIN_FRAME)
        } else if path.starts_with("/nest-frame") {
          ("200 OK", NEST_FRAME)
        } else {
          ("404 Not Found", "<!doctype html><title>404</title>")
        };
        let reply = format!(
          "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
          body.len()
        );
        let _ = stream.write_all(reply.as_bytes()).await;
      });
    }
  });
  port
}

fn wayfern_dir() -> PathBuf {
  std::env::var("DONUT_TEST_WAYFERN_DIR")
    .ok()
    .filter(|dir| !dir.trim().is_empty())
    .map(PathBuf::from)
    .expect("DONUT_TEST_WAYFERN_DIR is required")
}

/// `DONUT_TEST_WAYFERN_VERSION`, or the directory's name, which is the
/// version in Donut's own binaries layout.
fn wayfern_version(dir: &Path) -> String {
  std::env::var("DONUT_TEST_WAYFERN_VERSION")
    .ok()
    .filter(|version| !version.trim().is_empty())
    .or_else(|| {
      dir
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| name.split('.').count() == 4)
        .map(str::to_string)
    })
    .expect("DONUT_TEST_WAYFERN_VERSION, or a directory named for the version")
}

/// A headless Wayfern with the test token, and its first page.
struct LiveBrowser {
  child: tokio::process::Child,
  user_data_dir: tempfile::TempDir,
  target: CdpTarget,
}

impl LiveBrowser {
  async fn start(dir: &Path) -> Self {
    Self::start_at_zoom(dir, 1.0).await
  }

  /// With every page at `zoom`, as a person sets it in the browser.
  async fn start_at_zoom(dir: &Path, zoom: f64) -> Self {
    let token = std::env::var("WAYFERN_TEST_TOKEN")
      .ok()
      .filter(|token| !token.is_empty())
      .expect("WAYFERN_TEST_TOKEN is required");
    let exe = create_browser(BrowserType::Wayfern)
      .get_executable_path(dir)
      .expect("DONUT_TEST_WAYFERN_DIR holds a Wayfern build");
    let user_data_dir = tempfile::tempdir().unwrap();
    let defaults = user_data_dir.path().join("Default");
    std::fs::create_dir_all(&defaults).unwrap();
    std::fs::write(
      defaults.join("Preferences"),
      json!({ "partition": { "default_zoom_level": { "x": zoom.ln() / 1.2_f64.ln() } } })
        .to_string(),
    )
    .unwrap();
    let mut command = tokio::process::Command::new(exe);
    command
      .arg("--headless=new")
      .arg("--remote-debugging-port=0")
      .arg(format!(
        "--user-data-dir={}",
        user_data_dir.path().display()
      ))
      .arg("--window-size=1280,900")
      .arg("about:blank")
      .env("WAYFERN_TOKEN", token)
      .stdin(std::process::Stdio::null())
      .stdout(std::process::Stdio::null())
      .stderr(std::process::Stdio::null())
      .kill_on_drop(true);
    #[cfg(target_os = "linux")]
    command.arg("--no-sandbox");
    let child = command.spawn().expect("the browser starts");

    let port_file = user_data_dir.path().join("DevToolsActivePort");
    let mut port = None;
    for _ in 0..150 {
      if let Some(line) = std::fs::read_to_string(&port_file)
        .ok()
        .and_then(|text| text.lines().next().map(str::to_string))
      {
        port = line.trim().parse::<u16>().ok();
        if port.is_some() {
          break;
        }
      }
      tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let port = port.expect("the browser opens its debugging port");
    let mut ws_url = None;
    for _ in 0..50 {
      let listing: Vec<Value> =
        match reqwest::get(format!("http://127.0.0.1:{port}/json/list")).await {
          Ok(response) => response.json().await.unwrap_or_default(),
          Err(_) => Vec::new(),
        };
      ws_url = listing
        .iter()
        .find(|t| t["type"] == "page")
        .and_then(|t| t["webSocketDebuggerUrl"].as_str())
        .map(str::to_string);
      if ws_url.is_some() {
        break;
      }
      tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Self {
      child,
      user_data_dir,
      target: CdpTarget::Local {
        ws_url: ws_url.expect("the browser lists a page"),
      },
    }
  }

  async fn stop(mut self) {
    let _ = self.child.kill().await;
    let _ = self.user_data_dir.close();
  }

  async fn evaluate(&self, expression: &str) -> Value {
    let reply = crate::cdp_target::run_command(
      &self.target,
      "Runtime.evaluate",
      json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
    )
    .await
    .unwrap();
    reply["result"]["value"].clone()
  }

  async fn open(&self, url: &str) {
    let mut session = WayfernSession::open(&self.target).await.unwrap();
    session.call("Page.enable", json!({})).await.unwrap();
    let (_, loaded) = session
      .call_then_await_navigation(
        "Page.navigate",
        json!({ "url": url }),
        Duration::from_secs(20),
      )
      .await
      .unwrap();
    session.close().await;
    assert!(loaded, "{url} loads");
  }

  /// Open the feed and scroll far down it, as an agent reading it would.
  async fn scrolled_feed(&self, base: &str) -> f64 {
    self.open(&format!("{base}/feed")).await;
    self.evaluate("window.scrollTo(0, 6000)").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    self.evaluate("window.innerHeight").await.as_f64().unwrap()
  }

  /// A title link fully in view below the sticky header: its id and text.
  async fn title_in_view(&self) -> (String, String) {
    let found = self
      .evaluate(
        "(() => { for (const a of document.querySelectorAll('a[slot=title]')) { const r = a.getBoundingClientRect(); if (r.top > 120 && r.bottom < innerHeight - 40) return [a.id, a.textContent.trim()]; } return null; })()",
      )
      .await;
    (
      found[0].as_str().expect("a title in view").to_string(),
      found[1].as_str().unwrap().to_string(),
    )
  }
}

fn context(version: &str, target: &CdpTarget) -> AgentContext {
  AgentContext::new(
    BrowserProfile {
      id: uuid::Uuid::new_v4(),
      name: "browser test".to_string(),
      browser: "wayfern".to_string(),
      version: version.to_string(),
      ..Default::default()
    },
    target.clone(),
  )
}

fn click(locator: Value) -> AgentClickRequest {
  serde_json::from_value(json!({ "locator": locator })).unwrap()
}

/// Every node an answer reports in the viewport overlaps the window: the
/// bounds are viewport coordinates on both engines.
fn assert_viewport_bounds(page: &PerceptionPage, height: f64, what: &str) {
  for node in page.nodes.iter().filter(|n| n.in_viewport) {
    assert!(
      node.y < height && node.y + node.height > 0.0,
      "{what}: {} {:?} at y={} h={}",
      node.role,
      node.name,
      node.y,
      node.height
    );
  }
}

fn post_titles(page: &PerceptionPage) -> Vec<String> {
  page
    .nodes
    .iter()
    .filter(|n| n.role == "link" && n.in_viewport)
    .filter_map(|n| n.name.clone())
    .filter(|name| name.starts_with("Post "))
    .collect()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Wayfern build in DONUT_TEST_WAYFERN_DIR and WAYFERN_TEST_TOKEN"]
async fn the_agent_tools_read_and_click_a_feed_of_web_components() {
  let dir = wayfern_dir();
  let version = wayfern_version(&dir);
  assert!(crate::wayfern_manager::is_supported_version(&version));
  let base = format!("http://127.0.0.1:{}", serve_fixture().await);
  let browser = LiveBrowser::start(&dir).await;
  let native = context(&version, &browser.target);

  // Perception of the window after a scroll holds the cards on screen, with a
  // node ceiling too.
  let height = browser.scrolled_feed(&base).await;
  for (request, what) in [
    (json!({ "viewport_only": true }), "viewport"),
    (
      json!({ "viewport_only": true, "max_nodes": 200 }),
      "viewport, 200 nodes",
    ),
    (
      json!({ "viewport_only": true, "max_nodes": 20 }),
      "viewport, 20 nodes",
    ),
  ] {
    let request: PerceptionRequest = serde_json::from_value(request).unwrap();
    let page = agent_perceive(&native, &request).await.unwrap();
    let what = format!("{what} ({:?})", page.engine);
    if let Some(cap) = request.max_nodes {
      assert!(
        page.nodes.len() as u64 <= cap,
        "{what}: {}",
        page.nodes.len()
      );
    }
    assert_viewport_bounds(&page, height, &what);
    if request.max_nodes != Some(20) {
      assert!(
        !post_titles(&page).is_empty(),
        "{what}: no card in {:?}",
        page.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
      );
    }
  }

  // A title named only by its text matches the full-card link too; the title
  // inside the card is the one clicked, and it opens the thread.
  let (id, title) = browser.title_in_view().await;
  let resolved = agent_resolve_locator(
    &native,
    &serde_json::from_value(json!({ "locator": { "role": "link", "name": title } })).unwrap(),
  )
  .await
  .unwrap();
  assert!(
    resolved
      .matched
      .attributes
      .iter()
      .any(|a| a.name == "id" && a.value == id)
      || resolved
        .matched
        .attributes
        .iter()
        .any(|a| a.name == "slot" && a.value == "title"),
    "{:?}",
    resolved.matched
  );
  let thread = id.trim_start_matches("post-title-");
  let clicked = agent_click_locator(
    &native,
    &click(json!({ "role": "link", "name": title, "attributes": [{ "name": "slot", "value": "title" }] })),
  )
  .await
  .unwrap();
  assert!(clicked.navigated, "the title opens its thread");
  let href = browser.evaluate("location.href").await;
  assert!(
    href
      .as_str()
      .unwrap()
      .ends_with(&format!("/post?id={thread}")),
    "{href}"
  );

  // By the id the page gives the title.
  browser.scrolled_feed(&base).await;
  let (id, _) = browser.title_in_view().await;
  let clicked = agent_click_locator(
    &native,
    &click(json!({ "attributes": [{ "name": "id", "value": id }] })),
  )
  .await
  .unwrap();
  assert!(clicked.navigated, "the id opens its thread");
  let thread = id.trim_start_matches("post-title-");
  let href = browser.evaluate("location.href").await;
  assert!(
    href
      .as_str()
      .unwrap()
      .ends_with(&format!("/post?id={thread}")),
    "{href}"
  );

  // Page text reaches into shadow roots, where innerText does not.
  browser.open(&format!("{base}/profile")).await;
  let inner = browser.evaluate("document.body.innerText").await;
  assert!(!inner.as_str().unwrap().contains("Cake day"), "{inner}");
  let text = browser.evaluate(&rendered_text_js("document.body")).await;
  let text = text.as_str().unwrap();
  assert!(text.contains("Account Age 15 y"), "{text}");
  assert!(text.contains("Cake day Mar 3, 2010"), "{text}");
  assert!(text.contains("After the stats."), "{text}");

  browser.stop().await;
}

/// A server that drives `browser` as the profile it answers with.
fn pinned(version: &str, browser: &LiveBrowser) -> (McpServer, String) {
  let profile = context(version, &browser.target).profile;
  let id = profile.id.to_string();
  pinned_profiles::pin(profile, browser.target.clone());
  (McpServer::new(), id)
}

const CALLER: McpCaller<'static> = McpCaller {
  session: Some("browser-test"),
  credential: None,
  toolsets: None,
};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Wayfern build in DONUT_TEST_WAYFERN_DIR and WAYFERN_TEST_TOKEN"]
async fn no_page_tool_tells_what_a_password_field_holds() {
  let dir = wayfern_dir();
  let version = wayfern_version(&dir);
  let base = format!("http://127.0.0.1:{}", serve_fixture().await);
  let browser = LiveBrowser::start(&dir).await;
  let (server, id) = pinned(&version, &browser);
  browser.open(&format!("{base}/form")).await;
  browser
    .evaluate(
      r#"for (const [name, value] of [['email', 'someone@example.com'], ['password', 'S3cret&"typed"'], ['confirm_password', 'S3cret&"shown"'], ['otp', '482913']]) { const field = document.querySelector('[name=' + name + ']'); field.value = value; field.dispatchEvent(new Event('input')); }"#,
    )
    .await;

  let listing = server
    .handle_get_interactive_elements(CALLER, &json!({ "profile_id": id }))
    .await
    .unwrap()
    .to_string();
  assert!(listing.contains("[hidden]"), "{listing}");
  assert!(listing.contains("someone@example.com"), "{listing}");
  let mut answers = vec![("get_interactive_elements", listing)];
  for (what, arguments) in [
    ("html", json!({ "profile_id": id, "format": "html" })),
    (
      "html of a field",
      json!({ "profile_id": id, "format": "html", "selector": "[name=password]" }),
    ),
    ("text", json!({ "profile_id": id })),
  ] {
    let answer = server.handle_get_page_content(&arguments).await.unwrap();
    answers.push((what, answer.to_string()));
  }
  let perceived = server
    .handle_perceive_page(&json!({ "profile_id": id }))
    .await
    .unwrap();
  // It reads what the window shows, so only what shows as dots is kept back.
  assert!(!perceived.to_string().contains("typed"), "{perceived}");
  for name in ["password", "confirm_password", "otp"] {
    let locator = json!({ "attributes": [{ "name": "name", "value": name }] });
    let resolved = server
      .handle_resolve_locator(&json!({ "profile_id": id, "locator": locator }))
      .await
      .unwrap();
    answers.push(("resolve_locator", resolved.to_string()));
    let clicked = server
      .handle_click_locator(&json!({ "profile_id": id, "locator": locator }))
      .await
      .unwrap();
    answers.push(("click_locator", clicked.to_string()));
  }
  // Two passwords match this one, and the refusal lists both.
  let ambiguous = server
    .handle_resolve_locator(&json!({ "profile_id": id, "locator": { "role": "textField" } }))
    .await
    .unwrap_err();
  answers.push((
    "ambiguity",
    format!("{} {:?}", ambiguous.message, ambiguous.data),
  ));
  let told: Vec<_> = answers
    .iter()
    .filter(|(_, answer)| answer.contains("S3cret") || answer.contains("482913"))
    .collect();
  assert!(told.is_empty(), "{told:#?}");

  pinned_profiles::unpin(&id);
  browser.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Wayfern build in DONUT_TEST_WAYFERN_DIR and WAYFERN_TEST_TOKEN"]
async fn drag_moves_a_slider_a_range_and_a_card() {
  let dir = wayfern_dir();
  let version = wayfern_version(&dir);
  let base = format!("http://127.0.0.1:{}", serve_fixture().await);
  let browser = LiveBrowser::start(&dir).await;
  let (server, id) = pinned(&version, &browser);
  browser.open(&format!("{base}/sliders")).await;

  let dragged = server
    .handle_drag(
      CALLER,
      &json!({ "profile_id": id, "selector": "#handle", "by_x": 187 }),
    )
    .await
    .unwrap();
  assert_eq!(dragged["structuredContent"]["native"], false, "{dragged}");
  let verdict = browser.evaluate("window.verdict").await;
  let number = |key: &str| verdict[key].as_f64().unwrap_or(f64::NAN);
  assert!(number("off") <= 1.0, "{verdict}");
  assert_eq!(verdict["trusted"], true);
  assert!(number("moves") >= 12.0, "{verdict}");
  assert!(number("ms") >= 400.0, "{verdict}");
  assert!(number("rest") >= 100.0, "{verdict}");
  assert!(number("paces") >= 5.0, "{verdict}");
  assert!(number("sideways") >= 3.0, "{verdict}");

  // The range by points: its track is 300 CSS pixels wide, less the thumb.
  let ends = browser
    .evaluate("(() => { const r = document.getElementById('volume').getBoundingClientRect(); return [r.left, r.right, r.top + r.height / 2]; })()")
    .await;
  let end = |i: usize| ends[i].as_f64().unwrap();
  server
    .handle_drag(
      CALLER,
      &json!({
        "profile_id": id, "x": end(0) + 8.0, "y": end(2),
        "to_x": (end(0) + end(1)) / 2.0, "to_y": end(2),
      }),
    )
    .await
    .unwrap();
  let value = browser
    .evaluate("Number(document.getElementById('volume').value)")
    .await;
  assert!((48.0..=52.0).contains(&value.as_f64().unwrap()), "{value}");

  // The card, by the page's own drag and drop.
  let dropped = server
    .handle_drag(
      CALLER,
      &json!({ "profile_id": id, "selector": "#card", "to_selector": "#zone" }),
    )
    .await
    .unwrap();
  assert_eq!(dropped["structuredContent"]["native"], true, "{dropped}");
  let zone = browser
    .evaluate("document.getElementById('zone').textContent")
    .await;
  assert_eq!(zone, "Got card 7");
  // The button is up again, and an ordinary click still works.
  assert_eq!(browser.evaluate("window.verdict !== null").await, true);

  for (arguments, words) in [
    (json!({ "selector": "#handle" }), "one way"),
    (
      json!({ "selector": "#handle", "by_x": 10, "to_x": 5, "to_y": 5 }),
      "one way",
    ),
    (
      json!({ "selector": "#handle", "by_x": 5000 }),
      "outside the viewport",
    ),
  ] {
    let mut arguments = arguments;
    arguments["profile_id"] = json!(id);
    let refused = server.handle_drag(CALLER, &arguments).await.unwrap_err();
    assert!(refused.message.contains(words), "{}", refused.message);
  }

  pinned_profiles::unpin(&id);
  browser.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Wayfern build in DONUT_TEST_WAYFERN_DIR and WAYFERN_TEST_TOKEN"]
async fn a_screenshot_shows_the_window_at_any_zoom_and_scroll() {
  use base64::{engine::general_purpose, Engine as _};
  let dir = wayfern_dir();
  let version = wayfern_version(&dir);
  let base = format!("http://127.0.0.1:{}", serve_fixture().await);
  let base = &base;
  let version = &version;
  let dir = &dir;
  futures_util::future::join_all([1.0, 0.5, 0.8, 1.5].map(|zoom| async move {
    let browser = LiveBrowser::start_at_zoom(dir, zoom).await;
    let (server, id) = pinned(version, &browser);
    browser.open(&format!("{base}/tall")).await;
    browser.evaluate("window.scrollTo(0, 1500)").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let page = browser.evaluate("[innerWidth, innerHeight, scrollY]").await;
    let css = |i: usize| page[i].as_f64().unwrap();
    for (what, arguments, widest) in [
      (
        "default",
        json!({ "format": "png" }),
        default_image_width(css(0)),
      ),
      ("400", json!({ "format": "png", "max_width": 400 }), 400.0),
      (
        "redacted",
        json!({ "format": "png", "redact": true }),
        default_image_width(css(0)),
      ),
    ] {
      let mut arguments = arguments;
      arguments["profile_id"] = json!(id);
      let what = format!("zoom {zoom}, {what}, page {page}");
      let shot = server.handle_screenshot(&arguments).await.unwrap();
      let data = shot["content"][0]["data"].as_str().unwrap();
      let bytes = general_purpose::STANDARD.decode(data).unwrap();
      let image = image::load_from_memory(&bytes).unwrap().to_rgb8();
      let (width, height) = (f64::from(image.width()), f64::from(image.height()));
      // As wide as asked, or as the window when that is narrower.
      let full = css(0) * zoom;
      let expected = widest.min(full);
      assert!(width <= widest + 1.0, "{what}: {width}");
      assert!(width >= expected - 2.0, "{what}: {width} of {expected}");
      let ratio = width / css(0);
      assert!((height - css(1) * ratio).abs() <= 2.0, "{what}: {height}");
      let at = |x: f64, y: f64| image.get_pixel((x * ratio) as u32, (y * ratio) as u32).0;
      assert_eq!(at(20.0, 20.0), [255, 0, 0], "{what}: top left");
      assert_eq!(
        at(css(0) - 20.0, css(1) - 20.0),
        [0, 0, 255],
        "{what}: bottom right"
      );
      let top = 1700.0 - css(2);
      if top + 60.0 < css(1) {
        assert_eq!(at(230.0, top + 30.0), [0, 170, 0], "{what}: on the page");
        assert_eq!(at(230.0, top - 10.0), [255, 255, 255], "{what}: above it");
      }
    }
    pinned_profiles::unpin(&id);
    browser.stop().await;
  }))
  .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Wayfern build in DONUT_TEST_WAYFERN_DIR and WAYFERN_TEST_TOKEN"]
async fn a_click_names_the_tab_it_opened_and_stays_on_its_own() {
  let dir = wayfern_dir();
  let version = wayfern_version(&dir);
  let base = format!("http://127.0.0.1:{}", serve_fixture().await);
  let browser = LiveBrowser::start(&dir).await;
  let (server, id) = pinned(&version, &browser);
  browser.open(&format!("{base}/links")).await;

  let text = |answer: Value| answer["content"][0]["text"].as_str().unwrap().to_string();
  let plain = server
    .handle_click_element(&json!({ "profile_id": id, "selector": "#plain" }))
    .await
    .unwrap();
  assert!(!text(plain).contains("new tab"));
  let linked = server
    .handle_click_element(&json!({ "profile_id": id, "selector": "#blank" }))
    .await
    .unwrap();
  let linked = text(linked);
  assert!(
    linked.contains("opened a new tab: tab_id ") && linked.contains("/post?id=blank"),
    "{linked}"
  );
  let scripted = server
    .handle_click_locator(&json!({
      "profile_id": id, "locator": { "role": "button", "name": "Script" },
    }))
    .await
    .unwrap();
  let opened = scripted["structuredContent"]["opened_tabs"].clone();
  assert_eq!(opened.as_array().map(Vec::len), Some(1), "{scripted}");
  assert!(!linked.contains(opened[0]["tab_id"].as_str().unwrap()));
  assert!(opened[0]["url"]
    .as_str()
    .unwrap()
    .ends_with("/post?id=script"));
  let href = browser.evaluate("location.pathname").await;
  assert_eq!(href, "/links", "the tools stay on the clicked tab");

  pinned_profiles::unpin(&id);
  browser.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Wayfern build in DONUT_TEST_WAYFERN_DIR and WAYFERN_TEST_TOKEN"]
async fn a_secret_is_typed_only_on_the_expected_site() {
  let dir = wayfern_dir();
  let version = wayfern_version(&dir);
  let port = serve_fixture().await;
  let browser = LiveBrowser::start(&dir).await;
  let context = context(&version, &browser.target);
  browser
    .open(&format!("http://127.0.0.1:{port}/links"))
    .await;
  let field = || ElementRef::Selector("#secret".to_string());
  let held = || async {
    browser
      .evaluate("document.getElementById('secret').value")
      .await
  };

  // The same page under another name is another site.
  let elsewhere = PageOrigin::parse(&format!("http://localhost:{port}/links")).unwrap();
  let refused = agent_type_secret(&context, &field(), "S3cret", true, Some(&elsewhere))
    .await
    .unwrap_err();
  let detail = refused.detail();
  assert_eq!(detail["code"], "TYPE_NOT_APPLIED");
  assert_eq!(detail["reason"], "wrong_page");
  assert!(!refused.message().contains("S3cret"));
  assert_eq!(held().await, "");

  let here = PageOrigin::parse(&format!("http://127.0.0.1:{port}/another/path?x=1")).unwrap();
  agent_type_secret(&context, &field(), "S3cret", true, Some(&here))
    .await
    .unwrap();
  assert_eq!(held().await, "S3cret");
  browser.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Wayfern build in DONUT_TEST_WAYFERN_DIR and WAYFERN_TEST_TOKEN"]
async fn a_redacted_screenshot_shows_no_card_in_any_frame() {
  use base64::{engine::general_purpose, Engine as _};
  let dir = wayfern_dir();
  let version = wayfern_version(&dir);
  let base = format!("http://127.0.0.1:{}", serve_fixture().await);
  let browser = LiveBrowser::start(&dir).await;
  let (server, id) = pinned(&version, &browser);
  browser.open(&format!("{base}/pay")).await;
  tokio::time::sleep(Duration::from_secs(2)).await;
  let width = browser.evaluate("innerWidth").await.as_f64().unwrap();
  const BLACK: [u8; 3] = [0, 0, 0];
  const FIELD: [u8; 3] = [0, 255, 0];
  const FRAME: [u8; 3] = [0, 0, 255];
  for redact in [false, true] {
    let shot = server
      .handle_screenshot(&json!({ "profile_id": id, "format": "png", "redact": redact }))
      .await
      .unwrap();
    let data = shot["content"][0]["data"].as_str().unwrap();
    let bytes = general_purpose::STANDARD.decode(data).unwrap();
    let image = image::load_from_memory(&bytes).unwrap().to_rgb8();
    let ratio = f64::from(image.width()) / width;
    let at = |x: f64, y: f64| image.get_pixel((x * ratio) as u32, (y * ratio) as u32).0;
    let or_black = |shown: [u8; 3]| if redact { BLACK } else { shown };
    for (what, x, y, expected) in [
      ("card number", 310.0, 50.0, or_black(FIELD)),
      (
        "security code named by its id",
        310.0,
        110.0,
        or_black(FIELD),
      ),
      ("empty expiry", 310.0, 170.0, FIELD),
      ("city", 310.0, 230.0, FIELD),
      ("order number", 310.0, 350.0, FIELD),
      ("card frame of another site", 790.0, 190.0, or_black(FRAME)),
      ("plain frame of another site", 790.0, 390.0, FRAME),
      ("card frame of this site", 790.0, 590.0, or_black(FRAME)),
      (
        "frame with a card frame in it",
        310.0,
        590.0,
        or_black(FRAME),
      ),
      (
        "card frame that the page wrote",
        1110.0,
        190.0,
        or_black(FRAME),
      ),
    ] {
      assert_eq!(at(x, y), expected, "redact {redact}: {what}");
    }
    // The text box of the card number in a paragraph, not the whole line.
    let text: Vec<[u8; 3]> = (22..120).map(|x| at(f64::from(x), 268.0)).collect();
    assert_eq!(
      text.iter().all(|pixel| *pixel == BLACK),
      redact,
      "redact {redact}: card number in text"
    );
  }
  assert_eq!(
    browser.evaluate("typeof frameAt").await,
    json!("undefined"),
    "the page sees nothing of the look"
  );
  pinned_profiles::unpin(&id);
  browser.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Wayfern build in DONUT_TEST_WAYFERN_DIR and WAYFERN_TEST_TOKEN, and the internet"]
async fn a_browser_tells_its_own_exit_beside_the_page() {
  let dir = wayfern_dir();
  let base = format!("http://127.0.0.1:{}", serve_fixture().await);
  let browser = LiveBrowser::start(&dir).await;
  let here = crate::ip_utils::fetch_public_ip(None).await.unwrap();
  for page in ["about:blank".to_string(), format!("{base}/strict")] {
    if page != "about:blank" {
      browser.open(&page).await;
    }
    let address = crate::mcp_remote_exit::address(&browser.target)
      .await
      .unwrap();
    assert_eq!(address, here, "{page}");
  }
  let seen = browser
    .evaluate("performance.getEntriesByType('resource').map((entry) => entry.name).join()")
    .await;
  let services: Vec<&str> = crate::ip_utils::address_services().collect();
  assert!(
    services
      .iter()
      .all(|service| !seen.as_str().unwrap().contains(service)),
    "the page sees the request: {seen}"
  );
  let tabs = crate::cdp_target::run_command(&browser.target, "Target.getTargets", json!({}))
    .await
    .unwrap();
  let pages = tabs["targetInfos"]
    .as_array()
    .unwrap()
    .iter()
    .filter(|tab| tab["type"] == "page")
    .count();
  assert_eq!(pages, 1, "no tab is left: {tabs}");
  browser.stop().await;
}
