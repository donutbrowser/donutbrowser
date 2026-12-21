# Руководство администратора сервера JFT

Предполагается, что стек установлен (`DEPLOYMENT.md`) и создан первый
Super Administrator. Большинство действий доступно в веб-панели
`https://<JFT_DOMAIN>/admin/` (раздел «Админ-панель» ниже). Примеры используют
`curl` и `jq`; то же доступно в Swagger UI (`https://<JFT_DOMAIN>/api/docs`,
кнопка Authorize).

```bash
API=https://api.example.org/api/v1
TOKEN=$(curl -s -X POST $API/auth/login -H 'content-type: application/json' \
  -d '{"email":"admin@example.org","password":"…"}' | jq -r .access_token)
auth=(-H "authorization: Bearer $TOKEN" -H 'content-type: application/json')
```

Access-токен живёт 15 минут; обновляйте его через `POST /auth/refresh`.

## Уровни администрирования

- **Super Administrator** — администратор сервера: создаёт организации,
  задаёт их лимиты, публикует обновления, делает резервные копии, читает
  общий журнал аудита. Не входит ни в одну организацию. Создаётся только
  командой `jft-server create-admin` (на сервере:
  `docker compose -f docker-compose.production.yml exec -T jft-server jft-server create-admin --email …`,
  пароль — через stdin).
- **Organization Owner** — полный администратор своей организации (кроме
  лимитов организации). Создаётся вместе с организацией.
- **Administrator** — управляет пользователями, устройствами, профилями, но
  не ролями; не может назначить владельца.

## Организации

```bash
curl -s "${auth[@]}" -X POST $API/orgs -d '{
  "name": "Отдел продаж", "slug": "sales",
  "owner": { "email": "owner@example.org", "password": "не-короче-12-символов", "display_name": "Ирина" }
}' | jq
```

Владелец без пароля (`"password"` опущен) входит только через OIDC.
Переименование — `PATCH /orgs/{org}` (владелец или Super Administrator),
удаление со всеми данными — `DELETE /orgs/{org}` (Super Administrator).

## Лимиты (квоты)

Лимиты организации задаёт только Super Administrator:

```bash
ORG=<uuid>
for q in 'profiles 50' 'users 10' 'devices 20' 'concurrent_profiles 15' \
         'network_connections 100' 'storage_bytes 53687091200' \
         'api_requests_per_hour 20000' 'parallel_tasks 5'; do
  set -- $q
  curl -s "${auth[@]}" -X PUT $API/orgs/$ORG/quotas -d "{\"scope\":\"org\",\"kind\":\"$1\",\"limit\":$2}" >/dev/null
done
curl -s "${auth[@]}" $API/orgs/$ORG/usage | jq
```

Владелец или администратор организации делит лимит между пользователями,
группами и устройствами (не больше лимита организации):

```bash
curl -s "${auth[@]}" -X PUT $API/orgs/$ORG/quotas \
  -d '{"scope":"user","scope_id":"<user-id>","kind":"profiles","limit":10}'
```

Организация с лимитом 50 профилей не может создать 51-й (`403
quota_exceeded`) и не может поднять себе лимит (`403`). Снять лимит уровня —
`DELETE /orgs/{org}/quotas/{quota-id}`.

## Пользователи и роли

```bash
# Пользователь со встроенной ролью
curl -s "${auth[@]}" -X POST $API/orgs/$ORG/users \
  -d '{"email":"op@example.org","password":"…","role":"operator"}'

# Пользовательская роль: только просмотр и запуск в определённых группах
curl -s "${auth[@]}" -X POST $API/orgs/$ORG/roles \
  -d '{"name":"Запуск","permissions":["profiles.view","profiles.launch","profiles.stop"]}'
curl -s "${auth[@]}" -X PATCH $API/orgs/$ORG/users/<id> -d '{"custom_role_id":"<role-id>"}'

# Ограничить доступ группами (null — все группы)
curl -s "${auth[@]}" -X PUT $API/orgs/$ORG/users/<id>/groups -d '{"group_ids":["<group-id>"]}'
```

Встроенные роли и права — `SERVER_API.md`. Ограничения: нельзя выдать права,
которых нет у себя; нельзя менять свою роль; последнего владельца нельзя
понизить, отключить или удалить.

Отключение (`{"is_active": false}`) сразу завершает все сессии; в
синхронизации пользователь теряет доступ к данным организации не позже чем
через 30 секунд. Сброс пароля администратором: `PATCH … {"password": "…"}`
(тоже завершает сессии). Сброс TOTP: `POST /orgs/{org}/users/{id}/reset-totp`.
Принудительный выход: `POST /orgs/{org}/users/{id}/revoke-sessions`.

## Двухфакторная аутентификация (TOTP)

Каждый пользователь включает её сам: `POST /auth/totp/enroll` → QR-код из
`otpauth_url` в приложении-аутентификаторе → `POST /auth/totp/verify
{"code":"123456"}`. Далее вход требует `totp_code`. Каждый код принимается
один раз.

## Устройства

Приложение регистрирует устройство (`POST /orgs/{org}/devices`), передаёт
его `device_id` при входе и шлёт `POST …/devices/{id}/heartbeat`. В списке
видно время последней активности и IP. Отзыв устройства (`DELETE
…/devices/{id}`) завершает сессии, привязанные к нему, и его запуски.

## API-ключи

```bash
curl -s "${auth[@]}" -X POST $API/api-keys \
  -d '{"name":"CI","permissions":["profiles.view"],"expires_in_days":90}' | jq -r .key
```

