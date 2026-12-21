# TODO

## P1
- [ ] Windows: встроенное обновление предпочитает MSI даже для установки из NSIS `.exe`, а MSI не останавливает `donut-proxy.exe` перед заменой — выбирать установщик того же типа или убрать MSI из релизов.
- [ ] Вернуть «Отправить отзыв» с отправкой на JFT Server (сейчас отключено: отправляло в облако вендора).
- [ ] Не запрашивать манифест Wayfern (`donutbrowser.com/wayfern.json`) при старте, если Wayfern не установлен и нет Wayfern-профилей.
- [ ] Chromium в REST API, MCP, шаблонах и массовом создании профилей.
- [x] Шифровать учётные данные прокси с миграцией существующих файлов.
- [ ] Хранить ключ установки в системном keychain (macOS Keychain / Credential Manager / Secret Service).
- [ ] Импорт прокси из CSV; срок действия подключения и уведомление.
- [ ] Отдельный порт локального API по умолчанию (сейчас 10108, как у Donut).
- [ ] Переименовать строку лога `Donut started` → `JFT Browser started` (с обновлением тестов/доков).

## P2
- [ ] Запустить Docker-стек `deploy/` целиком и проверить HTTPS, SeaweedFS, Grafana, скрипты.
- [ ] `jft-server`: шифрование TOTP-секретов, Valkey для rate limit, реестр расширений.
- [x] Enterprise-вход в desktop-приложении, получение sync-токена от JFT Server.
- [ ] Переводы строк Enterprise-входа на de/es/fr/ja/ko/pt/tr/vi/zh (сейчас английский текст).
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
