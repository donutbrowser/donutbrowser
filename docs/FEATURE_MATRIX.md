# Функциональная матрица JFT Browser

Статусы: TODO · IN PROGRESS · IMPLEMENTED · TESTED · BLOCKED · COMPLETED.
«Есть в Donut» — функция уже присутствовала в upstream и сохранена.
Трудозатраты: S ≤ 1 дня, M 2–5 дней, L 1–3 недели, XL > 3 недель.

| Функция | Текущая реализация | Ограничения | Исходные файлы | Необходимые изменения | Приоритет | Трудозатраты | Статус |
|---|---|---|---|---|---|---|---|
| Ребрендинг (имя, ID, каталоги, иконки, About, локали) | JFT Browser, `com.jft.browser`, `JFTBrowser/`, бинарник `jft-browser` | Flatpak/Snap-манифесты остаются от upstream и не публикуются | `branding.rs`, `tauri.conf.json`, `scripts/jft/*`, `about-dialog.tsx` | — | P1 | M | TESTED (сборка `.app`, тесты) |
| Совместная установка с Donut | Разные bundle ID, каталоги данных, ключи реестра, .desktop, DBus-путь | API-порт по умолчанию 10108 у обоих — при одновременном включении API второй берёт случайный порт | `default_browser.rs`, `app_dirs.rs`, `app_icon.rs` | Отдельный порт по умолчанию | P1 | S | IMPLEMENTED |
| Режимы Local / Self-Hosted / Enterprise | Настройка + UI, валидация, отключение входа в облако вендора | Enterprise-вход появится после интеграции `jft-server` | `deployment.rs`, `deployment-settings.tsx` | Вход в JFT Server, выдача sync-токена | P1 | M | IMPLEMENTED (unit-тесты) |
| Профили: CRUD, корзина, клонирование, шаблоны, группы, теги, статусы, заметки, поиск, сортировка, фильтры, массовые операции, импорт | Есть в Donut | Шаблоны и статусы ≤ 100 | `profile/*`, `profile_templates.rs`, `profile_statuses.rs`, `profile-data-table.tsx` | Владелец/группа из JFT Server; история изменений | P1 | L | IMPLEMENTED (upstream) |
| Неограниченное число локальных профилей | Локального лимита нет | Wayfern ограничивает генерацию профилей в час | `profile/manager.rs` | Chromium без лимита | P1 | — | IMPLEMENTED |
| Изоляция данных профиля | Отдельный `--user-data-dir` на профиль | IndexedDB/Service Workers отдельным тестом не проверены | `engines/isolation_test.rs` | Расширить тест | P1 | M | TESTED |
| Временные, защищённые паролем профили, очистка при закрытии | Есть в Donut | — | `profile/password.rs`, `clear_on_close.rs` | — | P1 | — | IMPLEMENTED (upstream) |
| Открытый движок Chromium + Engine Manager | Снапшоты Chromium, проверка MD5/CRC32C, локальный Chromium, раздел «Браузерные движки» | REST/MCP/шаблоны — только Wayfern | `src-tauri/src/engines/*`, `engine-manager.tsx` | Поддержка в API и шаблонах | P1 | L | TESTED |
| Network Manager: HTTP/HTTPS/SOCKS4/5/SS/Xray, WireGuard, импорт TXT/JSON, проверка, IP/страна/ISP, история проверок | Есть в Donut | Учётные данные прокси на диске не зашифрованы; CSV-импорт отсутствует | `proxy_manager.rs`, `vpn/*` | Шифрование, CSV, срок действия | P1 | M | IMPLEMENTED (upstream) / TODO (доработки) |
| Запрет запуска без маршрута | `require_route_for_launch` | — | `settings_manager.rs` | Политика из JFT Server | P1 | S | IMPLEMENTED (upstream) |
| Собственный сервер (users, orgs, RBAC, квоты, аудит, API-ключи, обновления) | `jft-server` (axum + PostgreSQL), 55 тестов | Rate limit в памяти; TOTP-секреты не зашифрованы | `jft-server/`, `deploy/` | Valkey, шифрование TOTP | P2 | XL | TESTED |
| Синхронизация (инкрементальная, E2E-шифрование, аренды) | `donut-sync` + токены и роли из `jft-server` | Desktop пока не получает токен от JFT Server | `sync/*`, `donut-sync/`, `jft-server/src` | Enterprise-вход в desktop | P2 | M | IMPLEMENTED (сервер TESTED) |
| Резервное копирование и восстановление | Снапшоты `donut-sync`; pg_dump/pg_restore и ротация в `jft-server`; `deploy/backup.sh`, `restore.sh` | Скрипты не запускались против живого стека | `jft-server/src`, `deploy/*.sh`, `docs/BACKUP.md` | Проверка восстановления на стеке | P2 | M | TESTED (round-trip pg_dump в тестах) |
| Cookie Bot (тестирование сессий на разрешённых доменах) | В Donut — облачный прогрев профилей (не используется) | — | — | Новый локальный модуль | P3 | L | TODO |
| REST API v1 + OpenAPI | Есть в Donut (`/v1`, 88 операций) | Нет Swagger UI; 402 без плана вендора | `api_server.rs` | `/api/v1`, Swagger UI, квоты JFT | P3 | M | TODO |
| SDK Python/TypeScript | Есть в Donut | Привязаны к API Donut | `sdk/` | Переименование, новые разделы | P3 | M | TODO |
| Extension Manager | Есть в Donut (локальные, CWS, группы) | Нет allow/deny-списков | `extension_manager.rs` | Корпоративные списки | P3 | M | TODO |
| Мониторинг (Prometheus/Grafana) | `/metrics`, provisioned dashboard | Стек не запускался | `jft-server`, `deploy/` | — | P3 | M | IMPLEMENTED |
| Web Admin Panel | — | — | — | Новое приложение | P4 | L | TODO |
| Мониторинг ресурсов профиля (CPU/RAM) | Трафик есть; CPU/RAM нет | — | `traffic_stats.rs` | sysinfo по PID | P4 | M | TODO |
| Тёмная тема по умолчанию, светлая, системная, RU/EN | Есть; по умолчанию теперь тёмная | — | `theme-provider.tsx`, `settings_manager.rs` | — | P4 | S | TESTED |
| Command Palette, горячие клавиши, виртуализация, настраиваемые колонки | Есть в Donut | — | `command-palette.tsx`, `table-controls.tsx` | — | P4 | — | IMPLEMENTED (upstream) |
| Обновления: каналы, SHA-256, собственный сервер | Релизы JFT на GitHub + опциональный JFT Server | Нет проверки подписи | `app_auto_updater.rs` | Подпись minisign/Tauri | P5 | M | IMPLEMENTED (частично) |
| macOS Intel | x86_64-сборка + Xray x86_64; запуск под Rosetta | Не проверено на реальном Intel; нет в CI | `docs/ENGINES.md` | CI-матрица | P5 | M | IMPLEMENTED |
| CI/CD JFT | Workflows upstream | Публикуют от имени вендора | `.github/workflows` | Новые workflows | P5 | M | TODO |
