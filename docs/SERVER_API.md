# API сервера JFT (jft-server)

Полная машиночитаемая спецификация — OpenAPI 3: `GET /api/v1/openapi.json`,
интерактивно — Swagger UI: `/api/docs`. Здесь — правила и сценарии.

Базовый путь: `/api/v1`. Формат — JSON (UTF-8). Время — RFC 3339, UTC.
Идентификаторы — UUID.

## Аутентификация

Два вида учётных данных в заголовке `Authorization: Bearer <...>`:

| Вид | Как получить | Срок | Особенности |
| --- | --- | --- | --- |
| Access-токен (JWT HS256) | `POST /auth/login`, `POST /auth/refresh`, OIDC | `JFT_ACCESS_TOKEN_TTL_SECS` (15 мин) | привязан к сессии; отзыв сессии действует сразу |
| API-ключ `jft_<prefix>_<secret>` | `POST /api-keys` | без срока или до `expires_at` | также принимается в `X-API-Key`; права ⊆ прав владельца |

Операции безопасности учётной записи (смена пароля, TOTP, создание
API-ключей, восстановление из резервной копии) требуют сессии, а не ключа.

### Вход и обновление

```http
POST /api/v1/auth/login
{ "email": "user@example.org", "password": "...", "totp_code": "123456", "device_id": null }
```

Ответ `200`:

```json
{ "access_token": "eyJ...", "token_type": "Bearer", "expires_in": 900,
  "refresh_token": "jftr_...", "session_id": "…", "session_expires_at": "2027-01-20T10:00:00Z" }
```

Коды ошибок `401`: `invalid_credentials`, `totp_required` (повторить с
`totp_code`), `invalid_totp` (неверный или уже использованный код),
`account_disabled`. `429` — слишком много попыток с адреса или учётная
запись временно заблокирована (после 10 неверных паролей — на 15 минут).

`POST /auth/refresh {"refresh_token"}` выдаёт новую пару; старый
refresh-токен перестаёт работать. Повторное предъявление старого
refresh-токена отзывает всю сессию (признак кражи).

Прочее: `POST /auth/logout`, `GET /auth/me` (роль, права, группы),
`POST /auth/password`, `POST /auth/totp/enroll` → `{secret, otpauth_url}`,
`POST /auth/totp/verify {code}`, `POST /auth/totp/disable {password, code}`,
`GET /auth/sessions`, `DELETE /auth/sessions/{id}`.

### OIDC

`GET /auth/oidc/login` → `303` на провайдера (или `?format=json` →
`{authorization_url}`); провайдер возвращает на `GET /auth/oidc/callback?code&state`,
ответ — такой же, как у `/auth/login`. Регистрации нет: учётная запись
должна существовать.

## Ошибки

Любой ответ с ошибкой:

```json
{ "error": { "code": "quota_exceeded", "message": "Quota exceeded: profiles at org level (limit 50, in use 50)",
             "request_id": "6f1c…", "details": { "kind": "profiles", "scope": "org", "limit": 50, "usage": 50 } } }
```

| HTTP | `code` | Когда |
| --- | --- | --- |
| 400 | `bad_request` | некорректный JSON, параметр пути |
| 401 | `unauthorized`, `invalid_credentials`, `totp_required`, `invalid_totp`, `account_disabled`, `oidc_failed` | нет или неверные учётные данные |
| 403 | `forbidden` | нет права, чужая организация, эскалация |
| 403 | `quota_exceeded` | превышена квота; `details` — вид, уровень, лимит, использование |
| 404 | `not_found` | объекта нет (или он в недоступной группе) |
| 405 | `method_not_allowed` | |
| 409 | `conflict` | дубликат, профиль уже запущен, роль назначена пользователям |
| 422 | `validation_failed` | значение не прошло проверку |
| 429 | `rate_limited` | лимит запросов; заголовок `Retry-After` (секунды) |
| 503 | `unavailable` | база недоступна |
| 500 | `internal_error` | подробности только в журнале сервера |

Каждый ответ несёт `X-Request-Id` (входящий `X-Request-Id` сохраняется, если
он из букв, цифр и `-_.:` и не длиннее 128 символов). Тот же id попадает в
`error.request_id`, в журнал сервера и в журнал аудита.

## Права и роли

Права: `profiles.view`, `profiles.create`, `profiles.edit`, `profiles.delete`,
`profiles.launch`, `profiles.stop`, `profiles.export`, `groups.manage`,
`network.manage`, `extensions.manage`, `tasks.manage`, `users.manage`,
`roles.manage`, `server.manage`, `audit.view`, `backups.create`,
`backups.restore`, `policies.manage`.