Ключ показывается один раз. Права ключа никогда не шире текущих прав
владельца. Ключи организации: `GET /orgs/{org}/api-keys`, отзыв —
`DELETE /orgs/{org}/api-keys/{id}`.

## Журнал аудита

```bash
curl -s "${auth[@]}" "$API/orgs/$ORG/audit?result=denied&per_page=50" | jq '.items[] | {at, actor_label, action, target_id, ip, status}'
curl -s "${auth[@]}" "$API/orgs/$ORG/audit?action=user.&since=2026-12-01T00:00:00Z" | jq
curl -s "${auth[@]}" "$API/audit?request_id=<id из ответа с ошибкой>" | jq   # Super Administrator
```

Журнал доступен роли Auditor (только чтение) и всем с `audit.view`.

## Публикация обновлений

Конвейер сборки подписывает файлы и считает SHA-256; администратор
публикует релиз (пример тела — в `SERVER_API.md`):

```bash
curl -s "${auth[@]}" -X POST $API/updates/releases -d @release-0.39.0.json
curl -s "$API/updates/releases?channel=stable" | jq '.[0].tag_name'
```

Отозвать релиз: `DELETE $API/updates/releases/v0.39.0`.

## Синхронизация

Пользователь получает токен синхронизации (`POST /sync/token`) и вводит его
вместе с адресом `https://<SYNC_DOMAIN>` в настройках синхронизации
приложения. Лимит профилей организации действует и в синхронизации:
`donut-sync` не примет новый профиль сверх лимита. Число профилей, которое
видит `donut-sync`, отображается в `GET /orgs/{org}` (`synced_profile_count`).

## Мониторинг

Grafana: `https://<GRAFANA_DOMAIN>`, пользователь `admin`, пароль —
`deploy/secrets/grafana_admin_password`. Панель «JFT Server»: частота
запросов, задержки p50/p95/p99, ошибки 4xx/5xx, 429, активные сессии,
запущенные профили и задачи, пул БД, входы, сбои записи аудита.

Проверка всего стека: `deploy/healthcheck.sh` (код возврата 0 — всё в
порядке).

## Политики организации

Владелец или администратор (право `policies.manage`) задаёт правила, которые
сервер применяет ко всем участникам организации:

```bash
curl -s -X PUT $API/orgs/$ORG/policies "${auth[@]}" -d '{
  "allow_profile_export": false, "allow_api_keys": true, "allow_sync": true,
  "allowed_browsers": ["wayfern", "chromium"], "max_session_hours": 12 }'
```

Запрет экспорта, API-ключей или синхронизации даёт `403`, браузер не из
списка — `422`; предельный срок действует для новых входов. Подробно —
`SERVER_API.md`, «Политики организации».

## Админ-панель

Веб-панель: `https://<JFT_DOMAIN>/admin/` (описание — `ADMIN_PANEL.md`).
Входят те же учётные записи, что и в API; при включённом TOTP панель
запрашивает код вторым шагом. Сессия обновляется сама; после отзыва сессий,
отключения учётной записи или истечения сессии панель возвращает на
страницу входа.

- Super Administrator видит все разделы. Для разделов, которые работают
  внутри организации (пользователи, роли, устройства, профили, сеть,
  политики, квоты, задачи), он выбирает организацию в списке вверху
  страницы или кнопкой «Выбрать» в разделе «Организации».
- Участник организации видит только разделы, на которые у его роли есть
  права, и только свою организацию. Кнопки действий без права скрыты; если
  обойти интерфейс, сервер всё равно ответит `403`.
- «Обзор»: пользователи, активные за 24 ч, профили и запущенные профили,
  подключённые устройства, хранилище, ошибки выдачи токенов синхронизации,
  резервные копии, состояние сервисов и последние действия. Значения, на
  которые у роли нет прав, помечены «Нет доступа»; данные, которых нет у
  сервера, — «Нет данных».
- «Мониторинг» (Super Administrator): компоненты сервера и метрики процесса;
  графики за период — в Grafana.
- «Обновления»: публикация релиза в канал stable/beta/nightly (те же поля,
  что у `POST /updates/releases`) и лента каждого канала в том виде, в каком
  её читает приложение; «Снять» удаляет релиз из лент.
- «Настройки»: смена пароля, подключение и отключение TOTP, свои сессии,
  тема (тёмная по умолчанию, светлая, системная) и язык (русский,
  английский); Super Administrator видит действующую конфигурацию сервера без
  секретов.

## Логи

```bash
cd deploy
docker compose -f docker-compose.production.yml logs -f jft-server
```

Логи jft-server — JSON по строке на событие, с `request_id`; уровень —
`JFT_LOG` в `.env`. Пароли, токены и секреты в журнал не пишутся.

## Частые проблемы

| Симптом | Причина и решение |
| --- | --- |
| Caddy не получает сертификат | DNS не указывает на сервер или закрыты порты 80/443 |
| `donut-sync` отвечает 401 на токен | разные ключи: `SYNC_JWT_PUBLIC_KEY` в `.env` должен соответствовать `secrets/sync_jwt_private.pem` (перезапустите `install.sh` — он пересчитает открытый ключ) |
| Пользователь в синхронизации не видит профили организации | пользователь отключён, без `profiles.view`/`profiles.launch`, ограничен группами, или jft-server недоступен для `donut-sync` (тогда `donut-sync` переводит пользователя в его личное пустое пространство) |
| `429 rate_limited` | превышен лимит запросов; см. `Retry-After`, квоту `api_requests_per_hour`, `JFT_RATE_LIMIT_PER_HOUR` |
| `503` на `/api/v1/ready` | PostgreSQL недоступен — `docker compose ps postgres`, логи `postgres` |
