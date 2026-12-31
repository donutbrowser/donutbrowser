# Changelog


## v0.39.0 (2026-12-31)

### Features

- agent, grid, chains
- credits in the SDKs
- clean up deleted files
- alerts, translation UI
- page translation engine
- profiles from a table
- shared exit IP warning
- opened tabs, site check
- agent drag, safer reads
- rules for team members
- quic through the proxy
- team rules in sync
- faster sync, team locks
- checked sync writes
- sync change index
- follow manifest objects
- hold at a point
- rich profile notes
- app icon badges
- more palette commands
- livelier rail logo
- smarter issue triage
- Windows ARM64 support

### Bug Fixes

- secrets per credential
- stale group after a move
- waits end on a dialog
- settings edit under lock
- clip scripts
- patched zbus 5.19.1
- keep terms acceptance
- plainer app copy
- lost launch clicks
- silent audio freeze
- unpack off the runtime
- name unreadable profiles
- keep proxy on clock jump
- clip mock requests
- false template log
- lossless profile sync
- sync server overload
- keep terms on update
- end the pull loop
- list framed controls
- keep agent requests
- scratch browser OS
- typing after navigation
- press_key modifier case
- remote wait after upload
- scratch browser profile
- announce VPN changes
- keep newly synced files

### Refactoring

- drop unused command
- narrow exports

### Documentation

