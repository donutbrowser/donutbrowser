<div align="center">
  <img src="assets/logo.png" alt="Donut Browser logo" width="120">
  <h1>Donut Browser</h1>
  <p>
    The open source anti-detect browser for macOS, Windows and Linux.<br>
    Unlimited browser profiles, each with its own fingerprint, cookies and proxy.
  </p>
  <p>
    <a href="https://github.com/donutbrowser/donutbrowser/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/donutbrowser/donutbrowser?label=release"></a>
    <a href="https://github.com/donutbrowser/donutbrowser/releases"><img alt="Total downloads" src="https://img.shields.io/github/downloads/donutbrowser/donutbrowser/total?label=downloads"></a>
    <a href="https://github.com/donutbrowser/donutbrowser/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/donutbrowser/donutbrowser?label=stars"></a>
    <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
  </p>
  <p>
    <a href="#install">Install</a> ·
    <a href="#features">Features</a> ·
    <a href="#automation-and-ai-agents">Automation</a> ·
    <a href="#privacy">Privacy</a> ·
    <a href="https://donutbrowser.com/docs/quickstart">Docs</a> ·
    <a href="https://donutbrowser.com">Website</a>
  </p>
</div>

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="public/clips/welcome-dark.webp">
  <img alt="The profile list of Donut Browser. Five profiles start one after the other, and each row shows its status, its proxy location and its live traffic." src="public/clips/welcome-light.webp" width="100%">
</picture>
</p>