| Роль (`role`) | Права |
| --- | --- |
| Super Administrator (`super_admin`) | все; вне организаций; создаётся только CLI |
| Organization Owner (`org_owner`) | все, кроме `server.manage`, `backups.*` |
| Administrator (`admin`) | как владелец, но без `roles.manage` (не может выдать роль владельца); `policies.manage` есть |
| Manager (`manager`) | `profiles.*`, `groups.manage`, `network.manage`, `extensions.manage`, `tasks.manage` |
| Operator (`operator`) | `profiles.view`, `profiles.launch`, `profiles.stop`, `tasks.manage` |
| Auditor (`auditor`) | `profiles.view`, `audit.view` |
| Read Only (`read_only`) | `profiles.view` |

Правила (проверяются на сервере):

- выдать роль или определить пользовательскую роль можно только с правами,
  которые есть у самого действующего;
- управлять можно только пользователем, чьи права не шире своих; свою роль и
  статус менять нельзя; последнего активного владельца нельзя понизить,
  отключить или удалить;
- `server.manage`, `backups.create`, `backups.restore` не могут входить в роль
  организации;
- права читаются на каждом запросе: изменение роли действует сразу, в том
  числе для API-ключей пользователя.

`GET /roles` — встроенные роли, `GET /permissions` — список прав,
`/orgs/{org}/roles` — пользовательские роли (`GET`, `POST`, `PATCH /{id}`,
`DELETE /{id}`).

## Организации, пользователи, устройства

| Метод и путь | Право |
| --- | --- |
| `POST /orgs` `{name, slug, owner?:{email, password?, display_name?}}` | Super Administrator |
| `GET /orgs`, `GET /orgs/{org}` | член организации (Super Administrator — все) |
| `PATCH /orgs/{org}` `{name}` | владелец или Super Administrator |
| `DELETE /orgs/{org}` | Super Administrator |
| `GET/POST /orgs/{org}/users`, `GET/PATCH/DELETE /orgs/{org}/users/{id}` | `users.manage` (чтение — также `audit.view`) |
| `POST /orgs/{org}/users/{id}/revoke-sessions` | `users.manage` — принудительный выход |
| `POST /orgs/{org}/users/{id}/reset-totp` | `users.manage` |
| `PUT /orgs/{org}/users/{id}/groups` `{group_ids: [..] \| null}` | `users.manage` — ограничить доступ группами |
| `GET /orgs/{org}/users/{id}/sessions` | `users.manage` |
| `GET/POST /orgs/{org}/devices`, `POST …/devices/{id}/heartbeat`, `DELETE …/devices/{id}` | свои устройства; чужие — `users.manage`. Отзыв устройства завершает его сессии и запуски |

Создание пользователя: `{email, password?, display_name?, role? | custom_role_id?}`.
Без пароля — вход только через OIDC.

## Квоты

`PUT /orgs/{org}/quotas` `{scope, scope_id?, kind, limit}`; `GET /orgs/{org}/quotas`;
`DELETE /orgs/{org}/quotas/{id}`; `GET /orgs/{org}/usage` — использование
по всем видам на уровне организации.

| `kind` | Уровни (`scope`) | Что считается |
| --- | --- | --- |
| `profiles` | org, user, group | профили (user — по владельцу) |
| `users` | org | активные пользователи |
| `devices` | org, user | неотозванные устройства |
| `concurrent_profiles` | org, user, group, device | живые аренды запуска |
| `network_connections` | org, user | записи сетевых подключений |
| `storage_bytes` | org, user, group | сумма `storage_bytes` профилей |
| `api_requests_per_hour` | org, user | запросы с токеном/ключом за текущий час |
| `parallel_tasks` | org, user, device | живые запуски задач |

Лимит уровня `org` задаёт и снимает только Super Administrator. Подквоты
(`user`, `group`, `device`) задаёт `users.manage`, и они не могут быть больше
лимита организации (`422`). Проверка — в той же транзакции, что и запись,
после блокировки строки организации, поэтому лимит не превышается и при
параллельных запросах. Нет строки квоты — нет ограничения на этом уровне.

## Реестр профилей

