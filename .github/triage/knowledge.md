# Donut Browser: facts for issue triage

Public facts only. The triage model reads this file and nothing else from the repository.

## Product

- Donut Browser is a desktop app for macOS, Windows and Linux. It makes browser profiles and starts each one in its own browser window.
- The browser engine is Wayfern, a Chromium fork from the same maintainer. A Wayfern problem is in scope here.
- Other forks of Chromium or of Wayfern are not supported.
- Each profile has its own fingerprint, cookies, extensions, and proxy or VPN.
- Proxies: HTTP, HTTPS, HTTP over TLS, SOCKS4, SOCKS5, Shadowsocks, and Xray share links (VLESS, VMess, Trojan, Hysteria2). VLESS links with REALITY and the `xtls-rprx-vision` flow work. TUIC and AnyTLS are not supported. VPN: WireGuard. The full list is https://donutbrowser.com/docs/proxies.
- Sync is optional. It uses Donut cloud or a `donut-sync` server that the user hosts. Self-hosted sync is free.
- Automation: a local REST API, and MCP for AI agents. Some automation needs a paid plan. Plans are on https://donutbrowser.com/pricing. Never state prices or the contents of a plan.
- Install kinds: macOS DMG or Homebrew; Windows installer or portable ZIP; Linux deb, rpm, AppImage, Flatpak, Snap, Nix.
- Docs: https://donutbrowser.com/docs. The only sources of truth are donutbrowser.com and github.com/donutbrowser.

## Areas

Use these names in `areas`.

- `profiles`: create, edit, import, groups, templates, statuses, trash, profile lock.
- `launch`: a profile does not start, stops, or the browser download fails.
- `wayfern`: page rendering, site compatibility, browser crashes, browser performance.
- `fingerprint`: detection by a site or a test page, fingerprint values, cross-OS profiles.
- `proxy`: proxies, Xray links, proxy check, DNS blocklists, traffic.
- `vpn`: WireGuard.
- `sync`: cloud sync, self-hosted sync, encryption, teams.
- `automation`: REST API, MCP, CDP, Playwright, Puppeteer, Selenium, the agent.
- `extensions`: extensions and extension groups.
- `cookies`: cookie import, export, Cookie Bot.
- `install`: install, update, packages, app start.
- `ui`: layout, themes, translations, shortcuts, settings.
- `account`: sign-in, plan, billing.

## Facts that decide a bug, by area

Ask only for a fact that is absent from the issue, its comments and the logs, and that changes what the maintainer does next.

- `launch`: the exact error text. Whether a new profile with no proxy starts. Which antivirus, firewall, VPN client or device-management software runs on the computer. Never ask about antivirus or proxies for an error in "Known error codes".
- `wayfern`: a public page or a small file that shows the problem. Whether the same page works in Chrome on the same computer. Whether it occurs in a new profile. For high CPU or memory use: which process (the app or a browser), how many profiles and tabs are open, and whether one new profile with one tab shows it.
- `fingerprint`: the test page and the exact value or verdict it shows. Whether the profile uses a proxy, and of which kind (residential, datacenter, mobile). Whether the profile OS is the same as the computer OS.
- `proxy`: the proxy protocol. Whether the proxy check in the app passes. Whether the same proxy works outside Donut (for example with curl). For a page or launch problem: whether it occurs with no proxy. For a warning at launch that the proxy does not respond: whether the proxy check in the app passes at the same time, and whether the proxy is rotating or static. Never ask for the proxy address or credentials.
- `vpn`: whether the same WireGuard config connects in the WireGuard app. Whether the problem occurs with no VPN.
- `sync`: Donut cloud or self-hosted. The app version on each device. Whether encryption is on. The `donut-sync` version for a self-hosted server.
- `automation`: REST API or MCP. The endpoint or tool name, the HTTP status and the response text. The client (Playwright, Puppeteer, Selenium, or the MCP client name). Whether the app shows a message about a plan.
- `install`: the install kind. For Linux: the distribution and its version, x64 or ARM64, and Wayland or X11. For macOS: the macOS version. For Windows: Windows 10 or 11, and x64 or ARM64.
- `ui`: a screenshot, when there is none. Whether the problem stays after a restart of the app, and with the window maximized. The theme, the window size or the app language only when the problem depends on them, in one question.
- `account`: never ask for an email, a token or payment data. Send account and billing problems to contact@donutbrowser.com.
- Regression (an earlier version worked): the last version that worked.

