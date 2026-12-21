# TODO

## P1
- [ ] Слить ветку движка Chromium после проверки (Engine Manager, изоляция, macOS Intel).
- [ ] Шифровать `proxy_settings.username/password` через `vault.rs` с миграцией существующих файлов.
- [ ] Импорт прокси из CSV; срок действия подключения и уведомление.
- [ ] Отдельный порт локального API по умолчанию (сейчас 10108, как у Donut).
- [ ] Переименовать строку лога `Donut started` → `JFT Browser started` (с обновлением тестов/доков).

## P2
- [ ] Слить `jft-server` + `deploy/` после проверки.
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
