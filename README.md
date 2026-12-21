<div align="center">
  <img src="assets/branding/jft-logo.svg" alt="Логотип JFT Browser" width="120">
  <h1>JFT Browser</h1>
  <p>
    Браузер с изолированными профилями для macOS, Windows и Linux.<br>
    Каждый профиль — отдельный процесс браузера со своими cookies, хранилищем, прокси или VPN.
  </p>
  <p>
    <a href="LICENSE"><img alt="Лицензия: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
  </p>
  <p>
    <a href="docs/INSTALLATION.md">Установка</a> ·
    <a href="docs/USER_GUIDE.md">Руководство</a> ·
    <a href="docs/CONFIGURATION.md">Настройка</a> ·
    <a href="docs/DEPLOYMENT.md">Сервер</a> ·
    <a href="docs/DEVELOPMENT.md">Разработка</a> ·
    <a href="#лицензия">Лицензия</a>
  </p>
</div>

JFT Browser — производная работа от [Donut Browser](https://github.com/donutbrowser/donutbrowser)
(AGPL-3.0). Это настольное приложение на Tauri 2 (Rust + React), которое
хранит профили на вашем компьютере и не требует облака разработчика Donut.
Для команд есть собственная серверная часть: `jft-server` (пользователи, роли,
квоты, аудит, обновления) и сервер синхронизации `donut-sync`.

> [!IMPORTANT]
> Проект в активной разработке. Готовых релизов JFT Browser пока нет — приложение
> собирается из исходников ([INSTALLATION.md](docs/INSTALLATION.md)). Что проверено, а что
> нет, — в разделе [Платформы](#платформы) и в [PROJECT_STATUS.md](PROJECT_STATUS.md).

## Режимы работы

Режим выбирается в **Настройки → Режим работы** (`src-tauri/src/deployment.rs`).

| Режим | Что это | Состояние |
| --- | --- | --- |
| **Local** (по умолчанию) | Без регистрации и сервера: все данные остаются на устройстве | Работает |
| **Self-Hosted** | Синхронизация и резервные копии профилей на вашем `donut-sync` (адрес и токен указываются в настройках синхронизации) | Работает синхронизация через `donut-sync`; стек `deploy/` целиком не запускался |
| **Enterprise** | Подключение к JFT Server организации: пользователи, роли, квоты, политики, аудит | Вход в JFT Server (email, пароль, TOTP) в «Настройки → Режим работы»; устройство регистрируется, синхронизация идёт через `donut-sync` организации по токену JFT Server. Корпоративные политики в приложении пока не применяются (см. [ROADMAP.md](ROADMAP.md)) |

Вход в облако вендора Donut (`api.donutbrowser.com`) в JFT отключён. Об оставшихся
обращениях к сервисам вендора — в [SECURITY.md](SECURITY.md#известные-ограничения).

```mermaid
flowchart LR
  subgraph PC["Компьютер пользователя"]
    App["JFT Browser<br/>(Tauri)"] --> P1["Профиль 1<br/>Chromium"]
    App --> P2["Профиль 2<br/>Chromium / Wayfern"]
    P1 & P2 --> Worker["donut-proxy<br/>127.0.0.1"]
    Worker --> Net(("Прокси / VPN<br/>или напрямую"))
  end
  App -. "Self-Hosted" .-> Sync["donut-sync<br/>+ S3"]
  App -. "Enterprise (адрес сохраняется,<br/>вход — в разработке)" .-> JFTS["jft-server<br/>+ PostgreSQL"]
  Sync -. "team scope" .-> JFTS
```

## Браузерные движки

| Движок | Лицензия | Отпечаток | Где доступен |
| --- | --- | --- | --- |
| **Chromium** (по умолчанию) | BSD-3-Clause и лицензии компонентов | не подменяется: браузер показывает себя как есть | снимки из публичного хранилища Chromium (macOS arm64/x64, Linux x64, Windows x64) или Chromium, уже установленный на компьютере |
| **Wayfern** | проприетарная, условия <https://wayfern.com/tos> | генерирует сам движок | загружается только для Wayfern-профилей; нет сборки для Intel Mac |

JFT не обходит ограничения Wayfern (токен, лимиты, проверки бинарника) — см.
[docs/ENGINES.md](docs/ENGINES.md) и [docs/LICENSES.md](docs/LICENSES.md). Google Chrome
и Chrome for Testing как движок не принимаются.

## Возможности

Перечислено то, что есть в коде. Часть функций upstream пока работает только с
Wayfern-профилями — это отмечено.

- **Профили**: неограниченное число локальных профилей; группы, теги, статусы,
  заметки; корзина (по умолчанию 30 дней); профили с паролем (шифрование на
  диске) и эфемерные профили.
- **Изоляция**: у каждого профиля свой `--user-data-dir` — cookies, LocalStorage,
  IndexedDB, кэш, расширения и разрешения сайтов не разделяются. Для Chromium
  это проверено автотестом `engines::isolation_test`.
- **Сеть на профиль**: HTTP, HTTPS, HTTPS через TLS, SOCKS4, SOCKS5, Shadowsocks;
  ссылки Xray (VLESS, VMess, Trojan, Hysteria2); WireGuard и AmneziaWG. Трафик
  профиля идёт через локальный воркер `donut-proxy`, системные сетевые настройки
  не меняются. Опция «блокировать запуск без прокси/VPN».
- **DNS на профиль**: блок-листы рекламы и трекеров, собственный DNS-сервер
  профиля (DoH/DoT/TCP).
- **Движки**: менеджер движков (установка, проверка, удаление сборок Chromium,
  добавление локального Chromium).
- **Расширения** и группы расширений; коды 2FA (TOTP) в профиле; назначение
  JFT Browser браузером по умолчанию.
- **Синхронизация** профилей, прокси и групп через собственный `donut-sync`,
  с необязательным сквозным (E2E) шифрованием.
- **Локальный REST API** на `127.0.0.1` с Bearer-токеном ([docs/API.md](docs/API.md)).
  Создание профилей и запуск через API пока только для Wayfern; запуск/остановка
  через API отвечают `402`.
- **Обновления** из релизов JFT на GitHub или с вашего JFT Server с проверкой
  SHA-256 по `SHA256SUMS.txt` (без проверки цифровой подписи).
- **Сервер** `jft-server`: локальные учётные записи, TOTP, OIDC, организации,
  7 встроенных ролей и свои роли, квоты, реестр профилей, API-ключи, аудит,
  резервные копии PostgreSQL, сервер обновлений, метрики Prometheus
  ([docs/SERVER_API.md](docs/SERVER_API.md)).
- **Только для Wayfern** сейчас: отпечатки, синхронизатор действий, импорт и
  экспорт cookies, импорт профилей из других браузеров, шаблоны и массовое
  создание профилей, REST API для создания и запуска профилей.
- Интерфейс на 11 языках, тёмная тема по умолчанию, палитра команд
  (<kbd>Ctrl</kbd>/<kbd>⌘</kbd> <kbd>K</kbd>).

Функции, которые работают только с облаком вендора Donut (облачный Cookie Bot,
облачный агент, аккаунт Donut, удалённый MCP), в JFT скрыты или недоступны.

## Платформы

| Платформа | Сборка | Статус |
| --- | --- | --- |
| macOS Apple Silicon (aarch64) | `.app`, DMG | debug `.app` собран и запущен на macOS 27 arm64; Chromium и изоляция профилей проверены |
| macOS Intel (x86_64) | `.app`, DMG | собирается кросс-компиляцией; запуск проверен только под Rosetta 2, на настоящем Intel Mac — нет. Wayfern недоступен |
| Windows x64 | NSIS `.exe`, MSI | **не собиралось и не проверялось** |
| Linux x64 | `.deb`, AppImage | **не собиралось и не проверялось** |

Сборочные workflows GitHub Actions написаны ([DEVELOPMENT.md](docs/DEVELOPMENT.md#ci-github-actions)),
но ещё ни разу не запускались на GitHub. Подписи кода нет: Windows-сборки не
подписаны, macOS подписывается только при наличии сертификата в секретах CI.

## Быстрый старт

Сборка из исходников (подробно — [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)):

```bash
git clone https://github.com/JFT-git/donutbrowser.git
cd donutbrowser
git switch develop
pnpm install
pnpm tauri dev
```

Нужны Node.js 26 (`.node-version`), pnpm 12, Rust stable и
[системные зависимости Tauri 2](https://v2.tauri.app/start/prerequisites/).

Первый профиль: на странице «Профили» кнопка **«+ Новый»** (или <kbd>Ctrl</kbd>/<kbd>⌘</kbd>
<kbd>N</kbd>) → **Движок: Chromium** → **Установить последнюю** → создать и запустить. Подробнее — [docs/USER_GUIDE.md](docs/USER_GUIDE.md).

Сервер для команды (Linux + Docker):

```bash
git clone https://github.com/JFT-git/donutbrowser.git /opt/jft
cd /opt/jft/deploy
./install.sh
```

См. [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

## Документация

| Документ | О чём |
| --- | --- |
| [INSTALLATION.md](docs/INSTALLATION.md) | установка и первый запуск на каждой ОС |
| [USER_GUIDE.md](docs/USER_GUIDE.md) | профили, движки, прокси, синхронизация, настройки |
| [CONFIGURATION.md](docs/CONFIGURATION.md) | настройки приложения, переменные окружения, `jft-server`, `deploy/.env` |
| [API.md](docs/API.md) | локальный REST API приложения |
| [SERVER_API.md](docs/SERVER_API.md) | API `jft-server` |
| [DEPLOYMENT.md](docs/DEPLOYMENT.md), [ADMIN_GUIDE.md](docs/ADMIN_GUIDE.md) | развёртывание и администрирование сервера |
| [BACKUP.md](docs/BACKUP.md), [RESTORE.md](docs/RESTORE.md), [DISASTER_RECOVERY.md](docs/DISASTER_RECOVERY.md) | резервные копии и восстановление |
| [ENGINES.md](docs/ENGINES.md) | движки Chromium и Wayfern |
| [ARCHITECTURE.md](docs/ARCHITECTURE.md) | архитектура |
| [DEVELOPMENT.md](docs/DEVELOPMENT.md) | сборка, тесты, CI |
| [TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md) | частые проблемы |
| [UPSTREAM_SYNC.md](docs/UPSTREAM_SYNC.md) | слияние изменений Donut Browser |
| [LICENSES.md](docs/LICENSES.md) | лицензии компонентов |
| [SECURITY.md](SECURITY.md) | сообщения об уязвимостях, хранение секретов |
| [CONTRIBUTING.md](CONTRIBUTING.md) | как участвовать |

## Лицензия

JFT Browser распространяется под **GNU AGPL-3.0** ([LICENSE](LICENSE)).

JFT Browser основан на [Donut Browser](https://github.com/donutbrowser/donutbrowser),
Copyright (C) 2025 zhom@github, AGPL-3.0. Уведомления об авторских правах
upstream сохраняются; атрибуция показана в окне «О JFT Browser». Название и
логотип Donut не используются как товарный знак JFT.

Что это означает для тех, кто распространяет JFT Browser или его изменённые
версии (подробно — [docs/LICENSES.md](docs/LICENSES.md); это не юридическая
консультация):

- весь код, включая `jft-server` и `donut-sync`, остаётся под AGPL-3.0; закрытая
  редакция невозможна;
- вместе с бинарниками (EXE, MSI, DMG, DEB, AppImage) предоставляется
  соответствующий исходный код;
- если изменённый сервер доступен пользователям по сети, им должен быть доступен
  его исходный код (AGPL §13): `jft-server` отдаёт ссылку в `GET /api/v1/version`
  (`JFT_SOURCE_URL`);
- проприетарные компоненты третьих сторон (Wayfern) не входят в AGPL-код JFT и
  используются только на условиях их владельцев; JFT не обходит их ограничения.
