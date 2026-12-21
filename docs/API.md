# Локальный REST API приложения

Настольное приложение может поднять HTTP-сервер для управления профилями,
группами, прокси, VPN и расширениями из скриптов. Реализация —
`src-tauri/src/api_server.rs` (axum + utoipa). API сервера `jft-server` — другой
документ: [SERVER_API.md](SERVER_API.md).

> [!NOTE]
> Описание составлено по коду. Набор `e2e:integrations`, который проверяет
> API на работающем приложении, в JFT ещё не запускался.

## Включение

**Интеграции → Локальный API → «Включить локальный API сервер»** (поля
`api_enabled`, `api_port` в настройках). По умолчанию выключен.

- Сервер слушает только `127.0.0.1` — с других компьютеров он недоступен.
- Порт по умолчанию `10108`. Если он занят, сервер берёт случайный порт
  выше 10000 и сообщает об этом («Сервер запущен на резервном порту …»).
  Фактический порт показан на вкладке «Локальный API».
- При первом включении создаётся токен (32 случайных байта, base64url). Он
  показан на той же вкладке и хранится запечатанным в
  `settings/api_token.dat` ([SECURITY.md](../SECURITY.md#как-хранятся-секреты)).

```mermaid
sequenceDiagram
  participant C as Скрипт
  participant A as JFT Browser (127.0.0.1, порт 10108)
  C->>A: GET /v1/profiles, заголовок Authorization Bearer ТОКЕН
  A->>A: сверка токена (постоянное время)
  A->>A: условия Wayfern приняты, если Wayfern установлен
  A-->>C: 200 {"profiles": [...], "total": N}
```

## Аутентификация

Каждый запрос к `/v1/...` передаёт заголовок:

```
Authorization: Bearer <токен>
```

Без заголовка или с неверным токеном — `401` с пустым телом. Без токена
доступны только описания OpenAPI: `GET /openapi.json` и `GET /v1/openapi.json`.
Swagger UI у локального API нет (TODO P3).

CORS разрешает любой источник (методы GET, POST, PUT, DELETE, заголовки
`Authorization`, `Content-Type`), поэтому защита держится на токене: не
вставляйте его в веб-страницы и не передавайте другим.

Если на компьютере установлен Wayfern, а его условия использования не приняты,
все `/v1/...` отвечают `403`. Если Wayfern не установлен, условия не
требуются.

## Пример

```bash
TOKEN='<токен из вкладки «Локальный API»>'
API=http://127.0.0.1:10108

curl -s -H "Authorization: Bearer $TOKEN" "$API/v1/profiles"
curl -s -H "Authorization: Bearer $TOKEN" "$API/v1/proxies"

curl -s -X POST -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"name":"Рабочие"}' "$API/v1/groups"

curl -s "$API/openapi.json" -o openapi.json   # описание всех операций, токен не нужен
```

Клиенты на Python и Node.js — в `sdk/python` и `sdk/node` (пакеты upstream,
пока под именами `donutbrowser` и `@donutbrowser/sdk`).

## Маршруты

Полный список с телами запросов и ответов — в `/openapi.json`. Колонка «В JFT»
описывает поведение без облака вендора Donut, вход в которое в JFT отключён.

| Группа | Маршруты | В JFT |
| --- | --- | --- |
| Профили | `GET/POST /v1/profiles`, `GET/PUT/DELETE /v1/profiles/{id}`, `POST /v1/profiles/bulk-edit` | чтение, изменение, удаление — да; **создание только с `"browser": "wayfern"`**, `"chromium"` → `400` |
| Отпечаток | `GET /v1/profiles/{id}/fingerprint` | только Wayfern |
| Группы | `GET/POST /v1/groups`, `GET/PUT/DELETE /v1/groups/{id}` | да |
| Статусы | `GET/POST /v1/statuses`, `PUT/DELETE /v1/statuses/{id}` | да |
| Теги | `GET /v1/tags` | да |
| Шаблоны | `GET/POST /v1/templates`, `PUT/DELETE /v1/templates/{id}`, `POST /v1/templates/{id}/profiles` | шаблоны и профили из них — Wayfern |
| Прокси | `GET/POST /v1/proxies`, `POST /v1/proxies/import`, `GET/PUT/DELETE /v1/proxies/{id}`, `POST /v1/proxies/{id}/rotate`, `POST /v1/profiles/distribute-proxies` | да |
| VPN | `GET/POST /v1/vpns`, `POST /v1/vpns/import`, `GET/PUT/DELETE /v1/vpns/{id}`, `GET /v1/vpns/{id}/export` | да |
| Расширения | `GET/POST /v1/extensions`, `GET/PUT/DELETE /v1/extensions/{id}`; группы: `/v1/extension-groups`, `/v1/extension-groups/{id}`, `/v1/extension-groups/{id}/extensions/{extension_id}` | да (тело до 64 МиБ для `.crx`) |
| Импорт профилей | `GET /v1/profiles/import/detect`, `POST /v1/profiles/import` | импорт создаёт Wayfern-профили |
| Cookies и хранилище | `GET/POST /v1/profiles/{id}/storage-state`, `POST /v1/profiles/{id}/cookies/import` | менеджер cookies — только Wayfern |
| Движки | `POST /v1/browsers/download`, `GET /v1/browsers/{browser}/versions`, `GET /v1/browsers/{browser}/versions/{version}/downloaded` | загрузка через API рассчитана на Wayfern; Chromium ставится в менеджере движков |
| Автоматизация | `POST /v1/profiles/{id}/run`, `/open-url`, `/kill`, `POST /v1/profiles/batch/run`, `/batch/stop` | **`402`**: проверяется право `browser_automation` плана Donut |
| Агент | `/v1/profiles/{id}/agent/*` (perceive, click, type, extract, …) | только запущенный Wayfern-профиль с планом Donut — фактически `402` |
| Облако Donut | `POST /v1/profiles/{id}/run-remote`, `POST /v1/profiles/{id}/cloud-sync`, `/v1/remote-sessions*`, `/v1/remote-hours`, `/v1/cookie-bot/*` | недоступно (нужен вход в облако вендора) |

Профили Chromium создаются и запускаются из интерфейса; поддержка Chromium в
REST API — в планах (TODO P1).

## Коды ответов

| Код | Когда |
| --- | --- |
| `200`, `201`, `204` | успех |
| `400` | ошибка проверки: пустое имя, дубликат, недопустимое значение, неподдерживаемый движок |
| `401` | нет или неверный Bearer-токен (тело пустое) |
| `402` | функция требует плана облака Donut (автоматизация, агент, просроченный облачный прокси `PROXY_PAYMENT_REQUIRED`) |
| `403` | Wayfern установлен, но его условия не приняты |
| `404` | сущность не найдена (`... not found`, `*_NOT_FOUND`) |
| `409` | конфликт: версия браузера уже загружается, профиль занят, браузер запущен во время импорта cookies |
| `413` | тело больше лимита (2 МиБ; для расширений 64 МиБ) |
| `429` | исчерпана квота автоматизации плана Donut (`Retry-After`); без входа в облако не применяется |
| `500` | внутренняя ошибка (ввод-вывод, сеть) |

Тела ошибок — текст для диагностики; часть из них — JSON-строки вида
`{"code": "GROUP_ALREADY_EXISTS"}`, общие с командами приложения.

## Журнал

Неудачные запросы записываются в журнал приложения (маршрут, код, время) без
тела, строки запроса и заголовка `Authorization`.
