# Настройка JFT Browser

Документ описывает настройки настольного приложения, его переменные окружения,
переменные `jft-server` и `donut-sync` и файл `deploy/.env` серверного стека.

## 1. Настройки приложения

Настройки меняются в интерфейсе (**Настройки**, **Интеграции**) и хранятся в
`<данные>/settings/app_settings.json` (каталог данных — [INSTALLATION.md](INSTALLATION.md#где-хранятся-данные)).
Не правьте файл, пока приложение запущено: оно перезаписывает его целиком.

Секреты в JSON не попадают. Токен локального API, токен синхронизации, пароль
E2E-шифрования и ключи MCP лежат рядом отдельными файлами (`api_token.dat`,
`sync_token.dat`, …), запечатанными AES-256-GCM ключом установки
`settings/vault.key` ([SECURITY.md](../SECURITY.md#как-хранятся-секреты)).

| Поле | По умолчанию | Где в интерфейсе | Назначение |
| --- | --- | --- | --- |
| `deployment_mode` | `local` | Настройки → Режим работы | `local`, `self_hosted`, `enterprise` (раздел 2) |
| `enterprise_server_url` | — | там же, режим Enterprise | адрес JFT Server |
| `update_server_url` | — | там же, «Сервер обновлений» | сервер обновлений организации |
| `theme` | `dark` | Настройки → Внешний вид | `light`, `dark`, `system` или своя тема |
| `language` | язык системы | Настройки → Внешний вид → Язык | `en`, `de`, `es`, `fr`, `ja`, `ko`, `pt`, `ru`, `tr`, `vi`, `zh` |
| `api_enabled`, `api_port` | `false`, `10108` | Интеграции → Локальный API | локальный REST API ([API.md](API.md)) |
| `sync_server_url` | — | Детали профиля → Настройки синхронизации → Настроить сервис синхронизации | адрес `donut-sync` (токен хранится отдельно) |
| `require_route_for_launch` | `false` | Настройки → Запуски | не запускать профиль без прокси/VPN |
| `ask_route_for_launch` | `false` | там же | спрашивать перед запуском без прокси/VPN |
| `fingerprint_gate_disabled` | `false` | там же | не блокировать запуск при несовпадении отпечатка и выхода прокси (только Wayfern) |
| `vpn_extension_warning_disabled` | `false` | там же | не предупреждать о VPN-расширениях в профиле |
| `bulk_launch_delay_ms`, `bulk_launch_concurrency` | `800`, `3` | там же | пауза и параллельность массового запуска |
| `trash_retention_days` | `30` | Настройки → Конфиденциальность | сколько дней хранится удалённый профиль; `0` — удалять сразу |
| `record_traffic_domains` | `true` | там же | записывать сайты в статистику трафика (выключено — только байты) |
| `set_as_default_browser` | `false` | Настройки → Система | браузер по умолчанию |
| `launch_at_login`, `reopen_running_profiles` | `false` | там же | автозапуск и повторное открытие профилей |
| `system_notifications`, `app_icon_badges` | `true` | там же | уведомления ОС и значки на иконке |
| `disable_auto_updates` | `false` | Настройки → Дополнительно | отключить автообновление |
| `keep_decrypted_profiles_in_ram` | `false` | там же | хранить расшифрованную копию профиля с паролем в ОЗУ между запусками |
| `ui_sounds`, `ui_sound_volume`, … | `true`, … | Настройки → Звуки | звуки интерфейса |
| `interface_zoom` | 100 | Настройки → Внешний вид | масштаб интерфейса, % |

Поля `deployment_mode`, `enterprise_server_url`, `update_server_url` меняет
только команда `set_deployment_mode` — обычное сохранение настроек их не
затирает. Остальные поля upstream (подсказки, облачный план Donut, удалённый
MCP) в JFT не используются или скрыты.

## 2. Режим работы

```mermaid
flowchart TD
  M{"Настройки →<br/>Режим работы"} -->|Local| L["Ничего не отправляется<br/>на серверы организации"]
  M -->|Self-Hosted| S["Синхронизация с donut-sync:<br/>адрес + токен в настройках синхронизации"]
  M -->|Enterprise| E["Сохраняется адрес JFT Server<br/>(обязателен, http/https)"]
  M -.->|любой режим| U["Сервер обновлений:<br/>необязательный адрес"]
```

- **Local** — режим по умолчанию.
- **Self-Hosted** — сам переключатель ничего не подключает: синхронизация
  включается, когда указаны адрес и токен сервера синхронизации (подсказка в
  интерфейсе). Токен — общий `SYNC_TOKEN` автономного `donut-sync` или токен,
  выданный `jft-server` (`POST /api/v1/sync/token`, см. [DEPLOYMENT.md](DEPLOYMENT.md#подключение-настольного-приложения)).
- **Enterprise** — требует адрес JFT Server (`ENTERPRISE_SERVER_URL_REQUIRED`,
  иначе `INVALID_SERVER_URL`). После сохранения в этом же разделе
  появляется вход (`enterprise_login`): refresh-токен хранится в
  `settings/jft_enterprise_refresh.dat` (AES-256-GCM), устройство
  регистрируется, токен синхронизации запрашивается у `POST /api/v1/sync/token`
  и имеет приоритет над другими источниками. Политики организации в
  приложении пока не применяются (TODO P2).
- **Сервер обновлений** — `update_server_url` или переменная
  `JFT_UPDATE_SERVER_URL`. Приложение спрашивает
  `{адрес}/api/v1/updates/releases?channel=stable|nightly` параллельно с GitHub и
  выбирает новейший релиз; правила проверки `SHA256SUMS.txt` те же
  ([SERVER_API.md](SERVER_API.md#сервер-обновлений)).

Адреса принимаются только `http://` и `https://` с именем хоста; пробелы и
завершающий `/` отбрасываются.

## 3. Переменные окружения приложения

### Во время работы

| Переменная | Назначение |
| --- | --- |
| `JFT_UPDATE_SERVER_URL` | сервер обновлений; приоритетнее настройки `update_server_url` |
| `JFT_ALLOW_DONUT_CLOUD=1` | разрешить вход в облако вендора Donut — **только** для проверки совместимости |
| `DONUTBROWSER_DATA_ROOT` | один корень для всего: `<root>/data`, `<root>/cache`, `<root>/logs` |
| `DONUTBROWSER_DATA_DIR`, `DONUTBROWSER_CACHE_DIR` | отдельные каталоги данных и кэша (приоритетнее `DATA_ROOT`) |
| `DONUT_LINUX_CLIENT_DECORATIONS=1` или `0` | принудительно включить/выключить клиентские рамки окна на Linux |
| `RUST_LOG=donutbrowser_lib::proxy_server=debug` | подробный журнал прокси-воркера (адреса назначения пишутся только на debug/trace) |

Имена `DONUTBROWSER_*` и `DONUT_*` унаследованы от upstream и не
переименованы ради совместимости с E2E-харнессом.

Файл `.portable` рядом с исполняемым файлом включает портативный режим: данные,
кэш и журналы хранятся в `data/`, `cache/`, `logs/` рядом с программой.
Портативных сборок JFT не выпускает.

### Во время сборки

| Переменная | Назначение |
| --- | --- |
| `JFT_RELEASES_REPO=owner/name` | репозиторий GitHub, релизы которого читает встроенное обновление (по умолчанию `JFT-git/donutbrowser`) |
| `STABLE_RELEASE` | стабильная сборка: канал stable, версия из тега (`GITHUB_REF_NAME`) или `v<версия Cargo>`. Пустое значение тоже считается заданным |
| `BUILD_TAG` | строка версии вместо всего остального (CI ставит `dev-<коммит>` для сборок вне релиза) |
| `TARGET` | Rust target для `copy-proxy-binary` (сайдкары под другую архитектуру) |
| `DONUT_BROWSER_VAULT_PASSWORD` | пароль печатей старых сборок; нужен только для чтения таких файлов |
| `NODE_USE_ENV_PROXY=1` | Node.js использует `HTTP(S)_PROXY` (загрузка Xray за прокси) |
| `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`, `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` | подпись и нотаризация macOS (Tauri). `pnpm tauri` читает их и из файла `.env` в корне |

Без `STABLE_RELEASE` и `BUILD_TAG` локальная сборка получает версию
`dev-<версия>`, а такие сборки не обновляются.

### Для тестов

`JFT_CHROMIUM_PLATFORM`, `JFT_CHROMIUM_WORKDIR`, `JFT_CHROMIUM_REVISION` — тест
изоляции Chromium ([ENGINES.md](ENGINES.md#тесты)); `JFT_TEST_DATABASE_URL`,
`JFT_TEST_PG_BIN` — тесты `jft-server`; `WAYFERN_TEST_TOKEN` и
`DONUT_E2E_*` — E2E-наборы.

## 4. jft-server

Секрет можно передать файлом: `<ИМЯ>_FILE` приоритетнее `<ИМЯ>`; пустой файл
означает «не задано». Источник — `jft-server/src/config.rs`, `telemetry.rs`.

| Переменная | По умолчанию | Назначение |
| --- | --- | --- |
| `DATABASE_URL` / `_FILE` | обязательно | PostgreSQL |
| `JFT_TOKEN_SECRET` / `_FILE` | обязательно, ≥ 32 символов | подпись access-токенов (HS256) |
| `JFT_LISTEN_ADDR` | `0.0.0.0:8080` | адрес HTTP; `unix:/путь` — Unix-сокет |
| `JFT_DATABASE_MAX_CONNECTIONS` | `20` | размер пула |
| `JFT_AUTO_MIGRATE` | `true` | миграции при старте |
| `JFT_ACCESS_TOKEN_TTL_SECS` | `900` | жизнь access-токена |
| `JFT_SESSION_TTL_SECS` | `2592000` | жизнь сессии (refresh-токена) |
| `JFT_PUBLIC_URL` | — | внешний адрес API (ссылки на `SHA256SUMS.txt`) |
| `JFT_SOURCE_URL` | `https://github.com/JFT-git/donutbrowser` | ссылка на исходники (AGPL §13) |
| `JFT_TRUST_PROXY_HEADERS` | `false` | брать IP клиента из `X-Forwarded-For` (за Caddy — `true`) |
| `JFT_METRICS_TOKEN` / `_FILE` | — | Bearer-токен для `/metrics` |
| `JFT_RATE_LIMIT_PER_HOUR` | `36000` | запросов в час на пользователя и на API-ключ |
| `JFT_PUBLIC_RATE_LIMIT_PER_MINUTE` | `120` | публичные конечные точки, на IP |
| `JFT_LOGIN_RATE_LIMIT_PER_15MIN` | `20` | попытки входа, на IP |
| `JFT_LEASE_TTL_SECS` | `120` | аренда запущенного профиля/задачи |
| `JFT_SYNC_JWT_PRIVATE_KEY` / `_FILE` | — | RSA-ключ токенов для `donut-sync` |
| `JFT_SYNC_TOKEN_TTL_SECS`, `JFT_SYNC_TOKEN_MAX_TTL_SECS` | `2592000`, `7776000` | срок токена синхронизации |
| `JFT_SYNC_PUBLIC_URL` | — | адрес `donut-sync`, возвращается вместе с токеном |
| `JFT_SYNC_BACKEND_KEY` / `_FILE` | — | ключ `x-internal-key` от `donut-sync` (включает `/api/auth/internal/*`) |
| `JFT_SYNC_NAMESPACE_MODE` | `team-scope` | `team-scope` или `token` |
| `JFT_OIDC_ISSUER`, `JFT_OIDC_CLIENT_ID`, `JFT_OIDC_CLIENT_SECRET[_FILE]`, `JFT_OIDC_REDIRECT_URI`, `JFT_OIDC_SCOPES`, `JFT_OIDC_LINK_BY_EMAIL` | — | OIDC (выключен без issuer) |
| `JFT_BACKUP_DIR` | `./backups` | каталог дампов |
| `JFT_PG_DUMP`, `JFT_PG_RESTORE` | `pg_dump`, `pg_restore` | пути к утилитам |
| `JFT_LOG` (или `RUST_LOG`), `JFT_LOG_FORMAT` | `info`, `json` | уровень и формат журналов |

## 5. donut-sync

`donut-sync` не изменялся в JFT. Переменные (`donut-sync/src/config.rs`,
пример — `donut-sync/.env.example`; `.env` в рабочем каталоге тоже читается):

| Переменная | Назначение |
| --- | --- |
| `SYNC_TOKEN` | общий токен для автономного сервера (Self-Hosted без `jft-server`) |
| `SYNC_JWT_PUBLIC_KEY` | открытый ключ RS256: принимать токены `jft-server` |
| `BACKEND_INTERNAL_URL`, `BACKEND_INTERNAL_KEY` | запрос team scope у `jft-server` (`http://jft-server:8080` в стеке) |
| `S3_ENDPOINT`, `S3_REGION`, `S3_BUCKET`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY`, `S3_FORCE_PATH_STYLE` | хранилище |
| `S3_PUBLIC_ENDPOINT` | адрес S3, доступный устройствам (иначе presigned-ссылки не откроются) |
| `SYNC_PUBLIC_URL` | внешний адрес сервера |
| `SYNC_AT_REST_KEY` | шифрование объектов на сервере |
| `PORT` | порт (в стеке `12342`) |

## 6. Серверный стек: `deploy/.env`

`install.sh` копирует `deploy/.env.example` в `deploy/.env` и дописывает
сгенерированные значения. Секреты лежат в `deploy/secrets/` (каталог 700), не в
`.env`.

| Переменная | Пример | Назначение |
| --- | --- | --- |
| `JFT_DOMAIN`, `SYNC_DOMAIN`, `S3_DOMAIN`, `GRAFANA_DOMAIN` | `api.example.com` … | DNS-имена; Caddy получает для них сертификаты |
| `ACME_EMAIL` | `admin@example.com` | учётная запись Let's Encrypt / ZeroSSL |
| `JFT_LOG`, `JFT_LOG_FORMAT` | `info`, `json` | журналы `jft-server` |
| `JFT_ACCESS_TOKEN_TTL_SECS`, `JFT_SESSION_TTL_SECS` | `900`, `2592000` | сроки токенов |
| `JFT_SYNC_TOKEN_TTL_SECS`, `JFT_SYNC_TOKEN_MAX_TTL_SECS` | `2592000`, `7776000` | срок токена синхронизации |
| `JFT_SYNC_NAMESPACE_MODE` | `team-scope` | `team-scope` (роли и группы из `jft-server`) или `token` |
| `JFT_RATE_LIMIT_PER_HOUR`, `JFT_PUBLIC_RATE_LIMIT_PER_MINUTE`, `JFT_LOGIN_RATE_LIMIT_PER_15MIN` | `36000`, `120`, `20` | ограничения частоты |
| `JFT_LEASE_TTL_SECS` | `120` | аренда запущенного профиля |
| `JFT_SOURCE_URL` | `https://github.com/JFT-git/donutbrowser` | ссылка на исходники в `/api/v1/version` |
| `JFT_OIDC_ISSUER`, `JFT_OIDC_CLIENT_ID`, `JFT_OIDC_SCOPES`, `JFT_OIDC_LINK_BY_EMAIL` | пусто, `jft-browser`, … | OIDC; пустой issuer — выключено |
| `S3_BUCKET`, `S3_REGION` | `jft-sync`, `us-east-1` | бакет SeaweedFS |
| `SYNC_JWT_PUBLIC_KEY` | генерируется | открытый ключ токенов синхронизации |
| `S3_ACCESS_KEY_ID` | генерируется | ключ доступа S3 (секрет — в `secrets/`) |
| `GRAFANA_ADMIN_USER` | `admin` | администратор Grafana |

Файлы `deploy/secrets/`: `postgres_password`, `database_url`,
`jft_token_secret`, `sync_backend_key`, `sync_jwt_private.pem`,
`s3_secret_access_key`, `seaweedfs_s3.json`, `grafana_admin_password`,
`oidc_client_secret`. Резервное копирование и восстановление —
[BACKUP.md](BACKUP.md), [RESTORE.md](RESTORE.md).
