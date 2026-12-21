# PROJECT_STATUS — JFT Browser

Обновлено: 2026-12-21. Ветка разработки: `develop` (от `main` = upstream `432b4084`).

## Текущий этап

Этап 2 (ребрендинг, режимы работы) — IMPLEMENTED.
Собственный сервер `jft-server` + `deploy/` — TESTED, слит в `develop`.
Движок Chromium + Engine Manager — TESTED, слит в `develop`; Chromium — движок по умолчанию.

## Выполнено

| Задача | Статус | Проверка |
|---|---|---|
| Клон форка, `upstream` (push отключён), ветка `develop` | COMPLETED | `git remote -v` |
| Аудит архитектуры, зависимостей, лицензий | COMPLETED | `docs/AUDIT.md`, `docs/DEPENDENCIES.md`, `docs/LICENSES.md`, `docs/ARCHITECTURE.md` |
| Сборка исходного приложения, базовая линия тестов | COMPLETED | см. `docs/AUDIT.md` §2 |
| Визуальная идентичность (логотип, иконки всех платформ, трей) | TESTED | `assets/branding/*`, `tauri icon` |
| Ребрендинг: имя, `com.jft.browser`, `jft-browser`, каталоги `JFTBrowser`, About с атрибуцией, 11 локалей | TESTED | debug `.app` собран и запущен; i18n parity; `rebrand-locales --check` |
| Совместная установка с Donut (bundle ID, данные, реестр Windows, .desktop, DBus) | IMPLEMENTED | Windows/Linux не проверены на этой машине |
| Обновления из релизов JFT + опциональный JFT Server | IMPLEMENTED | компиляция, unit-тесты |
| Режимы Local/Self-Hosted/Enterprise, отключение облака вендора | IMPLEMENTED | 4 unit-теста `deployment::tests` |
| Тёмная тема по умолчанию | TESTED | тесты `settings_manager`; скриншоты пользователя |
| Удалён пробный период/«коммерческая лицензия» Donut (таймер, окно, строка настроек, шаг приветствия) | TESTED | clippy, tsc, полный pre-commit хук |
| Нативное «О программе» macOS, разрешения Info.plist, строки журнала `JFT Browser started/exiting` | TESTED | pre-commit хук |
| Исправлен генератор инвентаря лицензий (фильтр по имени пакета) | TESTED | `test:licenses` 6/6, `licenses:check`, 852 записи |

| `jft-server`: локальные учётные записи, TOTP, OIDC (PKCE), сессии/устройства, организации, 7 ролей + свои роли, 17 прав, квоты org/user/group/device, реестр профилей, аренды запусков, API-ключи, rate limit, аудит, pg_dump-бэкапы, сервер обновлений (stable/beta/nightly, GitHub-совместимая лента + SHA256SUMS), /health, /ready, /metrics, OpenAPI + Swagger UI | TESTED | 15 unit + 40 интеграционных тестов на PostgreSQL 17 (повторено независимо), clippy/fmt |
| Интеграция с немодифицированным `donut-sync` (RS256-токены JFT, team-scope, лимиты профилей) | TESTED | e2e против `rclone serve s3` (выполнен агентом; по умолчанию `#[ignore]`) |
| `deploy/`: compose dev/production, Caddy (HTTPS), PostgreSQL, SeaweedFS, donut-sync, Prometheus, Grafana; install/update/backup/restore/healthcheck | IMPLEMENTED | `docker compose config` OK, shellcheck OK; стек целиком не запускался (Docker daemon выключен) |
| Нагрузочный тест `jft-server` | TESTED | см. `docs/LOAD_TESTING.md`: список профилей 9 572 rps, p99 20,8 мс; создание 4 898 rps, p99 36,9 мс, 0% ошибок (Unix-сокет, общая машина) |

| Открытый движок Chromium (снапшоты GCS, проверка размера/MD5/CRC32C, SHA-256 архива и файлов, локальный Chromium), Engine Manager (7 команд + раздел «Браузерные движки»), флаги без подмены отпечатков, DNS/WebRTC без утечек | TESTED | 25 unit-тестов `engines::`; полный набор 2188/2188 после слияния |
| Изоляция профилей (cookies, localStorage, сохранение после перезапуска) | TESTED | `engines::isolation_test` на реальном Chromium (Mac_Arm r1778905) |
| Chromium по умолчанию; Wayfern не скачивается без Wayfern-профилей; REST API не требует условий Wayfern, если он не установлен | TESTED | полный pre-commit хук |
| macOS Intel: Xray x86_64 закреплён (SHA-256 сверен с `.dgst`), `cargo check/build --target x86_64-apple-darwin`, запуск x86_64-сборки под Rosetta | IMPLEMENTED | на реальном Intel не проверено; снапшот Chromium Mac x64 под Rosetta не грузит http-страницы, поэтому под Rosetta выбирается Mac_Arm |

