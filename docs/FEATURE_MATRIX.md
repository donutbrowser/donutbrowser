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
| Изоляция данных профиля | Отдельный `--user-data-dir` на профиль | Автотест изоляции — в ветке движка Chromium | `wayfern_manager.rs` | Автотест cookies/LocalStorage | P1 | M | IN PROGRESS |
| Временные, защищённые паролем профили, очистка при закрытии | Есть в Donut | — | `profile/password.rs`, `clear_on_close.rs` | — | P1 | — | IMPLEMENTED (upstream) |
| Открытый движок Chromium + Engine Manager | — | — | `browser.rs`, новые модули | Реализуется отдельной веткой | P1 | L | IN PROGRESS |
| Network Manager: HTTP/HTTPS/SOCKS4/5/SS/Xray, WireGuard, импорт TXT/JSON, проверка, IP/страна/ISP, история проверок | Есть в Donut | Учётные данные прокси на диске не зашифрованы; CSV-импорт отсутствует | `proxy_manager.rs`, `vpn/*` | Шифрование, CSV, срок действия | P1 | M | IMPLEMENTED (upstream) / TODO (доработки) |
| Запрет запуска без маршрута | `require_route_for_launch` | — | `settings_manager.rs` | Политика из JFT Server | P1 | S | IMPLEMENTED (upstream) |
| Собственный сервер (users, orgs, RBAC, квоты, аудит, API-ключи, обновления) | — | — | `jft-server/`, `deploy/` | Реализуется отдельной веткой | P2 | XL | IN PROGRESS |
| Синхронизация (инкрементальная, E2E-шифрование, аренды) | Есть в Donut (`donut-sync`) | Пользователи/роли — только из облака вендора | `sync/*`, `donut-sync/` | Авторизация через JFT Server | P2 | M | IN PROGRESS |
| Резервное копирование и восстановление | Снапшоты в `donut-sync` | — | `donut-sync/src/sync.rs` | `backup.sh`/`restore.sh`, pg_dump | P2 | M | IN PROGRESS |
| Cookie Bot (тестирование сессий на разрешённых доменах) | В Donut — облачный прогрев профилей (не используется) | — | — | Новый локальный модуль | P3 | L | TODO |
| REST API v1 + OpenAPI | Есть в Donut (`/v1`, 88 операций) | Нет Swagger UI; 402 без плана вендора | `api_server.rs` | `/api/v1`, Swagger UI, квоты JFT | P3 | M | TODO |
| SDK Python/TypeScript | Есть в Donut | Привязаны к API Donut | `sdk/` | Переименование, новые разделы | P3 | M | TODO |
| Extension Manager | Есть в Donut (локальные, CWS, группы) | Нет allow/deny-списков | `extension_manager.rs` | Корпоративные списки | P3 | M | TODO |
| Мониторинг (Prometheus/Grafana) | — | — | `jft-server`, `deploy/` | — | P3 | M | IN PROGRESS |
| Web Admin Panel | — | — | — | Новое приложение | P4 | L | TODO |
| Мониторинг ресурсов профиля (CPU/RAM) | Трафик есть; CPU/RAM нет | — | `traffic_stats.rs` | sysinfo по PID | P4 | M | TODO |
| Тёмная тема по умолчанию, светлая, системная, RU/EN | Есть; по умолчанию теперь тёмная | — | `theme-provider.tsx`, `settings_manager.rs` | — | P4 | S | TESTED |
| Command Palette, горячие клавиши, виртуализация, настраиваемые колонки | Есть в Donut | — | `command-palette.tsx`, `table-controls.tsx` | — | P4 | — | IMPLEMENTED (upstream) |
| Обновления: каналы, SHA-256, собственный сервер | Релизы JFT на GitHub + опциональный JFT Server | Нет проверки подписи | `app_auto_updater.rs` | Подпись minisign/Tauri | P5 | M | IMPLEMENTED (частично) |
| macOS Intel | — | Wayfern не поддерживает | — | Сборка с Chromium | P5 | M | IN PROGRESS |
| CI/CD JFT | Workflows upstream | Публикуют от имени вендора | `.github/workflows` | Новые workflows | P5 | M | TODO |