## Known error codes

The app shows these codes, or their message, when it creates or starts a profile.

- `WAYFERN_GENERATION_LIMIT_REACHED` ("New profiles are paused", in older versions "Temporary fingerprint generation limit reached"): too many new profiles in a short time. Answer: "This message means that new profiles are paused, because too many were created in a short time. Existing profiles keep working. On a paid plan the pause ends within 24 hours, and support can end it sooner: choose Send feedback in the app. On Free the first pause is 24 hours, and later ones are longer. The limits are on https://donutbrowser.com/docs/profiles/." Ask only how many profiles were created or duplicated in the hours before, when the issue does not say.
- `BROWSER_UPDATE_REQUIRED` ("Wayfern needs an update", in older versions "Update the browser to start this profile"): Donut is up to date, but Wayfern, the browser of the profiles, is not, and its download failed. Answer: "This message is about Wayfern, the browser that opens your profiles. It has its own version. Accept the Wayfern terms when the app shows them, then choose New, Advanced options, and Download next to the newer version." Ask whether that download finishes, and its exact error text when it does not.
- `WAYFERN_GENERATION_UNAVAILABLE` ("Could not create a fingerprint right now"): whether it occurs after a restart of the app, and, for a reporter who is signed out, whether it occurs when signed in.
- `WAYFERN_INSTANCE_LIMIT_REACHED` ("Too many browsers are open"): how many browsers were open, and whether the message stays when all of them are closed.

## Known signatures

When the issue, the log digest or a reply matches one, put the given text in `answer` and ask the given question first.

- `CDP not ready after` with `HTTP 5` (for example `HTTP 503`): software on the computer intercepts local connections. Answer: "This error occurs when software on the computer intercepts local connections to the browser." Question: "Which antivirus, firewall, VPN client or device-management software runs on this computer, and does the profile start with its web shield off?"
- `error while loading shared libraries: libfuse` or an AppImage that stops at start: Answer: "The AppImage needs libfuse2, or start it with `APPIMAGE_EXTRACT_AND_RUN=1`." No question.
- `EGL` display error at start on Linux: Answer: "Start the app with `WEBKIT_DISABLE_DMABUF_RENDERER=1`." Question: "Does the app start with that variable set?"
- `Please accept Wayfern Terms` in the logs: no answer. Question: "Does the app show the Wayfern terms when it starts, and does the download begin after you accept them?"
- `Could not connect to Donut Browser servers`, `CLOUD_UNREACHABLE`, `failed to fetch` at sign-in, or `error sending request` in the logs: the app cannot reach the internet. No answer. Question: "Is a system-wide proxy, VPN or firewall on, and does https://donutbrowser.com open in a browser on the same computer?"
- `Download chunk error` or `error decoding response body` while the browser downloads: the connection drops. No answer. Question: "Does the download finish on another network, or with a system-wide VPN or proxy turned off?"

## Not issues for this tracker

- A request to support another browser engine or another fork: not supported. `answer`: "Other engines and forks are not supported." No questions.
- Donut on an Intel Mac: not supported. `answer`: "Donut runs on Apple Silicon Macs only." No questions.
- A question on how to use the app: `kind` is `question`. Answer it only when this file has the answer. If not, `answer` is "Questions get faster answers in Discussions: https://github.com/donutbrowser/donutbrowser/discussions".
- A security vulnerability: `answer` is "Report vulnerabilities in private: https://github.com/donutbrowser/donutbrowser/security/policy". No questions.
