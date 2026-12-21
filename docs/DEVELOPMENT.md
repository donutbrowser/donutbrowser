# Разработка JFT Browser

## Инструменты

| Инструмент | Версия | Откуда |
| --- | --- | --- |
| Node.js | 26 (`.node-version`) | проверено на v26.7.0 |
| pnpm | 12.30.1 (`packageManager` в `package.json`) | `corepack enable` или `npm i -g pnpm@12.30.1` |
| Rust | stable (проверено на 1.100.1), `rustfmt`, `clippy` | rustup |
| Системные зависимости Tauri 2 | — | <https://v2.tauri.app/start/prerequisites/> |
| PostgreSQL 17 | для тестов `jft-server` | любой способ; нужны `pg_dump`/`pg_restore` 17+ |
| Docker + Compose v2 | для `deploy/` и e2e-тестов `donut-sync` | необязательно |
| `typos`, `shellcheck`, `actionlint`, `zizmor` | для проверок, которые делает CI | Homebrew / пакетный менеджер |

Linux (Ubuntu 22.04+), пакеты, которые ставит CI (`.github/actions/setup-desktop`):

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev libssl-dev build-essential pkg-config file unzip xdg-utils
```

## Исходники

```bash
git clone https://github.com/JFT-git/donutbrowser.git
cd donutbrowser
git switch develop
git remote add upstream https://github.com/donutbrowser/donutbrowser.git
git remote set-url --push upstream DISABLED_NO_PUSH_TO_UPSTREAM
pnpm install
```

Ветки: `develop` — разработка, `main` — то, из чего выпускаются релизы. Слияние
изменений Donut Browser — [UPSTREAM_SYNC.md](UPSTREAM_SYNC.md).

## Команды

| Команда | Что делает |
| --- | --- |
| `pnpm tauri dev` | запуск приложения в режиме разработки: сначала `copy-proxy-binary` (debug-сборка `donut-proxy` + загрузка Xray), затем Vite на `localhost:12341` |
| `pnpm dev` | только фронтенд (Vite), без Rust |
| `pnpm build` | сборка фронтенда в `dist/` (перед ней — генерация инвентаря лицензий) |
| `pnpm copy-proxy-binary` | собрать `donut-proxy` и скачать Xray с проверкой SHA-256 в `src-tauri/binaries/` |
| `pnpm tauri build --bundles app,dmg` | установщики (macOS); Windows — `nsis,msi`, Linux — `deb,appimage` |
| `pnpm tauri build --debug --bundles app` | быстрая debug-сборка `.app` (так проверялась macOS-сборка) |
| `pnpm format` | Biome с исправлениями, `cargo clippy --fix`, `cargo fmt` (`src-tauri`, `donut-sync`) |
| `pnpm lint` | `lint:js` (Biome + `tsrs --noEmit`), `lint:rust` (clippy `-D warnings` + `cargo fmt`), `lint:spell` (typos) |
| `pnpm test` | все JS-наборы, Rust unit- и интеграционные тесты `src-tauri`, unit-тесты `donut-sync`, `test:sync-e2e` |
| `node scripts/jft/rebrand-locales.mjs --check` | в локалях не осталось строк с брендом Donut |
| `pnpm build:sync` | release-сборка `donut-sync` |

`pnpm lint` и `pnpm test` не покрывают `jft-server` — для него см. ниже.

Полный вывод `pnpm test` длинный; удобнее фильтровать:

```bash
pnpm test 2>&1 | grep -E "test result|panicked|FAILED"
```

### Сеть и прокси на машине разработчика

- Встроенный `fetch` Node.js не использует переменные `HTTP_PROXY`/`HTTPS_PROXY`.
  Если интернет доступен только через прокси, загрузка Xray в
  `copy-proxy-binary` (и `test:licenses`) падает. Включите поддержку прокси:

  ```bash
  export NODE_USE_ENV_PROXY=1
  ```

- **macOS с системным HTTP-прокси** (`scutil --proxy` показывает, например,
  `127.0.0.1:62636`): часть сетевых unit-тестов (`connect_udp`, `proxy_udp`,
  `proxy_rotation`, `cdp_target`) получает от него `501 Not Implemented` и падает
  недетерминированно. Каждый такой тест проходит при одиночном запуске:

  ```bash
  cd src-tauri
  cargo test --lib proxy_udp -- --test-threads=1
  ```

  На CI-раннерах системного прокси нет. Подробности — [AUDIT.md](AUDIT.md) §2.

## Тесты

| Что | Команда | Нужно |
| --- | --- | --- |
| JS unit | `bash .github/scripts/run-js-tests.sh` (то же, что в CI) или отдельные `pnpm test:*` | Rust в `PATH` для `test:licenses` |
| Скрипты JFT | `node --test scripts/jft/*.test.mjs .github/scripts/*.test.mjs` | — |
| `src-tauri` unit | `cd src-tauri && cargo test --lib` | сайдкары: `pnpm copy-proxy-binary` |
| `src-tauri` интеграционные | `pnpm test:rust:unit` (lib + `donut_proxy_integration` + `vpn_integration`) | — |
| Изоляция Chromium | `cd src-tauri && cargo test --lib engines::isolation_test -- --ignored --nocapture` | сеть, ~200 МБ ([ENGINES.md](ENGINES.md#тесты)) |
| `donut-sync` unit | `pnpm test:donut-sync` | — |
| `donut-sync` e2e | `docker compose -f donut-sync/docker-compose.yml up -d --wait && (cd donut-sync && cargo test)` | Docker |
| `jft-server` | см. ниже | PostgreSQL 17 |
| SDK | `cd sdk/node && npm test`; `cd sdk/python && pip install -e ".[dev]" && pytest` | Python 3.10+ |
| E2E приложения | `pnpm e2e:smoke`, `e2e:ui`, `e2e:entities`, `e2e:network`, `e2e:integrations`, `e2e:sync`, `e2e:browser` | см. `AGENTS.md`; в CI не запускаются |

`jft-server` (подробно — `jft-server/README.md`):

```bash
initdb -D /tmp/jft-pg/data -U postgres --auth=trust
pg_ctl -D /tmp/jft-pg/data -o "-p 55432 -k /tmp/jft-pg" start
export JFT_TEST_DATABASE_URL="postgres://postgres@localhost:55432/postgres?host=/tmp/jft-pg"
export JFT_TEST_PG_BIN=/opt/homebrew/opt/postgresql@17/bin   # каталог pg_dump/pg_restore 17
cd jft-server
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Каждый тест создаёт собственную базу данных. `tests/donut_sync_e2e.rs` помечен
`#[ignore]` и требует запущенных `donut-sync` и S3 (инструкция — в заголовке файла).

E2E-наборы приложения (`pnpm e2e:*`) требуют драйвера `tauri-wd`, для
`e2e:browser` — `WAYFERN_TEST_TOKEN`, для `e2e:network` — Docker и
резидентных прокси. В JFT они ещё не запускались.

## Git

Сообщение коммита — одна строка `<type>: <summary>` короче 30 символов, без
описания и трейлеров (типы: feat, fix, refactor, perf, test, docs, chore, ci,
build, style, revert). Подробно — `AGENTS.md`.

Хук `pre-commit` (husky) запускает `lint-staged`: Biome для JS/JSON/CSS, typos
для `.md` и исходников, `cargo fmt`/`clippy`/`cargo test --lib` для
изменённых `.rs` в `src-tauri`.

## CI (GitHub Actions)

> [!NOTE]
> Workflows ниже проверены локально `actionlint` 1.7.12, `zizmor` 1.33.1 и
> `shellcheck`, но **ни разу не запускались на GitHub**. Первый запуск может
> выявить ошибки окружения раннеров (например, сборку MSI или AppImage).

| Workflow | Когда | Что делает |
| --- | --- | --- |
| `lint.yml` | PR и push в `main`/`develop`, вызов из `release.yml` | Biome + TypeScript, `rebrand-locales --check`, typos; rustfmt и clippy `src-tauri` на Linux, macOS, Windows; rustfmt и clippy `donut-sync`, `jft-server`; actionlint, zizmor, shellcheck |
| `test.yml` | то же | JS-наборы; `cargo test --lib` `src-tauri` на трёх ОС; `donut-sync` `cargo test --lib`; `jft-server` с сервисом PostgreSQL 17; SDK Node и Python |
| `build-windows.yml` | push в `main`, вручную, из `release.yml` | NSIS `.exe` + MSI (x64), артефакт `jft-windows-x64` |
| `build-macos.yml` | то же | DMG + `.app.zip` для aarch64 и x86_64; подпись и нотаризация при наличии секретов |
| `build-linux.yml` | то же | `.deb` + AppImage (x64) на Ubuntu 22.04 |
| `build-server.yml` | изменения `jft-server/`, `donut-sync/` | release-сборки серверов для Linux x86_64 и arm64 (артефакты) |
| `docker.yml` | изменения серверов (PR, `main`, `develop`), вызов из `release.yml` для тегов | образы `ghcr.io/jft-git/jft-server` и `ghcr.io/jft-git/donut-sync` (amd64 + arm64); публикация только из `main` и тегов |
| `release.yml` | тег `v*` | проверка версии → lint + test → сборки трёх ОС и Docker-образы → SBOM → `SHA256SUMS.txt`, attestation → **черновик** релиза |
| `dependency-review.yml` | PR | новые зависимости с уязвимостями high/critical |
| `codeql.yml` | PR, push, раз в неделю | CodeQL (JS/TS, Rust, Actions) |
| `osv.yml` | раз в неделю | OSV-Scanner по всем lock-файлам |
| `upstream-check.yml` | понедельник 06:17 UTC, вручную | новые коммиты `donutbrowser/donutbrowser` в job summary и issue `upstream-sync`; ничего не сливает |
| `flake-test.yml` | изменения `flake.nix` | проверка Nix flake (остался от upstream) |

Удалены workflows upstream, которые публиковали в инфраструктуру вендора
(R2 `repo.donutbrowser.com`, Docker Hub `donutbrowser/*`, Snap Store, Flatpak,
Discord, Telegram, сайт) или вызывали AI-сервисы (OpenRouter): разбор issue,
проверка PR, ревью переводов, генерация заметок к релизу.

Секреты (все необязательные):

| Секрет | Для чего |
| --- | --- |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY` | подпись macOS (сертификат Developer ID Application в base64 `.p12`) |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | нотаризация macOS |

Без них macOS-сборка не подписывается. Публикация образов и релизов использует
только `GITHUB_TOKEN` с минимальными правами на уровне задачи. Пакеты GHCR после
первой публикации приватные — сделайте их публичными в настройках пакета, если
образы нужны без входа.

### Выпуск версии

```mermaid
flowchart LR
  A["Версия в package.json,<br/>tauri.conf.json, Cargo.toml"] --> B["Раздел<br/>## JFT Browser vX.Y.Z<br/>в CHANGELOG.md"]
  B --> C["PR develop → main"]
  C --> D["git tag vX.Y.Z<br/>git push origin vX.Y.Z"]
  D --> E["release.yml:<br/>lint, test, сборки, SBOM"]
  E --> F["Черновик релиза<br/>+ SHA256SUMS.txt"]
  F --> G["Проверка человеком<br/>→ Publish"]
  E --> H["docker.yml:<br/>образы :X.Y.Z, :X.Y, :latest"]
```

1. Поднимите версию в `package.json`, `src-tauri/tauri.conf.json` и
   `src-tauri/Cargo.toml` (`release.yml` сверяет их с тегом и останавливается
   при расхождении).
2. Переименуйте раздел «Unreleased» в `CHANGELOG.md` в
   `## JFT Browser vX.Y.Z (YYYY-MM-DD)` — его текст станет заметками релиза
   (`.github/scripts/changelog-section.mjs`). Без раздела черновик получит
   заглушку.
3. Слейте `develop` в `main`, поставьте тег `vX.Y.Z` на `main` и отправьте его.
4. Проверьте черновик (файлы, контрольные суммы, заметки) и опубликуйте его.
   Тег с суффиксом (`v1.2.0-beta.1`) создаёт pre-release, который стабильные
   сборки не видят.

Повторный запуск для того же тега обновляет файлы черновика; опубликованный
релиз конвейер не трогает.

## Структура

Архитектура — [ARCHITECTURE.md](ARCHITECTURE.md), движки — [ENGINES.md](ENGINES.md),
лицензии — [LICENSES.md](LICENSES.md), подробная карта каталогов — `AGENTS.md`.
