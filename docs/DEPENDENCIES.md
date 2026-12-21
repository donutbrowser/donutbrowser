# Внешние зависимости и сервисы (аудит)

Состояние на 2026-12-21, upstream `donutbrowser/donutbrowser@432b4084` (v0.38.0).
Все пути — относительно корня репозитория. Пометка **[JFT]** описывает, что
сделано или запланировано в JFT Browser.

## 1. Сетевые сервисы desktop-приложения

| Сервис | Назначение | Обязательность | Можно разместить самостоятельно | Альтернатива / решение JFT |
|---|---|---|---|---|
| `https://donutbrowser.com/wayfern.json` (`src-tauri/src/api_client.rs:330`) | Манифест версий движка Wayfern | Обязателен для движка Wayfern | Нет (манифест вендора) | **[JFT]** Движок Wayfern остаётся опциональным; основной открытый движок — Chromium (см. `docs/ENGINES.md`) |
| `https://download.wayfern.com/<file>` + `.sha256` (`downloader.rs:296,338-375`) | Загрузка архива Wayfern и SHA-256 | Обязателен для Wayfern | Нет | Проверка только SHA-256 с того же хоста, подписи нет |
| `https://api.github.com/repos/donutbrowser/donutbrowser/releases` (`app_auto_updater.rs:118`) | Самообновление приложения | Нет | Да | **[JFT]** Заменено на собственный канал обновлений (`JFT_UPDATE_URL`, по умолчанию релизы форка JFT) |
| `https://api.donutbrowser.com/api/app-releases` (`app_auto_updater.rs:122`) | Зеркало списка релизов | Нет | Да | **[JFT]** Отключено |
| `https://api.donutbrowser.com` (`cloud_auth.rs:16`, `CLOUD_API_URL`) | Вход, планы, токен Wayfern, облачные прокси, команды, агент, Cookie Bot (облачный прогрев), обратная связь, удалённый MCP | Нет (только после входа) | Нет — закрытый backend вендора | **[JFT]** В режиме Local/Self-Hosted не используется; Enterprise-функции переносятся на собственный `jft-server` |
| `https://sync.donutbrowser.com` (`cloud_auth.rs:17`) | Облачная синхронизация Donut | Нет | Да — `donut-sync` (в репозитории) | **[JFT]** Собственный сервер синхронизации |
| `https://donutbrowser.com/{auth/link,account,pricing}` | Ссылки в UI | Нет | — | **[JFT]** Ссылки заменены на документацию JFT |
| `api.github.com/repos/P3TERX/GeoLite.mmdb/releases` (`geoip_downloader.rs:11`) | GeoLite2 City/ASN (сторонний зеркальный репозиторий) | Косвенно — загружается автоматически при наличии профилей Wayfern | Да (MaxMind GeoLite2 по лицензии MaxMind) | Контрольная сумма не проверяется — риск цепочки поставок; **[JFT]** TODO: собственное зеркало + SHA-256 |
| `api.ipify.org`, `checkip.amazonaws.com`, `ipinfo.io`, `icanhazip.com`, `ifconfig.co`, `ipecho.net` (`ip_utils.rs:21-33`) | Определение внешнего IP | При запуске профиля с `geoip` | Да | Список задаётся в коде; **[JFT]** TODO: настраиваемый endpoint |
| `https://cp.cloudflare.com/generate_204` (`proxy_manager.rs:3299`) | Проверка маршрута через прокси | Нет | Да | — |
| `stun.l.google.com:19302` (`proxy_udp.rs:43-50`) | UDP/STUN-проверка прокси | Нет | Да (свой STUN) | — |
| `raw.githubusercontent.com/hagezi/dns-blocklists-legacy/...`, `disconnectme/...` (`dns_blocklist.rs:95-109`) | DNS-блоклисты (обновление каждые 12 ч) | Нет | Да | — |
| `clients2.google.com/service/update2/crx` (`extension_fetch.rs:202`) | Установка/обновление расширений из Chrome Web Store | Нет | Нет | Локальная установка `.crx/.zip`/папки |
| `cloudflare-dns.com`, `dns.quad9.net`, `dns.mullvad.net` (`profile_dns.rs:43-111`) | Пресеты DoH/DoT | Нет (по выбору) | Да | Любой DNS-сервер |