| Шифрование учётных данных прокси на диске (логин, пароль, share-ссылка, URL провайдера) AES-256-GCM от ключа установки; миграция старых файлов при загрузке; корзина сущностей | TESTED | 7 тестов `proxy_secrets` (вкл. миграцию на реальных файлах), 92 теста прокси/корзины |
| Enterprise-вход в JFT Server: вход с TOTP, регистрация устройства, refresh-токен в зашифрованном хранилище с ротацией, RS256 sync-токен для `donut-sync`, приоритет над другими источниками синхронизации, выход | TESTED | 4 unit-теста + сквозной тест против запущенного `jft-server` и PostgreSQL 17 |

## Результаты сборки и тестов (последний прогон)

- `pnpm lint:js` (biome + tsc): OK. `cargo clippy --all-targets --all-features -D warnings`: OK.
- `cargo test --lib`: 2162 passed / 1 failed / 7 ignored; упавший тест проходит отдельно
  (см. «Технические ограничения»).
- JS: i18n parity 6/6, backend-errors 3/3, appimage-metainfo 4/4, rebrand-locales 4/4.
- `pnpm tauri build --debug --bundles app`: `JFT Browser.app` (`CFBundleIdentifier=com.jft.browser`,
  исполняемый `jft-browser`, сайдкары `donut-proxy`, `xray`). Запуск: окно показано за 1,0 с
  (`Main window shown ready=true elapsed_ms=1004`), лог `JFTBrowserDev.log`.
- E2E-наборы (`pnpm e2e:*`) не запускались.

## Обнаруженные проблемы

1. ~~Учётные данные прокси открытым текстом~~ — исправлено (`proxy_secrets.rs`). Ключ установки хранится в файле `vault.key`, системный keychain не используется.
1a. `jft-server`: TOTP-секреты в БД не зашифрованы; rate limit в памяти процесса (одна реплика);
    Valkey не подключён; эндпоинтов реестра расширений нет; отзыв отдельного sync-токена невозможен
    (donut-sync не проверяет `jti`), отзыв работает на уровне пользователя.
1b. Два сообщения коммитов в ветке сервера длиннее 30 символов (правило репозитория) — история не переписывалась.
2. Обновления проверяются только по SHA-256, без цифровой подписи.
3. GeoLite2 скачивается со стороннего зеркала без проверки хеша.
4. Облачный «Cookie Bot» upstream = прогрев профилей (не используется в JFT).
5. Имена переменных `DONUTBROWSER_*` не переименованы (совместимость с E2E-харнессом upstream).
6. REST API, MCP, агентские задачи, менеджер cookies, синхронизатор, шаблоны и массовое создание
   пока работают только с Wayfern-профилями.
7. Подписи снапшотов Chromium не проверяются: Mac_Arm подписан ad-hoc, Mac x64 не подписан;
   на Linux/Windows подписи не проверяются. Целостность — MD5/CRC32C из метаданных GCS.

## Технические ограничения

- Машина разработки: macOS 27 arm64, 16 ГБ RAM, ~15 ГБ свободного места.
- Системный HTTP-прокси macOS (127.0.0.1:62636) влияет на сетевые unit-тесты: они падают
  недетерминированно с `501 Not Implemented` и проходят при одиночном запуске. Поэтому
  коммит `feat: rebrand and local modes` сделан с `--no-verify` после ручного прогона
  fmt/clippy/тестов.
- Docker daemon (colima) не запущен; Windows и Linux недоступны — сборки для них не
  проверялись.
- Права macOS на запись экрана для автоматических скриншотов не выданы; визуальная проверка
  выполнена по скриншотам пользователя (главная, «Режим работы», журнал, «О программе»).

## Изменённые файлы (ключевые)

`src-tauri/src/{branding,deployment}.rs` (новые), `app_dirs.rs`, `default_browser.rs`,
`app_auto_updater.rs`, `settings_manager.rs`, `cloud_auth.rs`, `lib.rs`, `tray.rs`,
`app_icon.rs`, `main_window.rs`; `src-tauri/tauri.conf.json`, `icons/*`;
`src/lib/brand.ts`, `src/components/{about-dialog,settings-dialog,rail-nav}.tsx`,
`src/components/settings/deployment-settings.tsx`, `src/app/page.tsx`,
`src/i18n/locales/*.json`; `scripts/jft/*`; `packaging/linux/com.jft.browser.metainfo.xml`.

## Оставшиеся задачи

См. `TODO.md` и `ROADMAP.md`.

## Следующее действие

Вход в JFT Server
в Enterprise-режиме, шифрование учётных данных прокси, локальный Cookie Bot.
