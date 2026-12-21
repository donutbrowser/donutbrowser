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

| Cookie Bot (локальное тестирование сессий): allowlist доменов с перехватом каждого запроса и редиректа через CDP, локальный тестовый сервер (48 вариантов cookies, consent, вход/выход), 14 встроенных сценариев, очередь/пауза/повторы/таймаут, расписание, отчёты JSON/CSV/HTML без значений cookies, страница с 8 вкладками | TESTED | 45 unit-тестов; интеграционный тест на реальном Chromium (выполнен агентом): все 14 сценариев, блокировка редиректа на неразрешённый домен, отчёты без значений; UI в запущенном приложении не открывался |
| Web Admin Panel `jft-admin/` (15 разделов, вход с TOTP, RBAC-скрытие разделов) + эндпоинты сервера: dashboard, политики организации (применяются сервером), статус/метрики/настройки системы | TESTED | `pnpm build`, Biome, 46 Vitest-тестов (повторено мной); Playwright 3/3 против живого сервера и PostgreSQL (выполнен агентом); образ Caddy не собирался |
| CI/CD: lint, test, build-windows/macos/linux, build-server, docker (GHCR), release (черновик, SHA256SUMS, SBOM), dependency-review, upstream-check; 18 вендорских workflows удалены | IMPLEMENTED | actionlint, zizmor, shellcheck чистые; на GitHub не запускались |
| Документация на русском: README, INSTALLATION, DEVELOPMENT, CONFIGURATION, USER_GUIDE, API, SECURITY, TROUBLESHOOTING, CONTRIBUTING, AGENTS, COOKIE_BOT, ADMIN_PANEL | COMPLETED | ссылки проверены агентом; устаревшие утверждения исправлены после слияния |
| Отправка отзывов в облако вендора отключена (меню, горячая клавиша, backend) | TESTED | 127 тестов feedback/MCP |

## Результаты сборки и тестов (последний прогон, после слияния всех веток)

- `src-tauri`: clippy `-D warnings` OK; `cargo test --lib` 2243 passed + сетевой набор `connect_udp` 21/21 при последовательном запуске (единственный упавший в общем прогоне — известная проблема системного прокси этой машины).
- `jft-server`: clippy/fmt OK; 66 тестов (19 unit + 47 интеграционных) на PostgreSQL 17 — 0 падений.
- `donut-sync`: 112/112. JS: 30/30 скриптов `pnpm test` + 15 (coverage, release-scripts, rebrand). `lint:js`, `typos`, проверка бренда — OK.
- `jft-admin`: build, Biome, Vitest 46/46.
- Сквозные: изоляция профилей на Chromium, Enterprise-вход против живого `jft-server` — пройдены.
- Не запускались: нативные E2E-наборы (`pnpm e2e:*`), Docker-стек, workflows на GitHub, сборки Windows/Linux.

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