| Метод и путь | Право |
| --- | --- |
| `GET /orgs/{org}/profiles` | `profiles.view` |
| `POST /orgs/{org}/profiles` | `profiles.create` (+ квоты) |
| `GET/PATCH/DELETE /orgs/{org}/profiles/{id}` | `profiles.view` / `profiles.edit` / `profiles.delete` |
| `GET /orgs/{org}/profiles/{id}/export` | `profiles.export` (записывается в аудит) |
| `POST /orgs/{org}/profiles/{id}/launch` `{device_id?}` | `profiles.launch` (+ квота `concurrent_profiles`) |
| `POST /orgs/{org}/profiles/{id}/heartbeat` `{launch_id}` | `profiles.launch` |
| `POST /orgs/{org}/profiles/{id}/stop` `{launch_id?}` | свой запуск — `profiles.launch`; чужой — `profiles.stop` |
| `GET /orgs/{org}/launches` | `profiles.view` |
| `GET/POST /orgs/{org}/groups`, `PATCH/DELETE /orgs/{org}/groups/{id}` | `profiles.view` / `groups.manage` |
| `GET/POST /orgs/{org}/tags`, `DELETE /orgs/{org}/tags/{id}` | `profiles.view` / `profiles.edit` |
| `GET/POST /orgs/{org}/templates`, `PATCH/DELETE …/{id}` | `profiles.view` / `profiles.create`, `profiles.edit`, `profiles.delete` |
| `GET/POST /orgs/{org}/network-connections`, `PATCH/DELETE …/{id}` | `profiles.view` / `network.manage` |
| `GET/POST /orgs/{org}/tasks`, `POST …/tasks/{id}/heartbeat`, `POST …/tasks/{id}/finish {status}` | `tasks.manage` (+ квота `parallel_tasks`) |

Список профилей: `page` (с 1), `per_page` (1–200, по умолчанию 50), `q`
(подстрока имени), `group_id`, `ungrouped=true`, `tag`, `browser`, `owner_id`,
`running`, `sort` (`created_at`, `name`, `updated_at`, `storage_bytes`),
`order` (`asc`, `desc`). Ответ: `{items, page, per_page, total}`.

Запуск — аренда на `JFT_LEASE_TTL_SECS` (по умолчанию 120 с): клиент
присылает heartbeat чаще; без него аренда истекает и перестаёт занимать
квоту. Один профиль одновременно запущен один раз (`409`).

Сетевые подключения хранятся без секретов: поля `password`, `private_key` и
любые неизвестные поля отклоняются (`422`); есть только признак
`has_credentials`.

Член организации, ограниченный группами, видит и меняет только профили в
своих группах, не может создавать профили вне них и создавать/удалять группы.

## Политики организации

Правила, которые организация задаёт своим участникам. Сервер применяет их
там, где происходит действие, а не только показывает.

| Метод и путь | Право |
| --- | --- |
| `GET /orgs/{org}/policies` | член организации (Super Administrator — любая) |
| `PUT /orgs/{org}/policies` | `policies.manage` (запись в аудите `policy.update`) |

```json
{ "allow_profile_export": true, "allow_api_keys": true, "allow_sync": true,
  "allowed_browsers": ["wayfern", "chromium"], "max_session_hours": 12 }
```

| Поле | Где проверяется | Ответ при нарушении |
| --- | --- | --- |
| `allow_profile_export` | `GET …/profiles/{id}/export` (для всех, включая Super Administrator) | `403` |
| `allow_api_keys` | `POST /api-keys` для участников организации | `403` |
| `allow_sync` | `POST /sync/token` | `403` |
| `allowed_browsers` (`null` — любой; иначе 1–50 имён) | создание профиля и смена `browser` | `422` |
| `max_session_hours` (1–8760 или `null`) | срок новых сессий участников (вход паролем и OIDC); политика только сокращает `JFT_SESSION_TTL_SECS` | — |

Нет строки политики — действуют значения по умолчанию (всё разрешено,
`updated_at: null`). Неизвестные поля в `PUT` отклоняются (`422`).

## Обзор (панель администратора)

`GET /dashboard?org_id=` — счётчики одним запросом. Участник видит свою
организацию; Super Administrator без `org_id` — весь сервер (`scope: "server"`),
с `org_id` — одну организацию. Раздел ответа равен `null`, если у вызывающего
нет права читать те же данные в другом месте, — так клиент отличает «нет
доступа» от нуля.

| Раздел | Право | Что считается |
| --- | --- | --- |
| `organizations` | только `scope: "server"` | организации |
| `users` | `users.manage` или `audit.view` | всего, не отключённых, активных за 24 ч (сессия или API-ключ использовались) |
| `profiles` | `profiles.view` | профили и живые аренды запуска (с учётом ограничения групп) |
| `storage` | `profiles.view` | сумма `storage_bytes` профилей (как сообщают клиенты) и лимит `storage_bytes` организации |
| `devices` | `users.manage` | неотозванные и «на связи» (видны за последние 15 мин) |
| `tasks` | `tasks.manage` или `profiles.view` | выполняются, `failed` и `expired` за 24 ч |
| `sync` | `audit.view` | токены синхронизации выдано/отказано за 24 ч (по журналу аудита), время последнего отчёта donut-sync |
| `backups` | Super Administrator | число, объём, последняя копия |

