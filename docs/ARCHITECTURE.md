# Архитектура JFT Browser

## 1. Компоненты

```mermaid
flowchart LR
  subgraph Desktop["JFT Browser (Tauri 2)"]
    UI["React 19 UI<br/>src/"] -- invoke/events --> Core["Rust core<br/>src-tauri/src"]
    Core --> Store[("Локальное хранилище<br/>JFTBrowser/ data dir")]
    Core --> Vault["vault.rs<br/>AES-256-GCM"]
    Core --> API["REST API<br/>127.0.0.1:10108"]
    Core --> Worker["donut-proxy worker<br/>SOCKS5 на 127.0.0.1"]
    Core --> Engines["Движки:<br/>Chromium / Wayfern"]
    Worker --> Xray["Xray sidecar"]
    Worker --> WG["WireGuard (boringtun)"]
    Engines -- "--proxy-server socks5://127.0.0.1" --> Worker
  end
  subgraph Server["Self-hosted (deploy/)"]
    Caddy["Caddy :443"] --> JFTS["jft-server<br/>users, RBAC, quotas, audit, updates"]
    Caddy --> Sync["donut-sync<br/>S3 gateway"]
    JFTS --> PG[("PostgreSQL")]
    Sync --> S3[("S3-совместимое хранилище")]
    Prom["Prometheus"] --> JFTS
    Graf["Grafana"] --> Prom
  end
  Core -- "Self-Hosted / Enterprise" --> Caddy
  Admin["Web Admin Panel"] --> Caddy
```

## 2. Desktop: слои

| Слой | Где | Назначение |
|---|---|---|
| UI | `src/app/page.tsx`, `src/components/*` | Одностраничное приложение, навигация через rail (`rail-nav.tsx`), страницы-«подстраницы» на `Dialog subPage` |
| Состояние UI | `src/hooks/*`, `src/lib/*-store.ts` | React state + внешние сторы (`useSyncExternalStore`), события Tauri |
| i18n | `src/i18n` | 11 локалей, ленивые чанки; бренд применяется скриптом `scripts/jft/rebrand-locales.mjs` |
| Брендинг | `src-tauri/src/branding.rs`, `src/lib/brand.ts` | Название, каталоги данных, репозиторий релизов, ссылки на исходники |
| Режимы работы | `src-tauri/src/deployment.rs`, `settings/deployment-settings.tsx` | Local / Self-Hosted / Enterprise |
| Профили | `src-tauri/src/profile/*` | CRUD, корзина, шифрование, пароли, временные профили |
| Запуск | `browser_runner.rs`, `browser.rs`, `wayfern_manager.rs` (+ Chromium) | Блокировка на профиль, прокси-воркер, запуск движка, учёт PID, очистка «сирот» |
| Сеть | `proxy_manager.rs`, `proxy_server.rs`, `vpn/*`, `xray/*`, `profile_dns.rs` | Прокси HTTP/HTTPS/SOCKS4/5/SS/Xray, WireGuard/AmneziaWG, DNS на профиль |
| Синхронизация | `sync/*` | Манифест blake3, E2E-шифрование (Argon2id + AES-GCM), аренды профилей |
| API | `api_server.rs` | axum + utoipa, только localhost |
| Обновления | `app_auto_updater.rs` | Релизы JFT на GitHub и/или JFT Server, проверка SHA-256 |

## 3. Хранение данных

```
<data_local_dir>/JFTBrowser/          (debug: JFTBrowserDev)
├── profiles/<uuid>/metadata.json     метаданные профиля
├── profiles/<uuid>/profile/          --user-data-dir движка (изоляция)
├── binaries/<engine>/<version>/      установленные движки
├── settings/app_settings.json        настройки (режим работы, тема, язык…)
├── settings/vault.key, *.dat         ключ и запечатанные секреты
├── proxies/<id>.json                 прокси (TODO: шифрование учётных данных)
├── vpn/vpn_configs.json              WireGuard (AES-256-GCM)
├── extensions/, trash/, data/        расширения, корзина, группы/шаблоны/статусы
```

Каталоги и идентификаторы отличаются от Donut Browser (`DonutBrowser`,
`com.donutbrowser`), поэтому оба приложения устанавливаются параллельно без общих
данных. Переопределение для тестов: `DONUTBROWSER_DATA_ROOT`,
`DONUTBROWSER_DATA_DIR`, `DONUTBROWSER_CACHE_DIR` (имена сохранены для совместимости
E2E-харнесса upstream).

## 4. Изоляция профилей

Каждый профиль запускается отдельным процессом движка с собственным
`--user-data-dir`. Cookies, LocalStorage, SessionStorage, IndexedDB, Cache Storage,
Service Workers, история, загрузки, расширения, настройки и разрешения сайтов
хранятся в этом каталоге и не разделяются между профилями. Сетевой маршрут профиля
— отдельный локальный воркер `donut-proxy`; системные сетевые настройки ОС не
изменяются.

## 5. Режимы работы

```mermaid
stateDiagram-v2
  [*] --> Local
  Local --> SelfHosted: адрес и токен donut-sync
  Local --> Enterprise: адрес JFT Server + вход
  SelfHosted --> Local
  Enterprise --> Local
```

- **Local** — без регистрации и сервера (по умолчанию).
- **Self-Hosted** — синхронизация/резервные копии на собственном `donut-sync`.
- **Enterprise** — JFT Server: пользователи, RBAC, квоты, политики, аудит.

Вход в облако вендора Donut отключён (`JFT_ALLOW_DONUT_CLOUD=1` включает его только
для проверки совместимости).

## 6. Синхронизация с upstream

См. `docs/UPSTREAM_SYNC.md`: изменения бренда сведены в несколько модулей и
скрипт, чтобы слияния upstream оставались небольшими.
