# jft-server

Серверная часть JFT Browser: учётные записи, организации, роли (RBAC), квоты,
реестр профилей, устройства, API-ключи, журнал аудита, резервные копии,
сервер обновлений и выдача токенов синхронизации для `donut-sync`.

Лицензия: AGPL-3.0. Ссылка на исходный код отдаётся в `GET /api/v1/version`
(требование AGPL §13; адрес задаёт `JFT_SOURCE_URL`).

Стек: Rust (edition 2024), axum 0.8, tokio, sqlx 0.9 + PostgreSQL 17
(встроенные миграции), utoipa (OpenAPI 3) + Swagger UI, tracing (JSON-логи),
argon2id, jsonwebtoken (HS256 для access-токенов, RS256 для токенов
синхронизации), Prometheus. TOTP (RFC 6238) реализован в `src/auth/totp.rs`
и проверен векторами RFC.

## Возможности

| Область | Что сделано |
| --- | --- |
| Вход | Только учётные записи, созданные администратором (регистрации нет). Пароль → короткий access-токен (по умолчанию 15 мин) + refresh-токен сессии (по умолчанию 30 дней) с ротацией и обнаружением повторного использования. TOTP: подключение, подтверждение, отключение, одноразовость кода. Блокировка после 10 неудачных попыток на 15 мин, лимит попыток на IP. |
| OIDC | Authorization Code + PKCE (S256), discovery, JWKS, проверка `iss`/`aud`/`exp`/`nonce`, клиентский секрет через HTTP Basic. Совместимо с Keycloak. Входят только существующие учётные записи (привязка по `sub` или по подтверждённому e-mail). |
| Сессии | Список своих сессий, отзыв своей сессии, принудительный отзыв всех сессий пользователя администратором, смена пароля отзывает остальные сессии. |
| Организации | Создаёт только Super Administrator; владелец создаётся вместе с организацией. |
| RBAC | Встроенные роли: Super Administrator, Organization Owner, Administrator, Manager, Operator, Auditor, Read Only. Пользовательские роли организации. Нельзя выдать право, которого нет у себя, нельзя управлять более сильным пользователем и менять свою роль. |
| Квоты | Уровни: организация / пользователь / группа / устройство. Виды: профили, пользователи, устройства, одновременно запущенные профили, сетевые подключения, объём хранилища, запросы API в час, параллельные задачи. Лимит организации задаёт только Super Administrator; подквоты не выше лимита организации. Проверка в транзакции с блокировкой строки организации. |
| Реестр | Профили (пагинация, фильтры, сортировка), группы, теги, шаблоны, сетевые подключения без секретов, запуски профилей (аренда с TTL и heartbeat), задачи. |
| API-ключи | Показываются один раз, хранится SHA-256, права ⊆ прав владельца (и пересекаются с текущими правами владельца), срок действия, отзыв, время и IP последнего использования. |
| Ограничение частоты | По пользователю, ключу и организации (квота `api_requests_per_hour`), по IP для публичных конечных точек. Ответ 429 с `Retry-After`. Счётчики в памяти процесса. |
| Политики | Политики организации (`policies.manage`): экспорт профилей, API-ключи, токены синхронизации, разрешённые браузеры, предельный срок сессии; применяются сервером. |
| Админ-панель | `GET /dashboard` (счётчики по правам вызывающего), `GET /system/status`, `/system/metrics`, `/system/settings` для Super Administrator. Веб-панель — `jft-admin/`. |
| Аудит | Каждый изменяющий запрос (в том числе отклонённый) оставляет запись: кто, организация, действие, цель, request id, IP, время, результат. Чтение — право `audit.view`. |
| Резервные копии | `pg_dump -Fc` / `pg_restore --clean --single-transaction`, манифест с SHA-256 рядом с дампом, API и CLI, хранение N последних. |
| Обновления | Каналы stable/beta/nightly. Публикация релиза (право `server.manage`), лента в формате GitHub Releases для настольного приложения, генерируемый `SHA256SUMS.txt`, конечная точка в стиле Tauri updater. Подписи только хранятся. |
| Синхронизация | RS256-токены для `donut-sync` (режим `SYNC_JWT_PUBLIC_KEY`) и контракт `BACKEND_INTERNAL_URL` (`team-scope`, `profile-usage`) — `donut-sync` не изменялся. |
| Эксплуатация | `/api/v1/health`, `/api/v1/ready`, `/metrics`, `X-Request-Id`, единый формат ошибок, OpenAPI `/api/v1/openapi.json`, Swagger UI `/api/docs`. |

## Запуск локально

Нужны Rust (stable) и PostgreSQL 17.

```bash
# Пример: временный кластер PostgreSQL
initdb -D /tmp/jft-pg/data -U postgres --auth=trust
pg_ctl -D /tmp/jft-pg/data -o "-p 55432 -k /tmp/jft-pg" start
createdb -h /tmp/jft-pg -p 55432 -U postgres jft

export DATABASE_URL="postgres://postgres@localhost:55432/jft?host=/tmp/jft-pg"
export JFT_TOKEN_SECRET="$(openssl rand -hex 32)"
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 -out /tmp/sync.pem
export JFT_SYNC_JWT_PRIVATE_KEY_FILE=/tmp/sync.pem
export JFT_SYNC_BACKEND_KEY="$(openssl rand -hex 32)"
export JFT_LISTEN_ADDR=127.0.0.1:8080 JFT_LOG_FORMAT=text

cargo run -- migrate
printf '%s\n' 'очень-длинный-пароль' | cargo run -- create-admin --email admin@example.org
cargo run            # то же, что `cargo run -- serve`
```

