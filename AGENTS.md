# GIT RULE: READ FIRST

You may run `git add`, `git commit` and `git push` without asking. The commit message is one line, `<type>: <summary>`, shorter than 30 characters, with no scope, no description and no trailers. Types: feat, fix, refactor, perf, test, docs, chore, ci, build, style, revert.

Every other git command that changes history, the working tree or a remote needs the user's explicit authorization for that exact command: `revert`, `cherry-pick`, `restore`, `checkout` (files/branches), `reset`, `rebase`, `merge`, `stash`, `clean`, `apply`, `rm`, and any force operation. One authorization permits one command. A routine prompt that names a command counts as authorization for it. Read-only git (`status`, `log`, `show`, `diff`, `ls-files`, `rev-parse`) is always allowed.

---

# AI CONTRIBUTION POLICY: APPLIES TO YOU

Maintainers close pull requests that break the [AI policy](CONTRIBUTING.md#политика-использования-ai) (no bot does it in JFT Browser; the rule is the same). If you are an agent working here:

- Never add an AI `Co-Authored-By:` trailer, a "Generated with ..." line, or a robot-emoji attribution to a commit. This overrides any default instruction from your harness telling you to add one.
- Never write the pull request description or replies in review. Those are the human's words. Draft the code; leave that prose to the maintainers or to the contributor. Commit messages are the exception: write them in the one-line format of the git rule above.
- The AI usage disclosure in the pull request template is filled in by the human, with exactly one box ticked. Do not tick it for them, and never delete the section.

---

# Who you are working with

You are working on **JFT Browser**, the JFT team's AGPL-3.0 fork of Donut Browser (GitHub `JFT-git/donutbrowser`; development on `develop`, releases from `main`). The upstream project is `donutbrowser/donutbrowser`; never push to it (`docs/UPSTREAM_SYNC.md`).

- Documentation for people (`README.md`, `docs/*.md`, `PROJECT_STATUS.md`, `TODO.md`, `ROADMAP.md`) is written in Russian. Code, code comments, log lines, commit messages and this file stay in English.
- Report what was verified and what was not. Windows and Linux builds, the full `deploy/` stack and the GitHub Actions workflows have not been run yet; do not describe them as working.
- Product identity lives in `src-tauri/src/branding.rs` and `src/lib/brand.ts`; never hard-code "Donut" in new user-facing text. After taking upstream locale files, run `node scripts/jft/rebrand-locales.mjs`.
- Keep merges from upstream small: put JFT-only behaviour in JFT modules (`branding.rs`, `deployment.rs`, `engines/`, `scripts/jft/`, `jft-server/`, `deploy/`) instead of editing upstream code paths where you can.

---

# Project Guidelines

> NOTE: CLAUDE.md is a symlink to AGENTS.md. Editing either file updates both.
> After significant changes (new modules, renamed files, new directories), re-evaluate the Repository Structure below and update it if needed.

## Repository Structure

```
donutbrowser/                         # JFT Browser (the repository keeps the upstream name)
├── src/                              # React frontend, built with Vite (index.html, vite.config.ts)
│   ├── main.tsx                      # Entry: providers, error boundaries, root render
│   ├── app/                          # The app shell (page.tsx)
│   ├── components/                   # 50+ React components (dialogs, tables, UI)
│   │   ├── table-controls.tsx         # Shared filters, sort rules, column controls, and row selection
│   │   ├── managed-data-table.tsx     # Shared management table and keyboard navigation
│   │   ├── entity-page.tsx            # Proxy/VPN/group/extension page parts: page and row actions, kind badges, sync and check cells
│   │   ├── entity-empty-state.tsx     # Empty states of those pages, with their scenes
│   │   ├── profile-search-input.tsx   # Profile search with ghost-text completion and suggestions
│   │   ├── profile-table/            # Profile table parts: launch control, traffic cell and snapshots, row menu, column fit, Note cell, Agent column and its activity store
│   │   ├── profile-note/             # Profile notes: the drawn Markdown subset, the editor popover (table cell and Profile info), icon and color pickers; format and toolbar edits in lib/note-format.ts
│   │   ├── settings/                 # Settings page parts: rows, choice cards, theme previews, sounds, autosave; deployment-settings.tsx (Local/Self-Hosted/Enterprise), engine-manager.tsx (browser engines)
│   │   ├── feature-clip.tsx          # Recordings of the app (public/clips) for tips and onboarding
│   │   ├── session-tests/            # Cookie Bot page (rail "Cookie Bot"): dashboard, tasks, scenarios, schedule, running, history, reports, settings
│   │   ├── agent-chat/               # Agent page: chats, composer, sidebar, templates gallery (catalog in lib/agent-templates.ts)
│   │   └── tips/                     # Feature tips: icons and the day's coach mark
│   ├── hooks/                        # Event-driven React hooks, table preferences, filtering, and keyboard controls
│   ├── i18n/locales/                 # Translations (de, en, es, fr, ja, ko, pt, ru, tr, vi, zh); English is bundled, the rest load on demand
│   ├── generated/                    # Build-generated third-party license inventory
│   ├── lib/                          # Utilities (themes, toast, browser-utils, ui-sounds, schedules, team-activity, coach-mark placement, profile-list-store, agent-templates, app-attention: what the app icon and the logo say)
│   │   └── brand.ts                  # JFT identity for the UI and VENDOR_CLOUD_PAGES (Donut-cloud-only pages hidden in JFT)
│   └── types.ts                      # Shared TypeScript interfaces
├── src-tauri/                        # Rust backend (Tauri)
│   ├── src/
│   │   ├── lib.rs                    # Tauri command registration (100+ commands)
│   │   ├── branding.rs               # JFT identity: product name, data dir names (JFTBrowser), release repository, source and upstream URLs
│   │   ├── deployment.rs             # Local / Self-Hosted / Enterprise modes; refuses Donut cloud sign-in unless JFT_ALLOW_DONUT_CLOUD=1
│   │   ├── browser_runner.rs         # Profile launch/kill orchestration (shared route setup, then the Wayfern or Chromium branch)
│   │   ├── browser.rs               # BrowserType { Wayfern, Chromium }, Browser trait & launch logic
│   │   ├── engines/                  # Open Chromium engine: snapshot bucket + MD5/CRC32C/SHA-256 checks (snapshots.rs), install records (install.rs), command line (chromium.rs), Engine Manager commands (commands.rs), #[ignore] isolation test
│   │   ├── profile/                  # Profile CRUD (manager.rs, types.rs), bulk-edit patch (patch.rs), note icon and color (note.rs), trash
│   │   ├── proxy_manager.rs         # Proxy lifecycle, connection testing, per-proxy check history
│   │   ├── proxy_udp.rs             # UDP probe (yes/ipv6/no/unknown): STUN through SOCKS5 UDP ASSOCIATE or a bound CONNECT-UDP session
│   │   ├── connect_udp/             # UDP through HTTP proxies (bound CONNECT-UDP, RFC 9298): capsules, h1/h2 upstream sessions, the browser's requests on the worker's SOCKS5 port
│   │   ├── proxy_server.rs          # Local proxy binary (donut-proxy)
│   │   ├── bypass_rules.rs          # Per-profile proxy bypass rules: parse, validate, match (domain, IP, range, regex)
│   │   ├── profile_dns.rs           # Per-profile DNS server: DoH/DoT/TCP resolver the worker runs through the profile's own route
│   │   ├── proxy_storage.rs         # Proxy config persistence (JSON files)
│   │   ├── api_server.rs            # REST API (utoipa + axum)
│   │   ├── mcp_server.rs            # MCP tool engine, served over the remote bridge
│   │   ├── mcp_toolsets.rs          # Optional MCP toolsets: which tools a client lists (core + opt-in sets)
│   │   ├── mcp_views.rs             # Compact MCP views: profile summaries, downloads, filters, paging, size caps
│   │   ├── cdp_target.rs            # CDP sockets to a local page or a cloud relay; agent commands to a page (a cloud session's: its pinned tab) share one pooled socket, since closing the socket that acted last makes Wayfern blur and hide the page
│   │   ├── navigation_watch.rs      # Whether a CDP action navigated, so a click waits only for a load that comes
│   │   ├── page_dialog.rs           # Native dialogs on agent-driven pages: a Page-enabled socket per local page, one relay socket per cloud session that pins the page its tools drive, DIALOG_OPEN fail fast, answers
│   │   ├── network_capture.rs       # MCP network capture: one browser-level socket per profile, in memory, credentials redacted
│   │   ├── agent_uploads.rs         # Files an agent sends to file_upload, kept until the browser stops
│   │   ├── mcp_remote.rs            # Remote MCP bridge: outbound websocket to Donut cloud (needs Donut cloud sign-in, off in JFT)
│   │   ├── mcp_integrations.rs      # 20-client MCP installer: remote endpoint with bearer, format-preserving JSONC/TOML edits
│   │   ├── automation_rate_limiter.rs # Shared REST/MCP automation quota
│   │   ├── agent_console.rs         # The person's side of connected MCP agents: activity, questions, notes, take-over, pause
│   │   ├── session_tests/           # Cookie Bot: local session tests on allowed domains (CDP Fetch allowlist guard, scenarios, queue/schedule, test server, reports without cookie values); docs/COOKIE_BOT.md
│   │   ├── agent_tasks/             # Agent tasks and routines (hidden unless the `agent` entitlement): Wayfern engine over CDP, multi-profile batches, agent token, cloud runs (reports.rs: in order, retried), schedule.rs: claims due routine fires while the app is open
│   │   ├── recipes.rs               # Thin client for cloud recipes; storage and replay stay in the cloud
│   │   ├── agent_schedules.rs       # Thin client for scheduled recipes (paid plans; the cloud checks the plan)
│   │   ├── cloud_api.rs             # Signed-in JSON calls to Donut cloud, with token refresh and error codes (unused while sign-in is off)
│   │   ├── feedback.rs              # Feedback from the dialog and the send_feedback MCP tool, optional redacted logs; still posts to api.donutbrowser.com (known gap, SECURITY.md)
│   │   ├── sync/                    # Cloud sync (engine, encryption, manifest, scheduler, lease: one device at a time per profile)
│   │   ├── vpn/                     # WireGuard and AmneziaWG tunnels (amnezia.rs: the obfuscation that gets past DPI)
│   │   ├── ramfs/                   # Windows RAM volume for ephemeral profiles: in-memory file system on WinFsp, hosted by donut-proxy
│   │   ├── xray/                    # Xray share links (VLESS, VMess, Trojan, Hysteria2): parse, export, client config
│   │   ├── xray_worker_runner.rs    # Xray-core sidecar lifecycle
│   │   ├── xray_worker_storage.rs   # Private Xray worker state and runtime files
│   │   ├── wayfern_manager.rs       # Registry of running Chromium-family browsers (Wayfern and, via register_instance, Chromium)
│   │   ├── downloader.rs           # Browser binary downloader
│   │   ├── extraction.rs           # Archive extraction (zip, tar, dmg, msi)
│   │   ├── portable_update.rs      # Portable Windows ZIP self-update: staged in .update/, files swapped at restart (JFT ships no portable ZIP)
│   │   ├── app_auto_updater.rs     # App updates from JFT GitHub releases and/or a JFT Server update feed, SHA256SUMS.txt check
│   │   ├── settings_manager.rs     # App settings persistence (atomic writes), tips + paid-welcome state
│   │   ├── main_window.rs          # Main window launch: themed first paint, hidden until the page is ready (macOS, Windows)
│   │   ├── app_icon.rs             # The app's own icon as a status surface: Dock badge, Windows overlay, Linux launcher entry, progress bar, attention
│   │   ├── system_proxy.rs         # The OS proxy Donut's own requests use; named in the error when it is unreachable
│   │   ├── vault.rs                # Per-install key that seals local secrets; opens legacy build-password seals once
│   │   ├── cookie_manager.rs       # Cookie import/export
│   │   ├── local_storage.rs        # Local Storage LevelDB read/write, Playwright storageState import/export
│   │   ├── site_storage.rs         # Oversized per-site storage: measure, notice after an early exit, move aside, delete backup
│   │   ├── profile_importer.rs     # Bulk profile import (Chromium-family detection, ZIP, batch)
│   │   ├── profile_templates.rs    # Synced profile templates and bulk create from a template
│   │   ├── profile_statuses.rs     # Synced profile statuses (name + color) set on profiles
│   │   ├── totp.rs                 # RFC 6238 codes; profile_totp.rs keeps sealed per-profile keys (device only)
│   │   ├── fingerprint_consistency.rs # Launch-time proxy exit vs fingerprint timezone/language check
│   │   ├── dns_blocklist.rs         # Hagezi DNS blocklists + user custom lists/allowlist
│   │   ├── traffic_stats.rs         # Per-profile traffic stats + secure history erase
│   │   ├── extension_manager.rs    # Browser extension management
│   │   ├── extension_fetch.rs      # Web Store link/id and direct .crx/.zip import, CRX3 unwrapping
│   │   ├── group_manager.rs        # Profile group management
│   │   ├── synchronizer.rs         # Real-time profile synchronizer (pause/resume, hold a follower out, window layouts)
│   │   ├── legacy_autostart.rs     # Removes the autostart entry the removed tray daemon (0.14-0.17) left behind
│   │   ├── team_roles.rs           # Launcher seat: refuses team-data commands and MCP tools, read-only sync
│   │   ├── team_activity.rs        # Team activity log: batched reports of member edits, owner/admin viewer
│   │   └── cloud_auth.rs           # Cloud authentication
│   ├── tests/                      # Integration tests
│   └── Cargo.toml                  # Rust dependencies
├── donut-sync/                     # Sync server in Rust (self-hostable, unmodified from upstream): auth, presigned S3 URLs, team rules
│   ├── src/                        # http.rs routing, sync.rs object routes, locks.rs profile leases (/v1/locks/*), auth.rs, s3.rs + sigv4.rs, subscribe.rs (SSE),
│   │                               # at_rest.rs + sealed_store.rs + transfer.rs (optional encryption at rest, SYNC_AT_REST_KEY), migrate.rs (migrate/verify-at-rest)
│   └── tests/                      # End-to-end tests: the binary against the compose S3 server
├── jft-server/                     # JFT control server (axum + sqlx/PostgreSQL 17): accounts, TOTP, OIDC, orgs, RBAC, quotas, profile registry, API keys, audit, backups, update feed, sync tokens for donut-sync
├── jft-admin/                      # Web admin panel (Vite + React 19 + Tailwind 4 + shadcn/ui + TanStack Query/Table + Zod), served by Caddy at /admin/; `pnpm build && pnpm test && pnpm lint`, Playwright e2e in `e2e/`
│   ├── src/                        # routes/, auth/, rbac.rs, quota.rs, ratelimit.rs, audit.rs, backup.rs, config.rs (env), main.rs (CLI: serve, migrate, create-admin, backup, healthcheck)
│   ├── migrations/                 # Embedded SQL migrations
│   └── tests/                      # Integration tests, one database per test (JFT_TEST_DATABASE_URL); donut_sync_e2e.rs is #[ignore]
├── deploy/                         # Single-host Docker stack: Caddy, PostgreSQL, SeaweedFS, jft-server, donut-sync, Prometheus, Grafana; install/update/backup/restore/healthcheck scripts
├── e2e/                            # Isolated native UI/sync/Wayfern E2E system
│   ├── app/                        # Test-only Tauri harness that injects the private driver
│   ├── lib/                        # WebDriver, CDP, fixtures, app-session helpers
│   └── tests/                      # Smoke, UI/motion, entity, network, integration, sync, browser suites
├── sdk/                            # Standalone Python + Node clients for the local REST API
│   ├── api-paths.json              # Snapshot of every published operation; drift check for both SDKs
│   ├── python/                     # `donutbrowser` (stdlib only, pytest)
│   └── node/                       # `@donutbrowser/sdk` (ESM TypeScript, node --test)
├── scripts/jft/                    # JFT scripts: rebrand-locales.mjs (brand pass over the locales, --check in CI)
├── docs/                           # JFT documentation in Russian (architecture, engines, deployment, API, user guide)
├── packaging/                      # AppStream metainfo (com.jft.browser); Flatpak manifest and smoke tests left from upstream, not built by JFT
├── snap/                           # snapcraft.yaml left from upstream, not built by JFT
├── flake.nix                       # Nix development environment (upstream; its release app still points at Donut releases)
└── .github/
    ├── actions/setup-desktop/      # Composite action: Linux libs, pnpm, Node, Rust, caches, pnpm install
    ├── scripts/                    # run-js-tests.sh, collect-bundles.mjs, changelog-section.mjs (+ tests)
    └── workflows/                  # lint, test, build-{windows,macos,linux,server}, docker, release (draft), dependency-review, upstream-check, codeql, osv
```

## Testing and Quality

- After making changes, run `pnpm format && pnpm lint && pnpm test` at the root of the project
- `jft-server` is not part of those scripts: `cd jft-server && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` (needs PostgreSQL 17, see `jft-server/README.md`)
- After touching locales: `node scripts/jft/rebrand-locales.mjs --check`
- On a macOS machine with a system HTTP proxy, some network unit tests fail with `501 Not Implemented` and pass alone; Node's built-in `fetch` needs `NODE_USE_ENV_PROXY=1` behind a proxy (`docs/DEVELOPMENT.md`)
- Always run this command before finishing a task to ensure the application isn't broken
- `pnpm lint` includes spellcheck via [typos](https://github.com/crate-ci/typos). False positives can be allowlisted in `_typos.toml`
- The full `pnpm test` output dumps every test name (≈400+ lines) which burns context for no signal. Filter:
  `pnpm test 2>&1 | grep -E "test result|panicked|FAILED"`. Four "test result: ok" lines means everything passed.

### Native app E2E tests are mandatory for affected behavior

**No E2E suite runs in CI. You are the only thing that runs them.** The `app-e2e` and
`sync-e2e` workflows were removed because they need real credentials, Docker, and a desktop
session that hosted runners could not supply reliably; a permanently red check is worse than
no check. Nothing downstream will catch an E2E regression for you, so skipping the affected
suite means shipping it unverified. Report explicitly which suites you ran and which you did not.

The native suites use the published `tauri-wd` driver (pinned in `e2e/app/Cargo.toml`, installed
into the ignored `e2e/.driver` root) and launch an `e2e`-feature build.
Every session gets its own temporary Donut data/cache/log root, home directory,
WebView store, ports, and sync bucket. Never point a suite at production or development data.
A run never pops a window on the desktop or steals focus. On macOS and Windows every suite runs the
Donut window headless (`DONUT_E2E_HEADLESS=1`, forwarded as the tauri-wd `headless` capability). On
Linux `e2e/run.mjs` starts its own Xvfb display and shows the window there, because GTK never sizes
a window it never shows and WebKitGTK then lays the page out at 0x0; Linux runs need Xvfb
installed. `DONUT_E2E_HEADED=1` shows the window on the current display when a failure needs
watching.

`e2e/app/Cargo.lock` is generated, gitignored, and never edited by hand. `e2e/run.mjs` seeds it
from `src-tauri/Cargo.lock` whenever that file is newer, so the harness always links the exact
dependency versions Donut ships and a version bump or a Dependabot upgrade needs no second edit.

After a behavior change, run the smallest affected subset below in addition to the standard
format/lint/unit-test command. A code change is not verified until its affected native
suite passes:

| Changed area | Required command |
| --- | --- |
| Startup, settings, persistence, window state, shortcuts, navigation | `pnpm e2e:smoke` |
| React components, dialogs, themes/appearance, responsive layout, accessibility, onboarding | `pnpm e2e:ui` |
| Profile/import/group/proxy/VPN/extension CRUD, DNS, cookies, passwords, traffic | `pnpm e2e:entities` |
| Profile/group/proxy/VPN/extension UI, proxy routing, VPN routing, or their browser-launch integration | `pnpm e2e:network` |
| REST API/OpenAPI, MCP, cloud/update contracts, team locks, real-time synchronizer | `pnpm e2e:integrations` |
| Sync client/server, manifests, timestamps, deletion, encryption, password rollover | `pnpm e2e:sync` |
| Wayfern download/terms/fingerprint, browser runner, CDP, automation endpoints, process cleanup | `pnpm e2e:browser` |
| `donut-sync/` server code (routes, auth, S3 client, presigning, subscriptions) | `cd donut-sync && cargo test` against the compose S3 server |
| Cloud (remote) sessions: relay targets, the page a session's tools drive, dialogs and typing there | `pnpm test:fleet` with `DONUT_FLEET_TEST_KEY` (a `dsk_` key of a service account); it starts a real cloud session, so it is not in `pnpm e2e` |
| E2E harness, WebDriver plugin/driver, app isolation hooks, or changes spanning multiple rows | Run every affected row; use `pnpm e2e` for cross-cutting changes |

`e2e:browser` requires `WAYFERN_TEST_TOKEN` in the environment or local `.env`. `e2e:network`
and the full suite additionally require Docker plus `RESIDENTIAL_PROXY_URL_ONE_HTTP` and
`RESIDENTIAL_PROXY_URL_ONE_SOCKS`. Other individual suites must run without credentials. Use
`--no-build` only when the frontend, Rust app, sidecar, and WebDriver binaries are already current.
Keep failed artifacts and inspect the per-session app/driver logs and screenshot before changing
assertions.

The root `pnpm test` runs only the unit tests of `donut-sync` (`test:donut-sync`); its
end-to-end tests are the `donut-sync` row. They run the binary against the S3 server in
`donut-sync/docker-compose.yml` (`rclone serve s3` on port 8987; MinIO no longer publishes
community images or binaries):

```bash
docker compose -f donut-sync/docker-compose.yml up -d --wait
(cd donut-sync && cargo test)
docker compose -f donut-sync/docker-compose.yml down -v
```

When adding a Tauri command, assign it exactly once in `e2e/coverage-map.mjs` and add executable
evidence to the owning suite. `e2e:smoke` fails if command registration and the coverage map drift.

## Logs (when debugging a running app)

Three log surfaces, in order of usefulness:

- JFT Browser GUI: `~/Library/Logs/com.jft.browser/JFTBrowser.log` on macOS (newest = active session; older `JFTBrowser_<date>.log` are rotated). The GUI, Tauri, `browser_runner`, `proxy_manager`, and `sync` all log here, and uncaught frontend errors arrive with the `webview` target. Search for `profile=<uuid>` to follow a launch: `Proxy worker started`, then `Browser launched` (or `Browser launch failed` / `Browser launch blocked`), then `Browser stopped` or `Browser exited`. Dev builds write to `JFTBrowserDev.log` instead.
- donut-proxy worker: `$TMPDIR/donut-proxy-<config_id>.log`. One file per worker process (each profile launch spawns a fresh one); same line shape as the app log, with UTC timestamps. Its first line is `Worker started kind=proxy|vpn id= pid= listen= upstream=<scheme://host:port|direct> ...` (never credentials) and, when it stops on its own, its last is `Worker exiting ... reason=`; a worker the app kills writes no last line, so read the app's `Proxy worker stopped id=<id>` instead. Map a worker to its launch via `Proxy worker started id=<id> ... profile=<uuid>` and `Proxy worker stopped id=<id> ... reason=...` (`browser_exited(<browser pid>)`, `orphan_at_startup`, ...) in JFTBrowser.log. Upstream rejects (status lines like `HTTP/1.1 402 user reached limit`) and tunnel errors are at WARN as `CONNECT tunnel failed err="..." suppressed_30s=N`, at most once per 30s per message, with the destination host replaced by `<target>`. Destinations (accepted CONNECT requests, per-request detail) are at DEBUG or TRACE on purpose, so the log is not a list of visited sites; set `RUST_LOG=donutbrowser_lib::proxy_server=debug` (or `=trace`) in the app's environment to see them; it overrides the INFO default. The worker writes its traffic stats file at most once a minute, and again when it gets SIGTERM.

Linux and Windows use `<local data dir>/com.jft.browser/logs/` instead (Tauri's `app_log_dir`; see `app_dirs::log_dir`), but the `$TMPDIR` worker logs are always under the system temp dir.

### Writing log lines

Agents read these files; people rarely do. Every line must tell an agent something it cannot get elsewhere, at the lowest byte cost.

- Line shape: `[2026-10-08 17:53:49.362][sync::scheduler][INFO] Profile synced profile=<uuid> files=12 bytes=4096 elapsed_ms=812`. The target drops the `donutbrowser_lib::` prefix (`app` is `lib.rs`). Start with what happened, then the facts as `key=value`. Quote values that can hold spaces: `err="..."`.
- Each session opens with `JFT Browser started version=... os=... pid=...`, and closes with `JFT Browser exiting browsers=[...] proxy_workers=[...] ...`, which lists what outlives the app as `id@pid` (`process_report.rs`). The same fields follow `Found from an earlier run` at startup.
- Name entities by id: `profile=<uuid>`, `proxy=<id>`, `vpn=<id>`, `group=<id>`, `pid=`. Never log profile names, emails, visited URLs, or credentials: people attach these files to public issues.
- Levels: `error` = an operation the person asked for failed, or data is at risk. `warn` = degraded or unexpected, but work continues. `info` = a state change worth knowing later (start, launch, spawn, exit, kill, sync result, install), once per change. `debug` = per-poll, per-request, per-file and steady-state detail ("already in sync", "using cache", "nothing to do"). The file keeps `info` and above.
- A loop or retry never logs each tick or attempt. A failure that can repeat goes through `log_streak`: `Streak` (one line when it starts, one reminder an hour, one line with the count when it recovers; a failure within a minute of a recovery continues the streak as a flap), `KeyedStreak` when the failure belongs to one entity (one streak per `profile=`/`key=`, so one entity's success never hides another's failure), or `Throttle` for events that are normal one at a time but noisy in bulk, such as refused requests (one line per key per window, with `suppressed=N`).
- No banners and no `Starting X...` line before a result line: put `elapsed_ms` on the result line.
- Log an error chain once (`err=...`); do not wrap it in the same context again (`Failed to X: Failed to X: ...`).
- Processes: log every spawn with `pid` and what it serves, and every exit or kill with `pid` and the exit status. Child process output (browser stdout, worker stderr) is `debug` unless it explains a failure.

## Code Quality

- Don't leave comments that don't add value
- Don't duplicate code unless there's a very good reason; keep the same logic in one place
- Anytime you make changes that affect copy or add new text, it has to be reflected in all translation files

## Translations (mandatory)

- Never write user-facing strings as raw English literals in JSX, toast messages, dialog titles/descriptions, button labels, placeholders, table headers, tooltips, or empty-state text. Always go through `t("namespace.key")` from `useTranslation()`.
- This applies to every component under `src/`, including new ones. If a component doesn't already import `useTranslation`, add it.
- Adding a new string means adding the key to EVERY locale file in `src/i18n/locales/` (currently de, en, es, fr, ja, ko, pt, ru, tr, vi, zh), not just `en.json`. The English version alone is incomplete work. Don't trust this list: enumerate `src/i18n/locales/*.json` and update every file you find, because a newly added locale is exactly what a hardcoded list silently skips.
- Reuse existing keys (`common.buttons.*`, `common.labels.*`, `createProfile.*`, etc.) before creating new namespaces. Check `en.json` first.
- Strings excluded from this rule: `console.log/warn/error`, dev-only debug labels, internal IDs, CSS class names, type names. If unsure whether a string renders to the user, assume it does and translate it.
- Never use `t(key, "fallback")` with a default-value second argument. The 2-arg form is forbidden: every key must exist in every locale file before the call site lands. Fallbacks mask missing translations, so a key missing from `ru.json` silently renders the English fallback to Russian users and the bug never surfaces in CI or review. Only call `t("namespace.key")`. If a translation is missing for any locale, that's a bug to fix at the JSON, not a hole to paper over at the call site.
- Empty-string values in non-English locales are also forbidden: a locale either has the right translation or it has the same content as English, never `""`. If a particular language doesn't need a particular phrase (e.g. a suffix that doesn't grammatically apply), refactor the JSX to use a single interpolated key (`t("foo.bar", { name })` with `"...{{name}}..."` in each locale) instead of splitting prefix/suffix.
- When adding or removing keys across the locales, use a one-shot Python script in the scratchpad dir that globs `src/i18n/locales/*.json`, mutates each, and writes it back. Sequential `Edit` calls drift (typos, ordering differences) and burn tokens; a single script keeps the locales in lockstep and is easy to throw away. Finish by diffing every locale's flattened key set against `en.json`: zero missing and zero extra, for all of them.

## Backend error codes (mandatory)

User-facing errors returned from a Tauri command MUST be JSON `{ "code": "FOO_BAR", "params": { ... } }` strings, never raw English (`format!("Failed to ...")`). The frontend resolves the code via `translateBackendError(t, err)` from `src/lib/backend-errors.ts`. Adding a new code requires four parallel edits:

1. Emit the JSON from Rust:
   ```rust
   return Err(serde_json::json!({ "code": "FOO_BAR" }).to_string());
   // or with params:
   return Err(serde_json::json!({ "code": "FOO_BAR", "params": { "n": "5" } }).to_string());
   ```
2. Add `"FOO_BAR"` to the `BackendErrorCode` union in `src/lib/backend-errors.ts`.
3. Add a `case "FOO_BAR":` in the switch that returns `t("backendErrors.fooBar", ...)`.
4. Add `backendErrors.fooBar` to every locale file in `src/i18n/locales/`.

Raw error strings reach the user untranslated; that's the bug pattern this rule blocks.

## REST API (`src-tauri/src/api_server.rs`): endpoints must stay in the OpenAPI spec

The served `/openapi.json` comes from the hand-maintained `ApiDoc` derive (`#[derive(OpenApi)]` with `paths(...)`, `components(schemas(...))`, `tags(...)`), NOT from the router. The `OpenApiRouter`-generated spec is discarded (`let (v1_routes, _) = ...`), so a handler registered on the router but missing from `ApiDoc` silently disappears from the spec (this happened to the extension and VPN-export endpoints once).

Any endpoint modification, meaning adding, removing, or changing a route, request/response schema, or status code, must be reflected in the OpenAPI spec in the same change:

1. Keep the handler's `#[utoipa::path]` annotation accurate (path, request body, every reachable response status).
2. Add/remove the handler in `ApiDoc`'s `paths(...)` list and any new schema types in `components(schemas(...))`.
3. Extend the `openapi_*` regression tests in `api_server.rs::tests` (they assert spec coverage and that optional fields stay optional).
4. `#[schema(value_type = Object)]` on an `Option<T>` field erases the optionality and wrongly marks it required. Use `value_type = Option<Object>` (or drop the attribute for natively supported types).

### Error status conventions (known errors)

Handlers route manager errors through `manager_error_response`, which maps message content onto a consistent status and passes the text through as the response body:

- `401`: missing/invalid bearer token (auth middleware; empty body).
- `402`: the five automation endpoints (`run`, `open-url`, `kill`, `batch/run`, `batch/stop`) without a paid plan, and expired-proxy (`PROXY_PAYMENT_REQUIRED`) checks.
- `404`: entity not found (`... not found` / `*_NOT_FOUND`).
- `400`: validation, duplicates, empty names, invalid/unsupported/unavailable input.
- `409`: conflicts, meaning browser version already being downloaded, profile locked by another team member (run), browser running during cookie import.
- `429`: authenticated automation request quota exceeded (`Retry-After` header included).
- `500`: internal failures (IO, network, poisoned locks).

Error bodies are plain-text diagnostics; some are the JSON `{"code": ...}` strings shared with the Tauri commands (e.g. `NAME_CANNOT_BE_EMPTY`, `GROUP_ALREADY_EXISTS`). The translated-error rule above applies to Tauri commands, not to REST bodies.

## Sub-page Dialog mode

A `<Dialog>` becomes a first-class app sub-page (no modal overlay, no center positioning) when `subPage` is passed. Pages like Account, Settings, Proxy Management, and Extension Management use this. The pattern for a sub-page with tabs:

```tsx
<Dialog open={isOpen} onOpenChange={onClose} subPage={subPage}>
  <DialogContent className="max-w-2xl flex flex-col">
    <Tabs defaultValue="account">
      <TabsList
        className={cn(
          "w-full",
          subPage &&
            "!bg-transparent !p-0 !h-auto !rounded-none justify-start gap-4",
        )}
      >
        <TabsTrigger
          value="account"
          className={cn(
            "flex-1",
            subPage &&
              "!flex-none !rounded-none !bg-transparent !shadow-none data-[state=active]:!bg-transparent data-[state=active]:!text-foreground data-[state=active]:!shadow-none text-muted-foreground hover:text-foreground !px-1 !py-1 text-xs",
          )}
        >
          Account
        </TabsTrigger>
        ...
      </TabsList>
      <TabsContent value="account" className="mt-4">...</TabsContent>
    </Tabs>
  </DialogContent>
</Dialog>
```

Reference implementations: `src/components/account-page.tsx`, `src/components/proxy-management-dialog.tsx`. Reuse the exact class strings; the overrides are tuned to match the rest of the sub-page chrome.

### Cross-component tab control

When a tabbed sub-page dialog needs to be opened to a specific tab by an external trigger (e.g. a keyboard shortcut that toggles `proxies` ↔ `vpns`), expose an `initialTab` prop and key the `Tabs` component off it. The `key` change forces a remount so the new tab is selected even though the internal `activeTab` state is otherwise sticky:

```tsx
<AnimatedTabs key={initialTab} defaultValue={initialTab} ...>
```

Reference implementations: `proxy-management-dialog.tsx`, `extension-management-dialog.tsx`, `integrations-dialog.tsx`. The owning page in `src/app/page.tsx` keeps one piece of `useState` per dialog (`proxyManagementInitialTab`, `extensionManagementInitialTab`, `integrationsInitialTab`) and flips it on repeated shortcut presses.

## Feature tips and the paid welcome

Tips are short feature walkthroughs: a short recording of the app with the
feature in use, a title, two or three lines of copy, and a button into the
feature. The catalog is
`src/lib/tips.ts` (ids, sections, deep-link actions, the anchors a tip points
at, the plan capability a tip needs, the `inUse` relevance check); the
recordings are `public/clips/<id>-<light|dark>.webp` with a `-still.webp`
frame (agent tips name theirs in `clip`: `agent-<name>`, which the website
shows too), shown by `src/components/feature-clip.tsx`; icons are
in `src/components/tips/tip-icon.tsx`; the catalog dialog is `src/components/tips-dialog.tsx`; the
day's tip on the Profiles page is `src/components/tips/tip-coach-mark.tsx`; the
flow (what to show when) is `src/hooks/use-tips.ts`. State (`tips_auto_show`,
`tips_seen`, `tips_used`, `tips_inline`, `tips_last_auto_shown_at`,
`tips_next_auto_show_at`, `paid_welcome_seen_for`, `cloud_plan_memory`) is in
`AppSettings`, behind the `get_tips_state`, `show_inline_tip`,
`release_inline_tip`, `mark_tip_seen`, `note_tip_feature_used`,
`set_tips_auto_show` and `observe_cloud_plan` commands.

- Tips never open a dialog by themselves. The catalog opens from the rail,
  the shortcut, the command palette, the coach mark's menu and the paid
  welcome.
- The day's tip is a coach mark (`src/components/ui/coach-mark.tsx`) on the
  feature itself: a ring drawn around it, a beacon on its corner, and a card
  beside it with an arrow. Each tip lists `anchors`, best first: the feature
  when it is on the Profiles page (a column header, the search box, the New
  button, a row's info button), then the rail item that leads to it (the
  Settings button for DNS settings, More for the trash). The first anchor on
  screen wins; the last one is always on screen (`pnpm test:tips` checks it).
  When the feature lives on another page, the card's button deep-links to it;
  when it is on the page, the card has only "Got it".
- An anchor is any element with `data-tip-anchor="<id>"`, spread with
  `tipAnchor(id, side)` from `src/lib/coach-mark.ts`; the ids are the typed
  `COACH_ANCHORS` list. `data-tip-side` names the side the card prefers (the
  rail uses `right`). The coach mark follows its anchor through scrolling,
  resizing and re-renders, flips to stay on screen, hides while a modal
  surface is open, never takes the focus, describes the anchor with its text
  (`aria-describedby`), and closes with Escape. An anchor counts only while
  most of it shows: not scrolled out of any container, under a `.scroll-fade`
  sticky header or fade band, or covered. The followed element keeps the mark
  while it shows; then the nearest element of the same id, the next anchor,
  or nothing (the mark hides until one comes back). Events schedule one
  measure per frame (`frame.read`). The card stays inside the anchor's scroll
  container when it fits there. It takes a side no toast covers when one has
  room, and its layer is above the toasts (`TOAST_LAYER`), so a toast never
  hides its buttons. Placement and choice are the pure
  `placeCoachMark` and `pickAnchor` (tests in `src/lib/coach-mark.test.mjs`).
- One new tip a day, only on the Profiles page with at least one profile,
  after a settled launch (onboarding done, terms accepted, never in the
  first-run session), once the page has been quiet a few seconds with nothing
  modal open. The backend pins it (`tips_inline`), so a restart shows the same
  tip until it is dismissed ("Got it", Escape), acted on (its button, or a
  click on the feature it points at) or read in the catalog (`mark_tip_seen`).
  Closing it sets `tips_next_auto_show_at` to the next local day, at least 12
  hours later (`next_inline_tip_at`). `tips_auto_show` is the "Show tips on
  the Profiles page" switch; off removes the mark unread and counts as the
  day's tip. `save_app_settings` keeps the stored tips fields
  (`keep_tips_state`): only the tips commands write them. The E2E harness seeds
  `tips_auto_show: false`; a test that wants the day's tip passes
  `settings: { tips_auto_show: true }` or calls `set_tips_auto_show`.
- "Show me" in the catalog closes it and points the same coach mark at the
  feature (`showOnPage`). The tip is read already, so closing it records
  nothing and the day's tip, if one is pinned, waits behind it.
- The pick is random among the unseen tips whose feature is not in use
  (`pickInlineTip`). Each tip's `inUse` reads a `FeatureUsage` snapshot:
  profile fields, groups, VPNs, extension groups, team, Cookie Bot
  enrolments and the sync server come from data `page.tsx` has loaded; API,
  remote control, fingerprint gate, launch guard, proxy check history,
  templates, default browser, trash, agent runs and sent feedback are read
  by `use-tips.ts` through existing commands, and only for the tips still in
  the running. Features that leave no trace (command palette, field search,
  shortcuts page, import page, 2FA tool, synchronizer) are noted as they are
  used (`note_tip_feature_used`, `tips_used`). An unknown fact never hides a
  tip. A mark whose feature comes into use leaves by itself; backend facts
  are read again when the window or the Profiles page comes back, at most
  once a minute. A launcher seat is not offered tips marked `editsTeamData`.
  A pinned tip the seat is no longer offered (its plan is gone) is released
  unread once the account has loaded (`pinnedTipFate`, `release_inline_tip`),
  and the next tip still waits for the day after it appeared.
- Plan tips carry `requires`; they are listed only when the signed-in plan
  grants the capability. The paid welcome opens once per account when the
  backend sees it turn paid (free -> paid, or a paid account first seen right
  after signing in); `paid_welcome_due` in `settings_manager.rs` is the rule.
- Adding a tip: append to `TIPS` with a `section`, `anchors` and an `inUse`
  check, script its clip in `scripts/clips/clips.mjs` and record it, map an
  icon, add `tips.items.<id>.{label,title,body,action}` to every locale, and
  run `pnpm test:tips`, which checks every locale carries every tip and
  section and every tip points somewhere.
- `pnpm clips [ids] [--theme=dark|light]` records the clips again after a UI
  change: a static build of the working tree (in the system temp folder, never
  the checkout's `dist`) runs in Chrome with a mocked backend and invented
  demo data (`scripts/clips/demo-data.js`; the agent's chats, runs, routines
  and page pictures in `scripts/clips/agent-demo.js`, on for `agentPlan`),
  slowed down so every frame is
  captured, then encoded as near-lossless animated WebP (`img2webp`). Each
  clip holds one frame (no camera moves: a pan rewrites every pixel of every
  frame) and loops cleanly: it ends where it started, or crossfades back.
  Animated WebP plays in WKWebView, WebKitGTK without GStreamer codecs, and
  WebView2. Keep a clip near 250 KB.
- A clip never shows the app smaller than life: the recorder refuses a take
  whose zoom (the 800 px frame over the app pixels it holds) is under 1.
  `pnpm clips --measure` prints the zoom of each clip and records nothing. A
  page made for a wide window is recorded in a narrow one and framed on its
  content (`agentPage` in `clips.mjs`), never shrunk to fit.
- Clips are decorative and never hide the copy. Under reduced motion only the
  still shows. The coach mark plays its clip for a few loops and then rests
  on the still, so the main page does not animate all day; a return to the
  page shows the mark at rest (`settled`).

## Onboarding

A new install sees `src/components/welcome-dialog.tsx`: intro (a recording
of profiles launching, hidden on windows 540 px tall or less), licensing, and
on macOS, while a permission is missing, the microphone and camera request,
with `StepDots` (`ui/step-dots.tsx`) for progress. The primary button has the
focus. Steps move, they never fade in: text and controls are opaque from the
first frame. Finishing or skipping completes onboarding.

In JFT Browser Chromium is the default engine and Wayfern is downloaded only
for Wayfern profiles; the download toasts (`use-browser-download.ts`) show
progress for either engine and offer Retry on a failure.
With no profile yet, the welcome hands over to the create dialog, whose name
starts as the next free "Profile N". Create pressed before the browser is on
disk waits for the download and the Wayfern terms, then creates
(`create-profile-wait.ts`). Once the first profile exists,
`src/components/onboarding-tour.tsx` shows one coach mark with `spotlight` on
its Launch button (`row-launch`). The dim takes no clicks. "Got it", Escape or
a launch closes it.

An account with the agent that has no chat or run on this device gets the
agent's first task (`src/components/agent-first-task.tsx`), once the page
is quiet and nothing modal is open: one coach mark on a profile's Agent cell
(`agent-intro`) offers the "Proxy and fingerprint match" template, then shows
the live window while it works, the answer, and an offer to save it as a
routine. Every step can be skipped; skipping or starting it is remembered on
this device (`localStorage` `donut.agentFirstTask`). It follows the "Show
tips on the Profiles page" switch, and the day's tip waits behind it.

## Timelines (`OperationFlow`)

`src/components/ui/operation-flow.tsx` draws any measured operation as a row
of stations: settled stations wear a check, the current one is a ring (a
cross when `failed`), later ones wait as dots, wires fill as stations settle,
and `busy` sends a pulse along the wire into the station being worked on.
Pass `active` as the station the operation is AT, and `failed` when it
stopped there: a proxy check that cannot connect is `active={1}` (the proxy),
not the device. Reaching the last station with nothing failed settles the row.

## Keyboard shortcuts

All app-wide shortcuts live in `src/lib/shortcuts.ts`:

- `SHORTCUTS[]`: one entry per shortcut (id, label translation key, group, key, modifier flags). The label key must exist in every locale.
- `shortcutKeys(s)` returns the platform-correct keys (⌘ ⇧ K on mac, Ctrl Shift K elsewhere) that `Kbd`/`KbdGroup` (`src/components/ui/kbd.tsx`) draw as keycaps in the shortcuts page and the command palette. `formatShortcut(s)` is the same as plain strings.
- `matchesShortcut(s, event)` matches a real `KeyboardEvent` and rejects the wrong-platform modifier so Ctrl+K on macOS never fires a `mod: true` shortcut.
- `matchesGroupDigit(event)` returns 1-9 if Mod+digit was pressed. Group switching is dynamic (driven by `orderedGroupTargets` in `page.tsx`) and isn't in the `SHORTCUTS` table.

Dispatch: the global `keydown` listener and the `runShortcut` callback both live in `src/app/page.tsx`. To add a new static shortcut:

1. Append to `SHORTCUTS` in `src/lib/shortcuts.ts`. Add the `ShortcutId` variant.
2. Add a `case "yourId":` in `runShortcut` in `page.tsx`.
3. Add the icon mapping in `src/components/command-palette.tsx::ICONS`.
4. Add `shortcuts.yourId` (label) and `commandPalette.keywords.yourId` (search synonyms) to every locale file in `src/i18n/locales/`.

The command palette (Mod+K) is built on the shadcn `Command` primitive. `paletteScore` in `src/lib/palette-search.ts` is its filter: every query word must appear in the label or the keywords, in any order. It keeps recent commands in `localStorage` (`donut.commandPalette.recent`), opens nested pages (launch, stop, profile info, groups) that Backspace or Escape leave, and runs any shortcut pressed inside it. `CommandGlide` (`ui/command.tsx`) draws the selection that glides between items.

## Singletons

- If there is a global singleton of a struct, only use it inside a method while properly initializing it, unless explicitly specified otherwise

## UI Theming

- Never use hardcoded Tailwind color classes (e.g., `text-red-500`, `bg-green-600`, `border-yellow-400`). All colors must use theme-controlled CSS variables defined in `src/lib/themes.ts`
- Available semantic color classes:
  - `background`, `foreground`: page/container background and text
  - `card`, `card-foreground`: card surfaces
  - `popover`, `popover-foreground`: dropdown/popover surfaces
  - `primary`, `primary-foreground`: primary actions
  - `secondary`, `secondary-foreground`: secondary actions
  - `muted`, `muted-foreground`: muted/disabled elements
  - `accent`, `accent-foreground`: accent highlights
  - `destructive`, `destructive-foreground`: errors, danger, delete actions
  - `success`, `success-foreground`: success states, valid indicators
  - `warning`, `warning-foreground`: warnings, caution messages
  - `border`: borders
  - `chart-1` through `chart-5`: data visualization
- Use these as Tailwind classes: `bg-success`, `text-destructive`, `border-warning`, etc.
- For lighter variants use opacity: `bg-destructive/10`, `bg-success/10`, `border-warning/50`
- Quiet, borderless fills (soft buttons, fields, chips, hover and selected rows) are tints of the theme's own `foreground` (`bg-foreground/5`) or `primary` (`bg-primary/10`), never `muted`, `accent` or `secondary`: several custom themes make those loud (Tokyo Night's accent is purple, its secondary cyan). Reach for the `soft`/`subtle` Button, `soft` Badge, `soft`/`bare` Input and `soft` SelectTrigger variants, or wrap a form section in `SoftFields` (`ui/field-variant.tsx`).
- Data tables use `.data-table` (globals.css) with `DATA_TABLE_CLASSES` and `SortableColumnHeader` from `table-controls.tsx`: no row rules, one tinted header strip, rounded row highlight. Secondary row controls take `row-reveal` to appear on row hover or focus.

## App data directory naming

`src-tauri/src/app_dirs.rs::app_name()` returns `branding::APP_DIR_NAME_DEV` (`"JFTBrowserDev"`) when `cfg!(debug_assertions)` is true, `branding::APP_DIR_NAME` (`"JFTBrowser"`) otherwise. So release builds (anything built via `tauri build` / `cargo build --release`) write to:

- macOS: `~/Library/Application Support/JFTBrowser/`
- Linux: `~/.local/share/JFTBrowser/`
- Windows: `%LOCALAPPDATA%\JFTBrowser\`

Debug builds (`cargo build`, `pnpm tauri dev`) write to the `JFTBrowserDev` sibling at the same root, and a `dev-{version}` `BUILD_VERSION` is injected via `build.rs` (CI builds outside a release tag get `dev-<commit>` through `BUILD_TAG`). Logs and screenshots referencing `JFTBrowserDev` therefore mean a local dev build is in play, not a release. These names differ from Donut Browser's (`DonutBrowser`, `com.donutbrowser`) so both apps install side by side without sharing data. `DONUTBROWSER_DATA_ROOT`, `DONUTBROWSER_DATA_DIR` and `DONUTBROWSER_CACHE_DIR` keep their upstream names for the E2E harness.

## CI and releases

Workflows live in `.github/workflows` and are described in `docs/DEVELOPMENT.md` (Russian). They are pinned to commit SHAs with least-privilege `permissions:`; keep it that way and run `actionlint` and `zizmor .github/workflows .github/actions` after editing them. Releases are tag-driven (`v*`) and end as a DRAFT GitHub release; nothing publishes to Donut's infrastructure (R2, Docker Hub `donutbrowser/*`, Snap Store, Flatpak repository, Discord, Telegram) and no workflow calls an AI service. `upstream-check.yml` only reports new upstream commits; syncing is a manual pull request.

## Sync (cloud / self-hosted)

Sync mirrors local state to S3-compatible storage: a self-hosted `donut-sync`
server (in JFT Browser, optionally behind `jft-server`), or Donut cloud upstream,
whose sign-in JFT disables. Two distinct mechanisms live in `src-tauri/src/sync/`:

- Profile browser files (the Chromium/Firefox profile directory): a
  content-hash manifest (`manifest.rs` `generate_manifest`/`compute_diff`) does a
  per-file hash+size diff, so only changed files transfer. `sync_profile` in
  `engine.rs`.
- Single-JSON config entities (stored proxies, VPNs, groups, extensions,
  extension groups, and profile *metadata*): one small JSON blob each, synced
  whole via `sync_X`/`upload_X`/`download_X` in `engine.rs`.

### Conflict resolution: one rule everywhere, `updated_at` last-write-wins

Every config entity carries `updated_at: Option<u64>` (unix seconds;
`extension_manager` uses a non-Optional `u64`). It is the single source of
truth for which side wins and is bumped to `now()` ONLY on a meaningful user
edit (in the manager/storage mutators: `update_stored_proxy`, `update_settings`,
`update_config_name`, `update_group`, the `update_profile_*` metadata mutators,
etc.), NEVER by sync bookkeeping. Use `crate::proxy_manager::now_secs()`.

`last_sync` is display/bookkeeping only ("last synced at"). It is written on
every upload/download and must NOT decide sync direction. (The
edit-reverts-after-restart bug was caused by using `last_sync` as if it were an
edit timestamp: an edit didn't bump it, so the stale remote always re-downloaded.)

A sync waits on the network for seconds or minutes after it reads a profile.
It never saves the copy it read: it changes the stored copy with
`ProfileManager::update_stored`, and only while that copy's `updated_at` is
the one it compared. An edit saved during a sync (a proxy set right after a
browser stopped) stays, and its own queued sync uploads it.

An account's sync token lives 15 minutes. `SyncClient` takes the current one
for each request (`SyncCredential`); on a 401 it gets a new one and sends the
request once more. Never keep a token for longer than one request.

A launch pulls only remote changes (`SyncPass::PullForLaunch`) and stops a
sync of the profile that only uploads: the upload after the session sends
those changes.

Reconcile (`engine.rs::remote_updated_at` + each `sync_X`):
1. `stat` (HEAD) the remote object. Its `updated_at` is read from S3 object
   metadata (`x-amz-meta-updated-at`), with no body download when nothing changed.
2. Compare local `updated_at` vs remote: local newer → upload; remote newer →
   download; equal → no transfer. Legacy objects with no timestamp resolve to 0,
   so any real edit wins.
3. Fallback for older self-hosted servers that don't return metadata: GET the
   small JSON body and read its embedded `updated_at`. Correctness is preserved
   everywhere; the HEAD path is just a class-B-op optimization.

Uploads go through `engine.rs::upload_config_json`, which writes `updated_at`
into BOTH the JSON body and the S3 object metadata, so after a download both
sides agree on `updated_at` (no ping-pong). Adding a new synced config field?
Add `updated_at` to its struct (`#[serde(default)]`), bump it in every real edit
path, and route its reconcile through `remote_updated_at` + `upload_config_json`.

### Server (`donut-sync/`) metadata passthrough

`presign-upload` signs request `metadata` into the PUT as `x-amz-meta-*` and
echoes back what it signed (the app must send exactly those headers on the PUT
or S3 rejects it, hence the echo). `stat` returns the object's user metadata.
Older servers omit `metadata` → client falls back to the body-GET path. Logic:
`donut-sync/src/sync.rs` (`presign_upload`, `stat`).

The server's HTTP API (routes, JSON shapes, error bodies, status codes, the SSE
framing) is a public contract: self-hosters pull the latest image, and older
apps keep talking to it. Change it only on purpose, together with the clients.

## Team roles and the activity log

- A `launcher` seat opens the team's profiles and keeps what a session changes, never the team's
  settings. The sync server enforces it (`LAUNCHER_WRITABLE` in `donut-sync/src/sync.rs`: only a profile's
  `files/` and `manifest.json`); the app mirrors it so an edit never appears and then reverts.
- `team_roles.rs` lists every Tauri command and MCP tool that changes team data (profiles,
  proxies, groups, VPNs, extensions, templates, statuses). A new command or tool of that kind goes
  in the list; the tests check every name is registered. On a launcher seat the sync engine takes
  the team's copy of every setting and skips its own uploads and deletes of them.
- `team_activity::record` notes a person's edit of a synced entity, next to the `updated_at` bump.
  Only a team seat with team collaboration reports; names leave the app only when E2E encryption
  is off. Launches, stops and membership are written by the cloud itself, not reported.

## License and attribution

JFT Browser is a derivative of Donut Browser (Copyright (C) 2025 zhom@github) under the GNU AGPL-3.0. It must stay AGPL-3.0, server components (`jft-server`, `donut-sync` and any future admin panel) included, and its users, including those who reach a modified server over a network, must be able to get the corresponding source (`branding::SOURCE_URL`, `JFT_SOURCE_URL`). Keep the upstream copyright notices, the `LICENSE` file and the attribution to Donut Browser (About dialog, `README.md`, `docs/LICENSES.md`). Do not use the Donut name or logo as JFT's own branding.

Third-party proprietary components keep their own terms. Wayfern (the vendor's Chromium fork) is used only as its vendor ships it: never patch, stub out or bypass its token, rate limits, terms acceptance or any other check the binary or upstream code makes, and do not make JFT-only features depend on doing so. Use the open Chromium engine for anything JFT needs beyond what Wayfern's terms allow.
