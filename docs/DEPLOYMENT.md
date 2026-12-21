# Развёртывание сервера JFT Browser

Каталог `deploy/` содержит всё для установки на один Linux-сервер с Docker:

| Файл | Назначение |
| --- | --- |
| `docker-compose.production.yml` | рабочий стек: Caddy (HTTPS и веб-панель `/admin/`), PostgreSQL 17, SeaweedFS (S3), jft-server, donut-sync, Prometheus, Grafana |
| `docker-compose.yml` | стек разработчика: PostgreSQL, SeaweedFS, jft-server, donut-sync на `127.0.0.1` |
| `.env.example` | параметры (домены, сроки, лимиты); копируется в `.env` |
| `install.sh` | проверка зависимостей, генерация секретов, запуск, создание первого Super Administrator |
| `update.sh` | резервная копия → новые образы и сборки → перезапуск → проверка |
| `backup.sh`, `restore.sh` | резервное копирование и восстановление (см. `BACKUP.md`, `RESTORE.md`) |
| `healthcheck.sh` | проверка контейнеров и внешних адресов |
| `Caddyfile` | маршрутизация доменов, автоматический TLS, веб-панель `/admin/` |
| `prometheus.yml`, `grafana/` | сбор метрик и готовая панель «JFT Server» |

## Архитектура

```mermaid
flowchart LR
  subgraph clients[Клиенты]
    app[JFT Browser<br/>настольное приложение]
    admin[Администратор<br/>браузер / API]
  end

  subgraph host[Сервер Docker]
    caddy[Caddy<br/>:80 / :443<br/>TLS Let's Encrypt<br/>/admin/ — веб-панель]

    subgraph edge[сеть edge]
      jft[jft-server<br/>:8080]
      sync[donut-sync<br/>:12342]
      s3[SeaweedFS S3<br/>:8333]
      grafana[Grafana<br/>:3000]
    end

    subgraph backend[сеть backend — internal, без выхода наружу]
      pg[(PostgreSQL 17)]
      prom[Prometheus]
    end
  end

  app -- "api.домен: вход, реестр, токен синхронизации, обновления" --> caddy
  app -- "sync.домен: /v1/objects, /v1/locks (Bearer JWT)" --> caddy
  app -- "s3.домен: presigned PUT/GET" --> caddy
  admin --> caddy
  caddy --> jft
  caddy --> sync
  caddy --> s3
  caddy --> grafana
  jft --> pg
  sync -- "POST /api/auth/internal/team-scope<br/>x-internal-key" --> jft
  sync --> s3
  prom -- "/metrics" --> jft
  grafana --> prom
```

Внешние порты публикует только Caddy (80 и 443). `/metrics` и
`/api/auth/internal/*` Caddy наружу не пропускает (ответ 404). PostgreSQL и
Prometheus находятся только в сети `backend` (`internal: true`), у неё нет
выхода в интернет.

### Как donut-sync узнаёт пользователей JFT

`donut-sync` не изменялся. Используются два его штатных механизма:

1. `SYNC_JWT_PUBLIC_KEY` — `donut-sync` принимает RS256 JWT с `scope: "sync"`.
   jft-server выдаёт такие токены (`POST /api/v1/sync/token`) закрытым ключом
   `secrets/sync_jwt_private.pem`; открытый ключ `install.sh` записывает в `.env`.
2. `BACKEND_INTERNAL_URL=http://jft-server:8080` — на каждый запрос (с кешем
   30 с) `donut-sync` спрашивает у jft-server «team scope» пользователя:
   пространство организации `users/<org_id>/`, роль (`owner`, `admin`,
   `member`, `launcher`), доступные группы и лимит профилей организации.
   Отключённый или удалённый пользователь теряет доступ к данным организации
   не позже чем через 30 с, даже если срок его токена не истёк.

Эта связка проверена сквозным тестом с настоящим `donut-sync` и S3 (см.
`jft-server/tests/donut_sync_e2e.rs`).

## Требования

- Linux x86_64 или arm64, Docker Engine 24+ с плагином Docker Compose v2,
  `openssl`, `curl`, `awk`.
- Четыре DNS-имени (A/AAAA) на этот сервер: API, синхронизация, S3, Grafana.
- Открытые входящие порты 80/tcp, 443/tcp, 443/udp.
- Ресурсы — см. раздел «Рекомендуемые ресурсы».

## Установка

```bash
git clone https://github.com/JFT-git/donutbrowser.git /opt/jft
cd /opt/jft/deploy
./install.sh
```

`install.sh`:

1. проверяет `docker`, `docker compose`, `openssl`, доступность демона Docker;
2. создаёт `.env` из `.env.example` и спрашивает домены и e-mail для ACME
   (или берёт их из переменных окружения `JFT_DOMAIN`, `SYNC_DOMAIN`,
   `S3_DOMAIN`, `GRAFANA_DOMAIN`, `ACME_EMAIL`);
3. генерирует секреты в `secrets/` (каталог 700): пароль PostgreSQL, строку
   подключения, ключ access-токенов, ключ `donut-sync` ↔ jft-server, ключи S3,
   пароль Grafana, пару RSA-ключей 3072 бит для токенов синхронизации;
4. собирает образы `jft-server` и `donut-sync` из исходников этого репозитория,
   запускает стек и ждёт healthcheck (`docker compose up -d --build --wait`);
   миграции базы выполняет jft-server при старте;
5. создаёт первого Super Administrator: e-mail и пароль спрашиваются
   интерактивно (или `JFT_ADMIN_EMAIL` / `JFT_ADMIN_PASSWORD`), пароль
   передаётся через stdin команде `jft-server create-admin`. Пароля по
   умолчанию нет.

Повторный запуск безопасен: существующие значения `.env` и секреты сохраняются.