Swagger UI: <http://127.0.0.1:8080/api/docs>.

`JFT_LISTEN_ADDR=unix:/run/jft/jft.sock` — слушать Unix-сокет вместо TCP
(для обратного прокси на том же хосте).

Команды CLI: `serve`, `migrate`, `create-admin --email` (пароль из
`JFT_ADMIN_PASSWORD` или stdin, не короче 12 символов), `backup create|list|prune --keep N|restore <id> --yes`,
`healthcheck [--url]`, `check-config`, `openapi [--out FILE]` (документ
OpenAPI без запуска сервера; из него `jft-admin` генерирует типы).

## Переменные окружения

Секреты можно передать файлом: `<ИМЯ>_FILE` (приоритетнее `<ИМЯ>`; пустой файл
означает «не задано»).

| Переменная | По умолчанию | Назначение |
| --- | --- | --- |
| `DATABASE_URL` / `_FILE` | — (обязательно) | PostgreSQL |
| `JFT_TOKEN_SECRET` / `_FILE` | — (обязательно, ≥ 32 символов) | подпись access-токенов (HS256) |
| `JFT_LISTEN_ADDR` | `0.0.0.0:8080` | адрес HTTP |
| `JFT_DATABASE_MAX_CONNECTIONS` | `20` | размер пула |
| `JFT_AUTO_MIGRATE` | `true` | миграции при старте |
| `JFT_ACCESS_TOKEN_TTL_SECS` | `900` | жизнь access-токена |
| `JFT_SESSION_TTL_SECS` | `2592000` | жизнь сессии (refresh-токена) |
| `JFT_PUBLIC_URL` | — | внешний адрес API (ссылки на `SHA256SUMS.txt`) |
| `JFT_SOURCE_URL` | `https://github.com/JFT-git/donutbrowser` | ссылка на исходный код |
| `JFT_TRUST_PROXY_HEADERS` | `false` | брать IP клиента из `X-Forwarded-For` (за Caddy — `true`) |
| `JFT_METRICS_TOKEN` / `_FILE` | — | Bearer-токен для `/metrics` |
| `JFT_RATE_LIMIT_PER_HOUR` | `36000` | запросов в час на пользователя и на ключ |
| `JFT_PUBLIC_RATE_LIMIT_PER_MINUTE` | `120` | публичные конечные точки, на IP |
| `JFT_LOGIN_RATE_LIMIT_PER_15MIN` | `20` | попытки входа, на IP |
| `JFT_LEASE_TTL_SECS` | `120` | аренда запущенного профиля/задачи |
| `JFT_SYNC_JWT_PRIVATE_KEY` / `_FILE` | — | RSA-ключ для токенов `donut-sync` |
| `JFT_SYNC_TOKEN_TTL_SECS` / `JFT_SYNC_TOKEN_MAX_TTL_SECS` | `2592000` / `7776000` | срок токена синхронизации |
| `JFT_SYNC_PUBLIC_URL` | — | адрес `donut-sync`, возвращается вместе с токеном |
| `JFT_SYNC_BACKEND_KEY` / `_FILE` | — | ключ `x-internal-key` от `donut-sync` (включает `/api/auth/internal/*`) |
| `JFT_SYNC_NAMESPACE_MODE` | `team-scope` | `team-scope` или `token` (см. docs/SERVER_API.md) |
| `JFT_OIDC_ISSUER`, `JFT_OIDC_CLIENT_ID`, `JFT_OIDC_CLIENT_SECRET[_FILE]`, `JFT_OIDC_REDIRECT_URI`, `JFT_OIDC_SCOPES`, `JFT_OIDC_LINK_BY_EMAIL` | — | OIDC (выключен, пока не задан issuer) |
| `JFT_BACKUP_DIR` | `./backups` | каталог дампов |
| `JFT_PG_DUMP`, `JFT_PG_RESTORE` | `pg_dump`, `pg_restore` | пути к утилитам |
| `JFT_LOG`, `JFT_LOG_FORMAT` | `info`, `json` | уровень и формат логов |

## Тесты

```bash
export JFT_TEST_DATABASE_URL="postgres://postgres@localhost:55432/postgres?host=/tmp/jft-pg"
export JFT_TEST_PG_BIN=/opt/homebrew/opt/postgresql@17/bin   # pg_dump/pg_restore для теста резервных копий
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Каждый тест создаёт собственную базу данных и собственный сервер: на
Unix-сокете в `/tmp`, а тесты, которым нужен TCP (адрес клиента в аудите,
OIDC-перенаправления, donut-sync), — на свободном порту `127.0.0.1`.
Сквозной тест с настоящим `donut-sync` и S3 (`tests/donut_sync_e2e.rs`)
помечен `#[ignore]`; порядок запуска — в заголовке файла.

Документация: `docs/DEPLOYMENT.md`, `docs/ADMIN_GUIDE.md`, `docs/SERVER_API.md`,
`docs/BACKUP.md`, `docs/RESTORE.md`, `docs/DISASTER_RECOVERY.md`,
`docs/LOAD_TESTING.md`.