- shorter README
- translation, licenses
- shared exit module
- drop duplicate rules
- quic sessions in map
- allow push
- download dropdowns
- update CHANGELOG.md and README.md for v0.38.0 [skip ci] (#738)
- install per system

### Maintenance

- chore: version bump
- ci: approved release notes
- test: agent, grid and chains
- ci: complete release files
- ci: actionlint knows queue
- ci: keep every run on main
- ci: exempt the owner
- ci: contributor agreement
- test: short path on the disk
- test: sessions on the disk
- test: ask again at app start
- chore: drop zbus exception
- test: launch a table profile
- build: one Windows manifest
- test: parse shared exit error
- test: wait for the card
- test: keep display awake
- chore: update dependencies
- test: match removed parts
- test: class folder command
- test: cover team rules
- chore: ui polish
- chore: update dependencies
- test: steady welcome layout
- chore: update dependencies
- ci: attach MCP tool list
- chore: update licenses
- ci: cache Docker only on main
- ci: lint triage file changes
- ci: scope release notes token
- ci: scan sync deps on release
- ci: fix PR change filter
- ci: skip nightly for docs
- ci: drop duplicate main runs
- chore: newer dependencies
- chore: update dependencies
- chore: update flake.nix for v0.38.0 [skip ci] (#739)

### Other

- style: fix lint warnings


## v0.38.0 (2026-12-12)

### Features

- extract items by schema
- save downloads, DNS
- agent redact, fetch
- agent jobs, activity
- agent transfers, tabs

### Bug Fixes

- say why items failed

### Maintenance

- chore: version bump
- test: two analytics domains
- test: UDP and DNS counts
- chore: update flake.nix for v0.37.3 [skip ci] (#734)


## v0.37.3 (2026-12-10)

### Features

- UDP via HTTP proxies

### Bug Fixes

- resume slow downloads
- Linux Wayfern installs
- renew sync tokens
- no flicker on launch
- pace failing UDP reads
- normal worker priority

### Maintenance

- chore: version bump
- test: Linux launch args check
- chore: update flake.nix for v0.37.2 [skip ci] (#731)


## v0.37.2 (2026-12-08)

### Features

- live view of windows
- UDP probe sends STUN
- MCP VPN, sync limit
- reinstall bad Wayfern

### Bug Fixes

- narrow local API CORS
- scope limited deletes
- random keys in vpn tests
- device on duplicate
- serde_json advisories
- no nightly downgrade
- WireGuard key paste
- locale from VPN exit
- lease cookie imports
- redownload broken builds
- whole Wayfern installs

### Performance

- profiles table scroll
- lists with 1000 rows
- wake tunnel on datagram

### Maintenance

- test: steady 413 check
- test: ipv6 http upstream
- chore: version bump
- test: steady e2e waits
- ci: publish to Snap Store
- ci: self-hosted Flatpak repo
- chore: update flake.nix for v0.37.1 [skip ci] (#728)


## v0.37.1 (2026-12-06)

### Features

- New menu, bulk, reorder

### Bug Fixes

- vpn speed and keys
- reset bad table file
- clip demo commands
- terms skip old builds
- create on newer build

### Documentation

- list all proxy types

### Maintenance

- chore: version bump
- chore: update dependencies
- chore: update flake.nix for v0.37.0 [skip ci] (#715)


## v0.37.0 (2026-12-04)

### Features

- AmneziaWG VPN support
- alerts, click_at tool
- paid-only credits
- drop wayfern mirrors
- require Wayfern 158
- zoom agent clips
- on-point triage bot
- agentic v2
- MCP cloud sync tools
- UX review fixes
- screen size picker
- mcp download tools
- cloud update notice
- agent templates
- tip recordings
- agent page refresh
- sync agent chats
- profile QoL
- chat routines and runs
- show profile window
- one device per profile
- profile sync leases
- feedback profile picker
- exit location at mint
- engine restart error
- agent chat
- engine error texts
- site data repair
- sleek agent run view
- unseal and review fixes
- sealed part uploads
- agent tasks UI
- agent task backend
- agent entitlement flag
- verify-at-rest command

### Bug Fixes

- remove old browsers
- skip file manifests
- load edited profiles
- webrtc exit on api runs
- release stale help holds
- serialize generations
- mcp extension results
- tab tools on cloud
- launch args and feedback
- ask status, take no seat
- public udp name targets
- keep wpm parameter
- small macOS RAM disk
- coach mark under toast
- windows zip extraction
- triage files in temp dir
- code scanning alerts
- slow proxy launch check
- keep agent page socket
- publish sync mode change
- bypass rules and links
- show proxy bypass rules
- renew refused token
- root layout in CSS
- use shipped dialog hook
- agent workflow audit
- clippy 1.100 lints
- keep edits made mid-sync
- keep languages draft
- agent table fits narrow
- main exit language
- dial default proxy port
- reclaim taken dialogs
- remote dialogs and rest
- mcp dialogs and typing
- ipv6-only exit lookup
- code scanning alerts
- sync extension file
- previews, eye, engine
- show API proxy checks
- no launch while pulling
- pull profile at launch
- cookie key diagnostics
- drop unfinished chat
- codeql alerts
- name failed rewrite step
- sync site data repair
- second at-rest review
- count retry credits
- agent panel layout
- keep migrated mtimes

### Refactoring

- drop dead builders
- drop built-in flags
- drop no-op flags
- drop app proxy

### Performance

- drop regex from proxy
- trim crate features
- split rare pages off
- drop square flag set
- resumable backstop

### Documentation

- plain API comments
- plain backend comments
- plain launcher comments
- plain public text
- trim touched comments
- reword QUIC comments
- rewrite README
- add page_dialog module
- agent and at-rest map
- update CHANGELOG.md and README.md for v0.36.0 [skip ci] (#695)

### Maintenance

- chore: version bump
- test: terms stand-in for e2e
- test: e2e terms stub
- ci: time out hung apt mirrors
- test: drop stderr flag check
- test: extension worker lookup
- chore: update dependencies
- chore: update dependencies
- chore: update paste note
- chore: quiet Vite build
- chore: regenerate licenses
- build: fat LTO for sync
- build: fat LTO, strip, rlib
- chore: drop unused crates
- ci: audit fixes
- chore: drop unused JS deps
- build: move to Vite
- test: alert on load in .82
- test: picker and downloads
- test: allow 1px dialog edge
- chore: update dependencies
- test: accept if-match stores
- test: chat E2E evidence
- test: retry storage 5xx
- test: agent run e2e
- chore: update flake.nix for v0.36.0 [skip ci] (#696)
- test: agent e2e coverage

### Other

- style: format browser test
- style: plain profile names


## v0.36.0 (2026-11-01)

### Features

- press and hold act
- Wayfern rebuild updates
- portable update script
- portable self-update
- proxy for app traffic
- MCP tool annotations
- host-arch Wayfern pick
- rust sync server

### Bug Fixes

- primary device message
- metainfo app version
- slow Wayfern downloads
- end unused RAM host
- arm Wayfern falls to x64
- watch a launch at once
- drop user ids from logs
- https for DONUT_API_URL
- scrollbar over snippets
- Bluetooth usage string
- AppImage Wayland libs
- clean up after exits

### Documentation

- linux e2e display
- rust sync server

### Maintenance

- chore: update dependencies
- chore: update dependencies
- chore: version bump
- test: rebuild update proofs
- test: linux arm64 pick
- build: bump Rust crates
- build: newer sync images
- build: unpin npm deps
- chore: ignore block-buffer
- test: read committed color
- test: Linux e2e on Xvfb
- test: e2e Wayfern dir fixture
- chore: keep Xray 26.3.27
- chore: regenerate licenses
- chore: update dependencies
- chore: drop dependabot
- chore: update flake.nix for v0.35.5 [skip ci] (#689)


## v0.35.5 (2026-10-24)

### Bug Fixes

- remote sync password
- keydown without key
- ipv6 proxy routes

### Maintenance

- chore: version bump
- ci(deps): bump the github-actions group with 5 updates (#686)
- chore: update flake.nix for v0.35.4 [skip ci] (#685)


## v0.35.4 (2026-10-24)

### Bug Fixes

- bump multer
- renew wayfern token
- headless profile folder

### Documentation

- update CHANGELOG.md and README.md for v0.35.3 [skip ci] (#682)

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.35.3 [skip ci] (#683)


## v0.35.3 (2026-10-23)

### Features

- cookie bot exit check

### Bug Fixes

- pull remote work

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.35.2 [skip ci] (#680)


## v0.35.2 (2026-10-23)

### Features

- hourly update check

### Bug Fixes

- bump ctutils
- legacy daemon cleanup
- AI model fallback
- AppImage metadata

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.35.1 [skip ci] (#677)


## v0.35.1 (2026-10-23)

### Features

- link and create dialogs

### Bug Fixes

- close_tab waits for tab
- agent page perception
- anonymous agent feedback
- Linux default browser
- AppImage desktop file
- resize warning text

### Documentation

- revert README visuals

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.35.0 [skip ci] (#675)


## v0.35.0 (2026-10-21)

### Features

- agent triage
- facts and worker logs
- update notice for all
- anchored sync clicks
- new About and egg
- send account plan
- Windows RAM profiles
- audit UI and trash
- MCP forms and capture
- coach-mark tips
- ux rework
- settings and sounds

### Bug Fixes

- feedback logs wording
- rustls-webpki 0.103.16
- 60 s sidecar limit
- re-pin deep-link 2.6.1
- sync build on Windows
- one font app-wide
- parallel proxy dialing
- tip returns to its row
- MCP key copy and refresh
- explain stale plan token
- smooth donut lab
- real monospace font
- tips follow scroll
- longer Xray start wait
- pick exact locator match
- opaque donut lab
- verify MCP typing
- stop wait on helper exit
- launch waits time out
- short session id in log
- stale translations
- pin deep-link 2.6.1
- e2e sidecar copy
- popup exit and capture
- ephemeral CDP attach
- refuse before spawn
- cross-OS message
- plan check without token
- profile data and launch
- Pro fingerprint view
- e2e sidecar copy
- locator and perception
- key files, linux routing

### Performance

- faster backend

### Documentation

- README visuals
- remote platform wording

### Maintenance

- chore: version bump
- ci(deps): bump the github-actions group with 3 updates (#671)
- build: switch to tsrs
- ci: free model for AI jobs
- ci: check model findings
- test: capture the tab fetch
- ci: free i18n review model
- chore: drop Widevine switch
- test: opened-tab capture
- chore: update dependencies
- build: designed macOS DMG
- ci(deps): bump the github-actions group with 7 updates
- chore: move repo to org
- chore: update flake.nix for v0.34.0 [skip ci] (#666)

### Other

- deps(rust)(deps): bump tauri-plugin-deep-link (#672)
- style: format font fallback
- revert: capture attach wait
- deps(rust)(deps): bump the rust-dependencies group
- deps(deps): bump the frontend-dependencies group with 109 updates (#668)


## v0.34.0 (2026-10-15)

### Features

- own sync server
- agent takeover, batches
- IndexedDB transfer
- restore points
- group access, notices
- faster MCP browsing
- team roles and log
- scheduled recipes
- SDK for new routes
- Local Storage transfer
- leaner MCP and clients
- interface sounds
- profile templates
- bulk edit profiles
- 2FA codes per profile
- profile start pages
- proxy change-IP link
- profile statuses
- per-profile DNS server
- cross-OS profile sync

### Bug Fixes

- rpm duplicate sidecar
- stream tar.xz extraction
- zero cookies before run
- update rustls
- read profile fingerprints
- clippy as_chunks lint
- drop serde_yaml
- keep camera file set
- edits never block launch
- bundle fonts
- keep timer throttling
- cache CLDR, steady tests
- clone keeps source OS
- read any os_crypt format

### Refactoring

- cleanup
- cleanup
- proxy lifecycle management

### Performance

- end clicks without load

### Documentation

- drop macOS Intel

### Maintenance

- chore: version bump
- test: isolate sync password
- test: link e2e on windows
- test: tauri-wd 0.2.2
- test: linux sandbox flags
- ci: drop macOS Intel builds
- chore: git rm
- chore: linting
- chore: log proxy start steps
- chore: cleanup
- ci(deps): bump the github-actions group with 6 updates
- chore: update flake.nix for v0.33.0 [skip ci] (#652)

### Other

- style: soft profile dialog
- deps(rust)(deps): bump the rust-dependencies group (#656)
- deps(deps): bump the frontend-dependencies group with 80 updates (#655)


## v0.33.0 (2026-10-09)

### Features

- add ability to provide feedback

### Refactoring

- better logs

### Maintenance

- chore: ci
- chore: version bump
- chore: update flake.nix for v0.32.0 [skip ci] (#647)

### Other

- style: cleanup


## v0.32.0 (2026-10-07)

### Features

- support vmess, trojan, and hysteria2

### Refactoring

- rework wayfern auth
- cleanup
- cleanup
- adapt recipes to remote mcp

### Maintenance

- chore: version bump
- chore: ci
- ci(deps): bump anomalyco/opencode/github (#639)
- chore: update flake.nix for v0.31.3 [skip ci] (#638)

### Other

- style: more consistent style across pages
- deps(deps): bump the frontend-dependencies group with 8 updates
- deps(rust)(deps): bump the rust-dependencies group across 1 directory with 57 updates
- deps(deps): bump the frontend-dependencies group with 9 updates (#640)


## v0.31.3 (2026-10-03)

### Features

- flatpak and snap support
- german translation
- privacy settings

### Bug Fixes

- flake next build
- settings bar fade
- unused static on linux and macos
- flake build
- donut-sync test storage
- windows e2e harness
- windows path handling
- first browser download stuck at 0%
- windows default browser detection

### Refactoring

- cleanup
- cleanup
- use std LazyLock

### Maintenance

- chore: linting
- chore: linting
- chore: linting
- ci(deps): bump the github-actions group with 3 updates
- chore: linting
- chore: pnpm self-update
- ci(deps): bump the github-actions group across 1 directory with 2 updates
- ci: test flatpak in release runs
- chore: keep shadowsocks below 1.25
- ci: attach flatpak and snap to releases
- ci: hold back breaking majors
- ci: fix snap smoke test
- test: fix schedule e2e race
- ci: fix linux packages cache
- chore: sync e2e lockfile
- chore: fix node deprecation warning
- chore: cleanup
- ci: cleanup
- chore: update dependencies
- test: cleanup
- chore: update flake.nix for v0.31.2 [skip ci] (#623)

### Other

- deps(deps): bump the frontend-dependencies group with 67 updates (#635)
- deps(rust)(deps): bump the rust-dependencies group (#630)


## v0.31.2 (2026-09-23)

### Bug Fixes

- prevent lock of old profiles
- cache empty team scope
- explain device refusal over mcp

### Documentation

- update CHANGELOG.md and README.md for v0.31.1 [skip ci] (#616)

### Maintenance

- chore: bump tauri-wd
- chore: bump tauri-wd
- chore: update flake.nix for v0.31.1 [skip ci] (#617)


## v0.31.1 (2026-09-23)

### Refactoring

- cleanup

### Maintenance

- chore: nixpack version bump
- chore: update flake.nix for v0.31.0 [skip ci] (#615)


## v0.31.0 (2026-09-22)

### Features

- add tips

### Refactoring

- cleanup
- cleanup
- cleanup
- cleanup
- cleanup

### Maintenance

- chore: version bump
- chore: ci
- chore: linting
- chore: linting
- chore: update dependencies
- ci(deps): bump the github-actions group with 6 updates
- ci(deps): bump the github-actions group with 2 updates (#607)
- ci(deps): bump the github-actions group with 2 updates (#599)
- ci(deps): bump anomalyco/opencode/github in the github-actions group (#593)
- chore: update flake.nix for v0.30.0 [skip ci] (#591)

### Other

- deps(rust)(deps): bump the rust-dependencies group
- deps(deps): bump the frontend-dependencies group across 1 directory with 150 updates
- deps(deps): bump next from 16.3.2 to 16.3.3 (#603)
- deps(rust)(deps): bump the rust-dependencies group (#600)


## v0.30.0 (2026-08-27)

### Features

- verify checksum for wayfern

### Refactoring

- cleanup
- better cookie import experience
- table style unification
- confirmation button for profile-regeneration

### Documentation

- update CHANGELOG.md and README.md for v0.29.6 [skip ci] (#575)

### Maintenance

- chore: linting
- test: better sync coverage
- chore: update flake.nix for v0.29.6 [skip ci] (#576)
- ci(deps): bump the github-actions group with 5 updates

### Other

- style: copy


## v0.29.6 (2026-08-24)

### Refactoring

- cleanup

### Documentation

- readme
- switch to svg

### Maintenance

- chore: linting
- chore: version bump
- chore: linting
- test: integration cleanup
- chore: switch to gitdebt
- chore: update flake.nix for v0.29.5 [skip ci] (#563)


## v0.29.5 (2026-08-16)

### Features

- extension export via api

### Refactoring

- better proxy clipboard autofill
- improve ephemeral ux
- store logs and window state inside portable build

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.29.4 [skip ci] (#561)


## v0.29.4 (2026-08-15)

### Refactoring

- cleanup

### Documentation

- update CHANGELOG.md and README.md for v0.29.3 [skip ci] (#556)

### Maintenance

- chore: version bump
- ci(deps): bump the github-actions group with 4 updates (#559)
- chore: update flake.nix for v0.29.3 [skip ci] (#557)


## v0.29.3 (2026-08-12)

### Refactoring

- minor improvement

### Maintenance

- chore: update pnpm
- chore: version bump
- chore: update flake.nix for v0.29.2 [skip ci] (#552)


## v0.29.2 (2026-08-10)

### Refactoring

- cleanup sync
- profile imports

### Maintenance

- chore: linting
- chore: version bump
- chore: linting
- chore: update flake.nix for v0.29.1 [skip ci] (#546)


## v0.29.1 (2026-08-08)

### Bug Fixes

- prevent settings page from crashing on some systems

### Refactoring

- update logic and locks around vpn extensions

### Maintenance

- chore: linting
- chore: update pnpm
- chore: switch to ai-inference v3 and fail workflows on 410
- chore: version bump
- chore: update flake.nix for v0.29.0 [skip ci] (#542)


## v0.29.0 (2026-08-08)

### Features

- prevent launch with inconsistent geodata
- cookie bot
- remote sessions
- xray support
- mass import via gui, api, and mcp
- add Turkish (tr) language support

### Bug Fixes

- properly handle x-amz-meta-updated-at
- improve UI interactions and page consistency

### Refactoring

- cleanup
- cleanup
- improve proxy lifetime management
- cleanup
- remote cleanup
- cleanup cloud sync
- cleanup
- harden tests
- block windows app update if the browser is running
- ui refresh

### Documentation

- update CHANGELOG.md and README.md for v0.29.0 [skip ci] (#539)
- contrib-readme-action has updated readme
- contrib-readme-action has updated readme

### Maintenance

- chore: version bump
- ci(deps): bump the github-actions group with 3 updates (#538)
- chore: linting
- chore: linting
- chore: linting
- chore: ci
- chore: upload sidecars to cdn
- chore: linting
- ci(deps): bump the github-actions group with 4 updates
- chore: linting
- chore: disable e2e in ci
- chore: linting
- chore: linting
- chore: ai compliance
- chore: linting
- ci(deps): bump the github-actions group across 1 directory with 3 updates (#514)
- chore: linting
- chore: linting
- chore: add cross-platform webdriver tests
- ci(deps): bump the github-actions group with 2 updates
- chore: update flake.nix for v0.28.2 [skip ci] (#501)

### Other

- deps(deps): bump next from 16.2.10 to 16.2.11 (#515)
- refactors: animations cleanup
- restore settings redirect
- fix group create translation key


## v0.29.0 (2026-08-08)

### Features

- prevent launch with inconsistent geodata
- cookie bot
- remote sessions
- xray support
- mass import via gui, api, and mcp
- add Turkish (tr) language support

### Bug Fixes

- properly handle x-amz-meta-updated-at
- improve UI interactions and page consistency

### Refactoring

- cleanup
- cleanup
- improve proxy lifetime management
- cleanup
- remote cleanup
- cleanup cloud sync
- cleanup
- harden tests
- block windows app update if the browser is running
- ui refresh

### Documentation

- contrib-readme-action has updated readme
- contrib-readme-action has updated readme

### Maintenance

- ci(deps): bump the github-actions group with 3 updates (#538)
- chore: linting
- chore: linting
- chore: linting
- chore: ci
- chore: upload sidecars to cdn
- chore: linting
- ci(deps): bump the github-actions group with 4 updates
- chore: linting
- chore: disable e2e in ci
- chore: linting
- chore: linting
- chore: ai compliance
- chore: linting
- ci(deps): bump the github-actions group across 1 directory with 3 updates (#514)
- chore: linting
- chore: linting
- chore: add cross-platform webdriver tests
- ci(deps): bump the github-actions group with 2 updates
- chore: update flake.nix for v0.28.2 [skip ci] (#501)

### Other

- deps(deps): bump next from 16.2.10 to 16.2.11 (#515)
- refactors: animations cleanup
- restore settings redirect
- fix group create translation key


## v0.28.2 (2026-07-12)

### Features

- sha256 checksum for self-updates
- progress bar for extraction

### Bug Fixes

- properly handle location spoofing for socks5 proxies

### Refactoring

- api cleanup

### Maintenance

- chore: version bump
- chore: linting
- ci(deps): bump the github-actions group with 2 updates
- chore: update flake.nix for v0.28.1 [skip ci] (#493)


## v0.28.1 (2026-07-09)

### Refactoring

- do not use system proxy on windows

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.28.0 [skip ci] (#490)


## v0.28.0 (2026-07-08)

### Features

- ipv6 support for wireguard
- per-profile window color with id-derived default
- emit extension sync-status events

### Bug Fixes

- background status/update loop and window-color command
- sync engine correctness and manifest traversal guard
- replace create-profile Back button with Close
- don't start window drag on interactive controls
- self-reap proxy worker off-runtime and redact upstream creds in logs
- resolve VPN SOCKS5 domain CONNECT requests through the tunnel
- persist imported session cookies so logins survive relaunch

### Refactoring

- handle newer wayfern versions
- fully deprecate camoufox
- cleanup
- better handling of unstable connection during asset downloads
- backend-authoritative team scope and config/input hardening

### Documentation

- readme
- agents

### Maintenance

- chore: version bump
- chore: rename macos artifacts in ci
- chore: lint
- chore: copy
- chore: linux ci
- chore: update dependencies
- chore: migrate biome config and exclude build dirs
- ci(deps): bump the github-actions group with 6 updates
- ci(deps): bump anomalyco/opencode/github in the github-actions group (#480)
- chore: update flake.nix for v0.27.1 [skip ci] (#464)

### Other

- security: restrict secret files to owner-only (0600)


## v0.27.1 (2026-06-24)

### Features

- profile sorting
- batch profile launch/stop for paid users

### Bug Fixes

- prevent stale sse token refresh
- properly handle cmd
- make SOCKS5 upstream username/password authentication reliable

### Refactoring

- improve location info generation for fresh profiles
- improve profile creation api invalid 'browser' handling
- cleanup
- bound proxy connection
- add robust proxy lifecycle management"

### Documentation

- cleanup
- contrib-readme-action has updated readme
- contributions

### Maintenance

- chore: version bump
- chore: dependency update
- ci(deps): bump the github-actions group with 3 updates
- chore: update flake.nix for v0.27.0 [skip ci] (#448)

### Other

- style: improve responsiveness
- style: interactive elements consistently have cursor pointer


## v0.27.0 (2026-06-17)

### Features

- amek window resizable

### Refactoring

- better tray icon
- simplify socks connection
- switch local proxy from http to socks

### Documentation

- readme
- readme

### Maintenance

- chore: version bump
- ci(deps): bump anomalyco/opencode in the github-actions group (#437)
- chore: update flake.nix for v0.26.0 [skip ci] (#428)


## v0.26.0 (2026-06-08)

### Features

- add cookie export

### Refactoring

- deprecate camoufox
- cleanup

### Maintenance

- chore: version bump
- chore: linting
- ci(deps): bump the github-actions group with 3 updates (#421)
- chore: update flake.nix for v0.25.3 [skip ci] (#417)

### Other

- deps(rust)(deps): bump the rust-dependencies group (#422)


## v0.25.3 (2026-06-03)

### Bug Fixes

- launch wayfern with proper dimensions for mobile devices

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.25.2 [skip ci] (#415)


## v0.25.2 (2026-06-02)

### Refactoring

- cleanup

### Documentation

- update CHANGELOG.md and README.md for v0.25.1 [skip ci] (#412)

### Maintenance

- chore: simplify linux repo publish
- chore: version bump
- chore: copy
- chore: update flake.nix for v0.25.1 [skip ci] (#413)


## v0.25.1 (2026-06-01)

### Maintenance

- chore: version bump
- chore: update issue validation
- chore: cleanup windows ci
- chore: add missing keys


## v0.25.0 (2026-06-01)

Note: created manually due to CI issue

- Onboarding added for new users.
- When closing the window, you can choose to minimize to tray or quit.
- Improved feedback for macOS permission grants.
- Cloud login now opens in your external browser.

## v0.24.4 (2026-05-26)

### Refactoring

- more robust camoufox proxy handling

### Documentation

- update CHANGELOG.md and README.md for v0.24.3 [skip ci] (#382)
- readme

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.24.3 [skip ci] (#383)


## v0.24.3 (2026-05-25)

### Features

- add shortcuts

### Bug Fixes

- track gecko_id for extension groups

### Refactoring

- cleanup
- cleanup, korean translation
- reduce token usage

### Maintenance

- chore: version bump
- chore: linting
- chore: update pnpm
- chore: make telegram releases ai-generated
- chore: workflow cleanup
- ci(deps): bump the github-actions group with 6 updates
- chore: use less tokens
- chore: improve issue validation
- ci(deps): bump the github-actions group across 1 directory with 6 updates
- chore: update flake.nix for v0.24.2 [skip ci] (#370)

### Other

- deps(rust)(deps): bump the rust-dependencies group
- deps(rust)(deps): bump the rust-dependencies group


## v0.24.2 (2026-05-16)

### Features

- more mcp integrations

### Bug Fixes

- camoufox proxy pid connection

### Refactoring

- browser update
- ui cleanup
- cleanup

### Maintenance

- chore: version bump
- chore: cleanup
- chore: update flake.nix for v0.24.1 [skip ci] (#364)


## v0.24.1 (2026-05-12)

### Refactoring

- creation button disaster recovery

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.24.0 [skip ci] (#357)


## v0.24.0 (2026-05-12)

### Features

- support latest camoufox
- full ui refresh

### Bug Fixes

- pass correct parameter for dns list selection

### Refactoring

- better error handling and prevention of creating ephemeral password protected profiles
- ui cleanup
- sync cleanup
- proxy spawn

### Maintenance

- chore: version bump
- chore: update dependencies
- chore: fix telegram notifications
- chore: fix issue validation
- chore: update flake.nix for v0.23.0 [skip ci] (#351)


## v0.23.0 (2026-05-10)

### Features

- password protected profiles
- telegram notifications

### Refactoring

- reduce the number of s3 calls

### Documentation

- remove fossa badge

### Maintenance

- chore: version bump
- chore: logging
- chore: copy
- chore: optimize issue validation
- chore: linting
- ci(deps): bump the github-actions group with 3 updates (#348)
- chore: cleanup issue validation
- chore: update flake.nix for v0.22.7 [skip ci] (#341)

### Other

- deps(rust)(deps): bump the rust-dependencies group (#349)
- deps(rust)(deps): bump tauri from 2.11.0 to 2.11.1 in /src-tauri (#346)
- deps(rust)(deps): bump openssl from 0.10.78 to 0.10.79 in /src-tauri


## v0.22.7 (2026-05-05)

### Refactoring

- cleanup

### Maintenance

- chore: version bump
- chore: copy
- chore: update flake.nix for v0.22.6 [skip ci] (#337)


## v0.22.6 (2026-05-03)

### Features

- vpn manipulation via the api

### Refactoring

- don't block ui on clade check

### Documentation

- update CHANGELOG.md and README.md for v0.22.5 [skip ci] (#327)

### Maintenance

- chore: version bump
- chore: rand bump
- chore: pnpm bump
- ci(deps): bump the github-actions group with 3 updates (#330)
- chore: update flake.nix for v0.22.5 [skip ci] (#328)

### Other

- deps(rust)(deps): bump the rust-dependencies group (#331)


## v0.22.5 (2026-04-29)

### Bug Fixes

- declare libxdo as runtime dependency

### Maintenance

- chore: version bump
- chore: copy
- chore: update flake.nix for v0.22.4 [skip ci] (#324)


## v0.22.4 (2026-04-28)

### Maintenance

- chore: version bump
- chore: i18n
- chore: update flake.nix for v0.22.3 [skip ci] (#321)


## v0.22.3 (2026-04-27)

### Bug Fixes

- correct browser port mapping

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.22.2 [skip ci] (#315)


## v0.22.2 (2026-04-27)

### Refactoring

- cookie management

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.22.1 [skip ci] (#313)


## v0.22.1 (2026-04-27)

### Bug Fixes

- link proper wayfern tos

### Refactoring

- vpn refresh and remove openvpn support

### Documentation

- update CHANGELOG.md and README.md for v0.22.0 [skip ci] (#306)

### Maintenance

- chore: version bump
- chore: linting
- chore: audit
- chore: update flake.nix for v0.22.0 [skip ci] (#307)

### Other

- deps(rust)(deps): bump the rust-dependencies group across 1 directory with 34 updates (#305)


## v0.22.0 (2026-04-25)

### Refactoring

- auth and wayfern
- cdp gates cleanup

### Maintenance

- chore: tests
- chore:cargo audit
- chore: version bump
- chore: ignore .claude
- chore: update flake.nix for v0.21.2 [skip ci] (#298)


## v0.21.2 (2026-04-21)

### Bug Fixes

- properly handle headless mode

### Maintenance

- chore: version bump
- chore: update flake.nix for v0.21.1 [skip ci] (#295)


## v0.21.1 (2026-04-19)

### Features

- shadowsocks

### Refactoring

- better cleanup
- proxy cleanup

### Maintenance

- chore: version bump
- chore: linting
- ci(deps): bump the github-actions group with 3 updates
- chore: update flake.nix for v0.21.0 [skip ci] (#289)


## v0.21.0 (2026-04-16)

### Features

- shadowsocks

### Bug Fixes

- vpn config discovery

### Refactoring

- cleanup
- stricter proxy cleanup
- wayfern launch
- better error handling
- self-updates
- x64 performance

### Maintenance

- chore: version bump
- chore: proper formatting
- chore: remove pre-installed aws cli
- chore: update flake.nix for v0.20.4 [skip ci] (#283)

### Other

- deps(rust)(deps): bump rand from 0.10.0 to 0.10.1 in /src-tauri (#285)
- style: button should not become bigger on hover
- style: scrollbars


## v0.20.4 (2026-04-11)

### Refactoring

- vpn
- save port

### Maintenance

- chore: version bump
- chore: linting
- chore: overwrite aws cli
- ci(deps): bump the github-actions group with 3 updates
- chore: update flake.nix for v0.20.3 [skip ci] (#278)

### Other

- style: copy
- deps(rust)(deps): bump the rust-dependencies group
- deps(deps): bump next from 16.2.2 to 16.2.3


## v0.20.3 (2026-04-10)

### Refactoring

- debug wayfern launch

### Maintenance

- chore: version bump
- chore: serialize changelog and flake jobs
- chore: update flake.nix for v0.20.2 [skip ci] (#273)


## v0.20.2 (2026-04-08)

### Maintenance

- chore: version bump
- chore: aws integrity checks
- chore: inject NEXT_PUBLIC_TURNSTILE everywhere
- chore: update flake.nix for v0.20.1 [skip ci] (#272)


## v0.20.1 (2026-04-08)

### Maintenance

- chore: version bump
- chore: normalize r2 endpoint
- chore: pull turnstile public key in frontend at build time
- chore: update flake.nix for v0.20.0 [skip ci] (#270)


## v0.20.0 (2026-04-08)

### Bug Fixes

- cookie copying for wayfern

### Refactoring

- cleanup
- dynamic proxy

### Documentation

- update CHANGELOG.md and README.md for v0.19.0 [skip ci] (#261)

### Maintenance

- chore: version bump
- chore: linting
- chore: linting
- chore: linting
- chore: update flake.nix for v0.19.0 [skip ci] (#262)

### Other

- deps(rust)(deps): bump the rust-dependencies group
- deps(deps): bump the frontend-dependencies group with 19 updates


## v0.19.0 (2026-04-04)

### Features

- captcha on email input
- dns block lists
- portable build

### Bug Fixes

- follow latest MCP spec
- wayfern initial connection on macos doesn't timeout

### Refactoring

- linux auto updates
- more robust vpn handling
- don't allow portable build to be set as the default browser
- show app version in settings

### Documentation

- remove codacy badge
- agents
- contrib-readme-action has updated readme
- update CHANGELOG.md and README.md for v0.18.1 [skip ci]
- cleanup

### Maintenance

- test: simplify
- chore: preserve cargo
- chore: version bump
- chore: linting
- chore: update dependencies
- chore: repo publish workflow
- chore: copy and backlink
- test: serialize
- chore: copy correct file
- chore: linting
- chore: do not provide possible cause
- chore: linting
- chore: linting
- chore: linting
- chore: linting
- ci(deps): bump the github-actions group with 8 updates
- chore: commit doc changes directly and pretty discord notifications
- chore: update flake.nix for v0.18.1 [skip ci]
- chore: fix linting and formatting

### Other

- deps(deps): bump the frontend-dependencies group with 35 updates
- deps(rust)(deps): bump the rust-dependencies group

## v0.18.1 (2026-03-24)

### Refactoring

- run docker workflow on release

### Documentation

- agents.md

### Maintenance

- chore: version bump
- chore: require ai disclosure
- chore: redeploy web on new release
- chore: fix e2e in pr requests
- chore: issues get stale after 30 days
- chore: better issue validation
- chore: update flake.nix for v0.18.0 [skip ci] (#247)