Websites link accounts that come from the same device, and then one ban can take all of them. In Donut Browser, each account runs in its own profile, and each profile looks like a different device to websites. The fingerprints come from [Wayfern](https://wayfern.com), a Chromium fork that sets them in the engine, with no scripts on the page.

## Install

Donut runs on Apple Silicon Macs, on Windows and on Linux. Open your system for its downloads and install commands. Nightly builds of `main` are in the [releases](https://github.com/donutbrowser/donutbrowser/releases).

<!-- downloads-version-start -->
Version 0.38.0. Check a download against [SHA256SUMS.txt](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/SHA256SUMS.txt).
<!-- downloads-version-end -->

<details>
<summary><b>macOS</b> (Apple Silicon)</summary>

<!-- downloads-macos-start -->
| Package | Apple Silicon |
|---|---|
| DMG | [Donut_0.38.0_aarch64.dmg](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut_0.38.0_aarch64.dmg) |
<!-- downloads-macos-end -->

Open the DMG and drag Donut to Applications, or install it with Homebrew:

```bash
brew install --cask donut
```

Donut looks for a new release every hour, downloads it and asks you to restart. Intel Macs are not supported.

</details>

<details>
<summary><b>Windows</b> (installer or portable)</summary>

<!-- downloads-windows-start -->
| Package | x64 |
|---|---|
| Installer | [Donut_0.38.0_x64-setup.exe](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut_0.38.0_x64-setup.exe) |
| Portable | [Donut_0.38.0_x64-portable.zip](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut_0.38.0_x64-portable.zip) |
<!-- downloads-windows-end -->

#### Installer

Download and start the installer in PowerShell:

```powershell
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
$assets = (irm https://api.github.com/repos/donutbrowser/donutbrowser/releases/latest).assets
$setup = @($assets | ? name -like "*_$arch-setup.exe") + @($assets | ? name -like '*_x64-setup.exe') | select -First 1
curl.exe -fLo "$env:TEMP\$($setup.name)" $setup.browser_download_url; & "$env:TEMP\$($setup.name)"
```

Donut looks for a new release every hour, downloads it and asks you to restart.

#### Portable

Download, unpack and start the portable copy in PowerShell:

```powershell
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
$assets = (irm https://api.github.com/repos/donutbrowser/donutbrowser/releases/latest).assets
$zip = @($assets | ? name -like "*_$arch-portable.zip") + @($assets | ? name -like '*_x64-portable.zip') | select -First 1
curl.exe -fLo "$env:TEMP\$($zip.name)" $zip.browser_download_url; Expand-Archive "$env:TEMP\$($zip.name)" $HOME; & "$HOME\Donut-Portable\Donut.exe"
```

The `Donut-Portable` folder can go anywhere, also on a USB drive. It keeps profiles, logins and settings in its `data` folder and updates itself like the installed app. An update does not change `data`, `cache` or `logs`.

<details>
<summary>Update a portable copy of v0.35.5 or older</summary>

These copies cannot update themselves. Quit Donut and run this in PowerShell with the path of your portable folder:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/donutbrowser/donutbrowser/main/scripts/update-portable.ps1))) -Path "D:\Donut-Portable"
```

Or download [update-portable.ps1](scripts/update-portable.ps1), right-click it and select <kbd>Run with PowerShell</kbd>. It asks for the folder.

</details>

</details>

<details>
<summary><b>Linux</b> (apt, dnf, AppImage, Flatpak, Snap or Nix)</summary>

<!-- downloads-linux-start -->
| Package | x64 | ARM64 |
|---|---|---|
| deb | [Donut_0.38.0_amd64.deb](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut_0.38.0_amd64.deb) | [Donut_0.38.0_arm64.deb](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut_0.38.0_arm64.deb) |
| rpm | [Donut-0.38.0-1.x86_64.rpm](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut-0.38.0-1.x86_64.rpm) | [Donut-0.38.0-1.aarch64.rpm](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut-0.38.0-1.aarch64.rpm) |
| AppImage | [Donut_0.38.0_amd64.AppImage](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut_0.38.0_amd64.AppImage) | [Donut_0.38.0_aarch64.AppImage](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut_0.38.0_aarch64.AppImage) |
| Flatpak | [Donut_0.38.0_x86_64.flatpak](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut_0.38.0_x86_64.flatpak) |  |
| Snap | [Donut_0.38.0_amd64.snap](https://github.com/donutbrowser/donutbrowser/releases/download/v0.38.0/Donut_0.38.0_amd64.snap) |  |
<!-- downloads-linux-end -->

This command selects the right install for your distribution: the apt or dnf repository, or the AppImage.

```bash
curl -fsSL https://donutbrowser.com/install.sh | sh
```

To select the install yourself, open one below. The deb and rpm packages need glibc 2.34 or later.

<details>
<summary>Debian, Ubuntu and Linux Mint</summary>

```bash
echo "deb [trusted=yes] https://repo.donutbrowser.com/deb stable main" | sudo tee /etc/apt/sources.list.d/donutbrowser.list
sudo apt update && sudo apt install donut
```

`sudo apt upgrade` and Software Updater install new releases. The repository uses HTTPS but is not GPG-signed.

</details>

<details>
<summary>Fedora and RHEL</summary>

```bash
sudo tee /etc/yum.repos.d/donutbrowser.repo <<'EOF'
[donutbrowser]
name=Donut Browser
baseurl=https://repo.donutbrowser.com/rpm
enabled=1
gpgcheck=0
EOF
sudo dnf install donut
```

`sudo dnf upgrade` and GNOME Software install new releases. RHEL and its rebuilds can need EPEL for the desktop libraries. The repository uses HTTPS but is not GPG-signed.

</details>

<details>
<summary>AppImage, any distribution</summary>

```bash
curl -fsSL https://donutbrowser.com/install.sh | sh -s -- --appimage
```

This installs Donut for the current user, with a menu entry, and needs no root. The AppImage does not update itself: Donut tells you when a release is out, and the same command updates it. [AppImageUpdate](https://github.com/AppImageCommunity/AppImageUpdate) can also update it.

If an AppImage you downloaded segfaults on launch, install libfuse2 (`sudo apt install libfuse2`, `yay -S libfuse2` or `sudo dnf install fuse-libs`), or run it without FUSE:

```bash
APPIMAGE_EXTRACT_AND_RUN=1 ./Donut_x.x.x_amd64.AppImage
```

If that gives an EGL display error, add `WEBKIT_DISABLE_DMABUF_RENDERER=1` or `GDK_BACKEND=x11` to the command. If it still fails, use the deb or rpm package.

</details>

<details>
<summary>Flatpak (x64)</summary>

```bash
flatpak install --user https://repo.donutbrowser.com/flatpak/com.donutbrowser.DonutBrowser.flatpakref
```

`flatpak update`, GNOME Software and KDE Discover install new releases. To install from GNOME Software or KDE Discover, open [com.donutbrowser.DonutBrowser.flatpakref](https://repo.donutbrowser.com/flatpak/com.donutbrowser.DonutBrowser.flatpakref). The Flatpak cannot change the default browser, so select Donut in your system settings.

</details>

<details>
<summary>Snap (x64)</summary>

```bash
curl -fLo donut.snap "$(curl -fsSL https://api.github.com/repos/donutbrowser/donutbrowser/releases/latest | grep -o 'https://[^"]*_amd64\.snap')"
sudo snap install --dangerous donut.snap
```

A snap installed from a file does not update itself: Donut tells you when a release is out, and the same commands update it. The Snap Store listing, which updates by itself, waits for store review.

The microphone, the camera, the keyring and the process list stay disconnected until you connect them:

```bash
sudo snap connect donutbrowser:audio-record              # microphone
sudo snap connect donutbrowser:camera                    # camera
sudo snap connect donutbrowser:password-manager-service  # keyring, used by profile import
sudo snap connect donutbrowser:system-observe            # process list, used to stop its browsers
```

</details>

<details>
<summary>Nix (x64 and ARM64)</summary>

```bash
nix run github:donutbrowser/donutbrowser#release-start
```

Each run starts the release that the flake on `main` names. Nix looks for a newer flake at most once an hour. Add `--refresh` to look now.

</details>

</details>

## Features

<table>
<tr>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="public/clips/crossOs-dark.webp">
  <img alt="The Create new profile dialog in Donut Browser. The operating system of the fingerprint changes from macOS to Windows." src="public/clips/crossOs-light.webp" width="100%">
</picture>
<br>
<b>A fingerprint for each profile</b>
<br>
Each profile looks like a different device to websites. A profile can report macOS, Windows or Linux on any computer.
</td>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="public/clips/vpn-dark.webp">
  <img alt="A profile row in Donut Browser. The network picker opens, a search finds a WireGuard VPN named Zurich, and the profile gets it." src="public/clips/vpn-light.webp" width="100%">
</picture>
<br>
<b>A proxy or VPN for each profile</b>
<br>
HTTP, HTTPS, HTTP over TLS, SOCKS4, SOCKS5 and Shadowsocks proxies. WireGuard files and VLESS, VMess, Trojan and Hysteria2 links. Only that profile uses the route. [All types and options](https://donutbrowser.com/docs/proxies).
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="public/clips/fingerprintGate-dark.webp">
  <img alt="A launch stops in Donut Browser because the proxy exit is in Tokyo and the fingerprint reports the New York timezone. A button matches the fingerprint to the proxy." src="public/clips/fingerprintGate-light.webp" width="100%">
</picture>
<br>
<b>A check before each launch</b>
<br>
Donut compares the timezone and language of the proxy exit with the fingerprint and stops a mismatch.
</td>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="public/clips/synchronizer-dark.webp">
  <img alt="The Synchronizer dialog in Donut Browser. A click in the leader profile goes to two follower profiles." src="public/clips/synchronizer-light.webp" width="100%">
</picture>
<br>
<b>Many profiles at the same time</b>
<br>
The Synchronizer repeats each click and keystroke of one profile in the profiles that follow it.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="public/clips/automation-dark.webp">
  <img alt="A running profile in Donut Browser shows its debugging port, its WebSocket URL and a Playwright example to copy." src="public/clips/automation-light.webp" width="100%">
</picture>
<br>
<b>Playwright, Puppeteer and Selenium</b>
<br>
Start a profile from the local REST API, then connect to it over the Chrome DevTools Protocol (CDP).
</td>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="public/clips/agent-chat-dark.webp">
  <img alt="The Agent page in Donut Browser. A person writes a task, and the agent does it in a profile while a live view shows the page." src="public/clips/agent-chat-light.webp" width="100%">
</picture>
<br>
<b>AI agents</b>
<br>
Connect Claude, Cursor, Codex or another MCP client, or give a task to the built-in agent. You see each step and can take over.
</td>
</tr>
</table>

| Area | What you get |
|---|---|
| Profiles | Unlimited local profiles, groups, tags, statuses, templates, bulk create, and a trash that keeps a deleted profile for 30 days |
| Fingerprints | Set in the Chromium engine by [Wayfern](https://wayfern.com), with an optional macOS, Windows or Linux identity on any computer |
| Network | A proxy or VPN for each profile, a connection check with exit IP, country, latency and UDP, and a setting that blocks a launch with no proxy or VPN |
| Ad blocking | A DNS blocklist for each profile that stops ads, trackers and malware domains |
| Accounts | Cookie import and export, 2FA codes kept with the profile, and extension groups shared by many profiles |
| Import | Bring cookies, logins and extensions from Chrome, Edge, Brave or another Chromium browser |
| Default browser | Each link from another app asks which profile opens it |
| Sync and teams | Optional sync of profiles, proxies and groups between devices, through Donut cloud or your own server, and team profiles that lock while a member uses them |
| Keyboard | A command palette on <kbd>Ctrl</kbd>/<kbd>⌘</kbd> <kbd>K</kbd>, a shortcut for each page, and search by field such as `tag:work` |
| Languages | English, German, Spanish, French, Japanese, Korean, Portuguese, Russian, Turkish, Ukrainian, Vietnamese and Chinese |

## Automation and AI agents

The local REST API on `127.0.0.1:10108` lists, creates and configures profiles. With a paid plan it also starts and stops them, and each started profile gives a CDP endpoint:

```ts
import { chromium } from "playwright";