**Телеметрия, аналитика, crash-reporting: не обнаружены** (поиск sentry,
posthog, mixpanel, amplitude, segment, plausible, umami, telemetry по коду и
манифестам зависимостей). Обратная связь (`/api/feedback`) — только по
действию пользователя.

## 2. Сервисы времени сборки и CI

| Сервис | Где | Назначение | [JFT] |
|---|---|---|---|
| GitHub Releases `XTLS/Xray-core v26.3.27` | `src-tauri/download-xray.mjs` | Сайдкар Xray, SHA-256 закреплены в коде | Сохраняется |
| GitHub Releases rclone | `scripts/rclone.mjs` | Тестовый S3 | Сохраняется |
| Cloudflare R2 (`repo.donutbrowser.com`, `download.wayfern.com`) | `publish-*.yml` | Публикация пакетов вендора | Не используется в JFT |
| Docker Hub `donutbrowser/donut-sync` | `docker-sync.yml`, `release.yml` | Образ сервера | **[JFT]** GHCR `ghcr.io/jft-git/*` |
| Apple notarization, `TAURI_SIGNING_PRIVATE_KEY` | `release.yml` | Подпись | Секреты JFT в настройках репозитория, не в Git |
| OpenRouter, Zhipu, Telegram, Discord | `i18n-review.yml`, `issue-validation.yml`, `pr-ai-policy.yml`, `notify-telegram.yml` | AI-триаж, оповещения вендора | Отключены в JFT-workflows |

## 3. Сервер `donut-sync`

| Переменная | Назначение |
|---|---|
| `SYNC_TOKEN` | Self-Hosted режим: один статический токен на весь бакет, без пользователей |
| `SYNC_JWT_PUBLIC_KEY` | RS256 JWT, префикс `users/{sub}/` |
| `SYNC_PUBLIC_URL` + `DONUT_API_URL` | «Account»-режим: проверка JWT через внешний API (по умолчанию `api.donutbrowser.com`) |
| `BACKEND_INTERNAL_URL`, `BACKEND_INTERNAL_KEY`, `INTERNAL_KEY` | Роли команд и ACL из внешнего backend |
| `S3_*` | S3-совместимое хранилище (единственное обязательное внешнее хранилище) |
| `SYNC_AT_REST_KEY` | Шифрование данных на сервере |

SQL-базы нет. Пользователи, организации, роли и квоты в `donut-sync` не
хранятся — они приходят из закрытого облака Donut. **[JFT]** Эти функции
реализует собственный сервис `jft-server` (PostgreSQL), а `donut-sync`
используется как шлюз к S3 без изменения протокола.

## 4. Что можно законно заменить собственной реализацией

| Компонент | Лицензия/статус | Заменяемость |
|---|---|---|
| Код приложения, `donut-sync`, SDK | AGPL-3.0 | Можно изменять и распространять под AGPL-3.0 с сохранением авторства и открытием исходников (в т.ч. §13 для сетевых пользователей сервера) |
| Облачный API Donut (`api.donutbrowser.com`) | Закрытый сервис вендора | Нельзя копировать; можно реализовать собственный API с нуля (`jft-server`) |
| Wayfern | Проприетарный бинарник, условия `https://wayfern.com/tos`; лимиты и токен — на стороне вендора | Нельзя модифицировать или обходить ограничения. Заменяется открытым Chromium как основным движком |
| Xray-core | MPL-2.0 | Можно использовать как отдельный бинарник |
| GeoLite2 | Лицензия MaxMind (EULA) | Можно загружать напрямую у MaxMind с собственным ключом |