## Сервер: состояние, метрики, настройки

Только Super Administrator (`server.manage`):

| Путь | Ответ |
| --- | --- |
| `GET /system/status` | версия, время запуска; компоненты `api`, `database` (задержка), `migrations`, `sync_tokens`, `sync_backend`, `donut_sync` (`GET {JFT_SYNC_PUBLIC_URL}/readyz`, 3 с), `oidc`, `backups` (каталог и `pg_dump`); статусы `ok`, `degraded`, `down`, `disabled`; `overall` |
| `GET /system/metrics` | счётчики процесса с момента запуска: запросы, 4xx/5xx, 429, входы, сбои записи аудита, 30 самых нагруженных маршрутов; сессии, запуски, задачи, пул БД; задержка (среднее и верхние границы корзин p50/p95/p99) |
| `GET /system/settings` | действующая конфигурация без секретов (только признаки `*_set`) |

## API-ключи

`POST /api-keys` `{name, permissions:[..], expires_at? | expires_in_days?}` →
`{key, api_key}`; ключ показывается один раз, хранится SHA-256.
`GET /api-keys`, `DELETE /api-keys/{id}` — свои ключи;
`GET /orgs/{org}/api-keys`, `DELETE /orgs/{org}/api-keys/{id}` — `users.manage`.

## Ограничение частоты

- На пользователя: квота `api_requests_per_hour` уровня user или
  `JFT_RATE_LIMIT_PER_HOUR`; на API-ключ: `JFT_RATE_LIMIT_PER_HOUR`; на
  организацию: квота уровня org (если задана). Окно — календарный час.
- Публичные конечные точки (лента обновлений, refresh, OIDC): на IP,
  `JFT_PUBLIC_RATE_LIMIT_PER_MINUTE`. Вход: на IP, `JFT_LOGIN_RATE_LIMIT_PER_15MIN`.
- Ответ `429` с `Retry-After`. Счётчики — в памяти процесса.

## Аудит

`GET /orgs/{org}/audit` (`audit.view`), `GET /audit` (Super Administrator,
все организации и события сервера). Фильтры: `action` (точно или префикс с
точкой: `profile.`), `actor_user_id`, `result` (`success`, `denied`,
`failure`), `target_type`, `target_id`, `request_id`, `since`, `until`,
`page`, `per_page`. Записываются все изменяющие запросы (включая
отклонённые), вход, экспорт профиля; успешные heartbeat не записываются.
Изменить или удалить записи через API нельзя.

## Резервные копии

`GET /backups`, `POST /backups` — Super Administrator (`backups.create`);
`POST /backups/{id}/restore {confirm: "<id>"}` — Super Administrator
(`backups.restore`), только с сессией. Подробно — `BACKUP.md`, `RESTORE.md`.

## Синхронизация (donut-sync)

`POST /sync/token` `{ttl_seconds?, device_id?}` (право `profiles.view`,
пользователь организации) →

```json
{ "token": "eyJ...", "expires_at": "…", "sync_url": "https://sync.example.org",
  "namespace": "users/<org_id>/", "mode": "team-scope", "team_role": "member" }
```

Токен — RS256 JWT: `sub` (id пользователя), `scope: "sync"`, `prefix`,
`profileLimit` (лимит профилей организации, 0 — без лимита), `iat`, `nbf`,
`exp`, `jti`, `iss: "jft-server"`. `donut-sync` проверяет его открытым ключом
`SYNC_JWT_PUBLIC_KEY`.

Режимы (`JFT_SYNC_NAMESPACE_MODE`):

- `team-scope` (по умолчанию): `prefix` — собственное пустое пространство
  пользователя; в пространство организации его переводит `donut-sync` после
  запроса team scope. Роль в donut-sync: `owner` (владелец), `admin`
  (`users.manage`), `member` (`profiles.create`/`edit`), `launcher` (только
  запуск: файлы сеанса да, настройки нет). Без `profiles.launch` группы
  недоступны (`groupIds: []`). Ограничение групп передаётся внешними id групп
  (`external_id` — id группы в настольном приложении).
- `token`: `prefix` — сразу `users/<org_id>/`, ролей в donut-sync нет;
  токен выдаётся только пользователям с `profiles.create` и `profiles.edit`.

Внутренний контракт для `donut-sync` (только внутренняя сеть, заголовок
`x-internal-key: <JFT_SYNC_BACKEND_KEY>`):