Неинтерактивная установка:

```bash
JFT_DOMAIN=api.example.org SYNC_DOMAIN=sync.example.org S3_DOMAIN=s3.example.org \
GRAFANA_DOMAIN=grafana.example.org ACME_EMAIL=ops@example.org \
JFT_ADMIN_EMAIL=admin@example.org JFT_ADMIN_PASSWORD='длинный-пароль' ./install.sh
```

После установки:

```bash
./healthcheck.sh
```

## Подключение настольного приложения

1. Администратор создаёт организацию и пользователей (см. `ADMIN_GUIDE.md`).
2. Пользователь входит (`POST /api/v1/auth/login`) и получает токен
   синхронизации: `POST /api/v1/sync/token` → `{ token, sync_url, expires_at }`.
3. В настройках синхронизации приложения указывается собственный сервер:
   адрес `https://sync.<домен>` и полученный токен.

Срок токена синхронизации — `JFT_SYNC_TOKEN_TTL_SECS` (по умолчанию 30 дней);
по истечении нужно получить новый.

## Обновление

```bash
cd /opt/jft/deploy
./update.sh --pull
```

Сценарий делает резервную копию базы, обновляет репозиторий (`git pull
--ff-only`), скачивает новые образы, пересобирает jft-server, donut-sync и
образ Caddy с веб-панелью,
перезапускает стек (миграции — при старте jft-server) и запускает
`healthcheck.sh`.

## Режим разработки

```bash
cd deploy
./install.sh --dev
```

Все сервисы слушают только `127.0.0.1`: API `http://127.0.0.1:8080/api/docs`,
синхронизация `http://127.0.0.1:12342`, S3 `http://127.0.0.1:8333`.

## Админ-панель

Веб-панель (`jft-admin/`, описание — `ADMIN_PANEL.md`) отдаёт Caddy по адресу
`https://<JFT_DOMAIN>/admin/`, на том же домене, что и API.

- Сервис `caddy` в `docker-compose.production.yml` собирается из
  `jft-admin/Dockerfile`: Node собирает статические файлы, итоговый образ —
  `caddy:2` с ними в `/srv/admin` (образ `jft-caddy:local`). Отдельного
  контейнера и тома нет; `install.sh` и `update.sh` собирают образ вместе с
  jft-server и donut-sync.
- `Caddyfile`: `redir /admin /admin/`, `handle_path /admin/*` — файлы из
  `/srv/admin`, неизвестные пути — `index.html` (одностраничное приложение),
  заголовки `Content-Security-Policy: default-src 'self'` и
  `X-Frame-Options: DENY`; `assets/` кэшируются навсегда (имена с хешем),
  `index.html` — `no-cache`. Остальные пути, как и раньше, проксируются в
  jft-server; `/metrics` и `/api/auth/internal/*` по-прежнему закрыты.
- Вход — учётные записи jft-server (Super Administrator из `install.sh`,
  владельцы и пользователи организаций); TOTP поддерживается.
- `healthcheck.sh` проверяет `https://<JFT_DOMAIN>/admin/`.

В режиме разработки (`install.sh --dev`) Caddy нет: панель запускается из
исходников — `cd jft-admin && pnpm install && pnpm dev`
(`http://127.0.0.1:5173/admin/`, запросы `/api` уходят на
`http://127.0.0.1:8080`).

## OIDC (Keycloak)

1. В Keycloak создайте клиента `jft-browser` (Client authentication: On,
   Standard flow: On), Valid redirect URI:
   `https://<JFT_DOMAIN>/api/v1/auth/oidc/callback`.
2. В `.env`: `JFT_OIDC_ISSUER=https://keycloak.example.org/realms/<realm>`,
   `JFT_OIDC_CLIENT_ID=jft-browser`; секрет клиента — в
   `secrets/oidc_client_secret`.
3. `docker compose -f docker-compose.production.yml up -d jft-server`.

Вход: `GET /api/v1/auth/oidc/login` (перенаправление) или
`?format=json` (вернёт `authorization_url`). Учётная запись должна
существовать заранее; она привязывается по подтверждённому e-mail
(`email_verified: true`) или по ранее сохранённому `sub`.

## Рекомендуемые ресурсы

Оценка для одного сервера; измерения jft-server — в `LOAD_TESTING.md`.

| Масштаб | vCPU | ОЗУ | Диск |
| --- | --- | --- | --- |
| До 50 пользователей, до 2 000 профилей | 2 | 4 ГБ | 40 ГБ SSD + объём профилей в S3 |
| До 500 пользователей, до 20 000 профилей | 4 | 8 ГБ | 100 ГБ SSD + объём профилей |
| Больше | 8+ | 16 ГБ+ | вынесите S3 и PostgreSQL на отдельные узлы |

Основной объём диска занимают синхронизируемые профили (SeaweedFS) и
резервные копии. PostgreSQL хранит только метаданные (обычно сотни МБ).

## Ограничения

- Один экземпляр jft-server: счётчики ограничения частоты хранятся в памяти
  процесса. При нескольких экземплярах за балансировщиком каждый применяет
  лимит отдельно. Valkey/Redis не используется.
- Образы Docker (включая образ Caddy с веб-панелью) не собирались в среде
  разработки (демон Docker был недоступен); проверены синтаксис и разрешение compose-файлов
  (`docker compose config`) и shellcheck сценариев. Первый запуск на сервере
  — это и первая сборка образов.
- Теги `chrislusf/seaweedfs`, `prom/prometheus`, `grafana/grafana-oss` указаны
  как `latest`; для воспроизводимости закрепите версии или дайджесты.
- Токен синхронизации нельзя отозвать по отдельности (donut-sync не проверяет
  `jti`); отзыв действует на уровне пользователя через team scope.