const browser = await chromium.connectOverCDP("http://127.0.0.1:9222"); // the port of the profile
const page = browser.contexts()[0].pages()[0];
await page.goto("https://example.com");
```

AI agents connect over the [Model Context Protocol](https://modelcontextprotocol.io) (MCP). Donut shows what each agent does, lets it ask you a question, and lets you take over a profile and give it back.

> [!NOTE]
> Profile management through the API is free. Browser automation, remote MCP and the built-in agent need a paid plan.

Guides: [quickstart](https://donutbrowser.com/docs/quickstart), [Playwright with Wayfern](https://donutbrowser.com/docs/wayfern), [MCP](https://donutbrowser.com/docs/mcp). Clients for the REST API: [Python](sdk/python) and [Node.js](sdk/node).

## Privacy

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="public/clips/selfHostedSync-dark.webp">
  <img alt="The sync settings of Donut Browser. A self-hosted donut-sync server URL and token are saved, and the connection test passes." src="public/clips/selfHostedSync-light.webp" width="100%">
</picture>

- No account is necessary. Profiles, cookies, logins and history stay on your computer.
- The app sends no telemetry and no analytics.
- A profile can have a password, which encrypts it on disk, or be ephemeral, which leaves no data when it closes.
- Page translation runs on your computer. Donut downloads the language from Mozilla, and the text of the page goes nowhere.
- Sync is optional. With an end-to-end password, the server stores only ciphertext.
- You can [host the sync server yourself](https://donutbrowser.com/docs/self-hosting) with Docker, free of charge.
- The source is open under AGPL-3.0.

## Contributing

Donut Browser is built by the people who use it, and plenty of the most useful help involves no code at all.

- Tell other people about Donut. Word of mouth is how most users find the project, so talking about it is a real contribution.
- Report bugs and request features in [GitHub Issues](https://github.com/donutbrowser/donutbrowser/issues).
- Answer questions in [GitHub Discussions](https://github.com/donutbrowser/donutbrowser/discussions).
- Fix and improve translations in `src/i18n/locales`.
- Write code. Start with [CONTRIBUTING.md](CONTRIBUTING.md).
- Star the repo so more people see it.

## Star History

<a href="https://gitdebt.com/donutbrowser/donutbrowser?ref=readme">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.gitdebt.com/api/repos/donutbrowser/donutbrowser/chart.svg?theme=dark&animate=1" />
    <img alt="Cumulative GitHub stars for donutbrowser/donutbrowser over time" src="https://api.gitdebt.com/api/repos/donutbrowser/donutbrowser/chart.svg?theme=light&animate=1" />
  </picture>
</a>

## Contributors

<a href="https://gitdebt.com/donutbrowser/donutbrowser?ref=readme">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.gitdebt.com/api/repos/donutbrowser/donutbrowser/stats/contributors.svg?theme=dark&animate=1" />
    <img alt="Everyone who has landed commits in donutbrowser/donutbrowser, ranked by commit count" src="https://api.gitdebt.com/api/repos/donutbrowser/donutbrowser/stats/contributors.svg?theme=light&animate=1" />
  </picture>
</a>

## Contact

For urgent questions or security vulnerability reports, email [contact@donutbrowser.com](mailto:contact@donutbrowser.com).

## License

This project is licensed under the AGPL-3.0 License. See the [LICENSE](LICENSE) file for details.