- `POST /api/auth/internal/team-scope` `{"userId"}` → `200` с
  `{ownerId, teamId, role, groupIds, teamProfileLimit}` или `200` с пустым
  телом (нет команды: отключён, удалён, нет прав);
- `POST /api/auth/internal/profile-usage` `{"userId", "count"}` → `200 {}`;
  число сохраняется в `organizations.synced_profile_count`.

## Сервер обновлений

Публикует релизы Super Administrator (право `server.manage`). Подписи и
контрольные суммы делает конвейер сборки; сервер их только хранит, закрытых
ключей на сервере нет.

```http
POST /api/v1/updates/releases
{
  "channel": "stable",                       // stable | beta | nightly
  "version": "0.39.0",                       // semver; beta — с pre-release (0.40.0-beta.1)
  "tag_name": "v0.39.0",                     // по умолчанию v{version}; для nightly обязателен: nightly-YYYYMMDD-<hash>
  "name": "JFT Browser 0.39.0",
  "notes": "## Что нового\n- …",             // Markdown
  "published_at": "2026-12-21T10:00:00Z",    // по умолчанию — сейчас
  "assets": [
    { "name": "JFT.Browser_0.39.0_aarch64.dmg",
      "url": "https://downloads.example.org/v0.39.0/JFT.Browser_0.39.0_aarch64.dmg",
      "size": 123456789, "sha256": "<64 hex>",
      "target": "darwin", "arch": "aarch64", "signature": "<подпись updater>" },
    { "name": "SHA256SUMS.txt", "url": "https://downloads.example.org/v0.39.0/SHA256SUMS.txt",
      "size": 512, "sha256": "<64 hex>" }
  ]
}
```

`DELETE /api/v1/updates/releases/{tag}` снимает релиз со всех лент.

### Лента для настольного приложения

`GET /api/v1/updates/releases?channel=stable|beta|nightly` — без
аутентификации, с ограничением частоты по IP. Ответ — массив в формате
GitHub Releases, новые первыми (stable/beta — по версии, nightly — по времени
публикации). Канал `beta` включает и stable-релизы.

```json
[
  { "tag_name": "v0.39.0", "name": "JFT Browser 0.39.0", "body": "## Что нового\n- …",
    "published_at": "2026-12-21T10:00:00Z", "prerelease": false,
    "assets": [
      { "name": "JFT.Browser_0.39.0_aarch64.dmg", "browser_download_url": "https://…",
        "size": 123456789, "digest": "sha256:<hex>" },
      { "name": "SHA256SUMS.txt", "browser_download_url": "https://…", "size": 512, "digest": "sha256:<hex>" }
    ] }
]
```

Каждый релиз содержит `SHA256SUMS.txt`: загруженный вместе с релизом, а если
его нет — сформированный сервером из опубликованных SHA-256 по адресу
`{JFT_PUBLIC_URL}/api/v1/updates/releases/{tag}/SHA256SUMS.txt` (строки
`<sha256>  <имя файла>`, по алфавиту). Приложение читает
`{update_server_url}/api/v1/updates/releases?channel=…`.

### Проверка в стиле Tauri updater

`GET /api/v1/updates/{channel}/{target}/{arch}?current=0.38.0`
(`target`: `darwin`, `linux`, `windows`; `arch`: `x86_64`, `aarch64`, `i686`,
`armv7`) → `200 {version, notes, pub_date, url, signature, sha256, tag_name}`
для новейшего релиза новее `current`, у которого есть подписанный файл для
этой платформы, иначе `204`. Для nightly `current` — тег
`nightly-YYYYMMDD-<hash>` (сравнение по дате).

## Служебные

| Путь | Назначение |
| --- | --- |
| `GET /api/v1/health` | процесс жив |
| `GET /api/v1/ready` | база доступна и миграции применены (иначе `503`) |
| `GET /api/v1/version` | версия, лицензия, `source_url` (AGPL §13) |
| `GET /metrics` | Prometheus; снаружи закрыт Caddy, опционально `JFT_METRICS_TOKEN` |
| `GET /api/v1/openapi.json`, `/api/docs` | OpenAPI и Swagger UI (тот же документ печатает `jft-server openapi [--out FILE]`) |

Метрики: `jft_http_requests_total{method,route,status}`,
`jft_http_request_duration_seconds` (гистограмма), `jft_http_errors_total{route,class}`,
`jft_rate_limited_total`, `jft_logins_total{result}`, `jft_active_sessions`,
`jft_running_profiles`, `jft_running_tasks`, `jft_db_pool_connections{state}`,
`jft_audit_write_failures_total`, `jft_build_info`, `jft_process_start_time_seconds`.
