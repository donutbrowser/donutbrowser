# TODO

## P1
- [ ] Не запрашивать манифест Wayfern (`donutbrowser.com/wayfern.json`) при старте, если Wayfern не установлен и нет Wayfern-профилей.
- [ ] Chromium в REST API, MCP, шаблонах и массовом создании профилей.
- [ ] Шифровать `proxy_settings.username/password` через `vault.rs` с миграцией существующих файлов.
- [ ] Импорт прокси из CSV; срок действия подключения и уведомление.
- [ ] Отдельный порт локального API по умолчанию (сейчас 10108, как у Donut).
- [ ] Переименовать строку лога `Donut started` → `JFT Browser started` (с обновлением тестов/доков).

## P2
- [ ] Запустить Docker-стек `deploy/` целиком и проверить HTTPS, SeaweedFS, Grafana, скрипты.
- [ ] `jft-server`: шифрование TOTP-секретов, Valkey для rate limit, реестр расширений.
- [ ] Enterprise-вход в desktop-приложении, получение sync-токена от JFT Server.
- [ ] Политики организации (обязательный маршрут, запрет прямого подключения) из JFT Server.

## P3
- [ ] Локальный Cookie Bot: задания, сценарии, расписание, отчёты JSON/CSV/HTML без значений cookies.
- [ ] Swagger UI и `/api/v1` для локального API; квоты и права API-ключей.
- [ ] Переименовать SDK (`jftbrowser`, `@jft/sdk`).
- [ ] Корпоративные allow/deny-списки расширений.

## P4–P5
- [ ] Web Admin Panel.
- [ ] CPU/RAM на профиль, очередь и задержка запусков.
- [ ] JFT-workflows: lint, test, build-{windows,macos,linux,server}, docker, release, dependency-review, upstream-check.
- [ ] Проверка цифровой подписи обновлений.
