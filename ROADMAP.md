# ROADMAP — JFT Browser

| Этап | Содержание | Приоритет | Статус |
|---|---|---|---|
| 1 | Аудит, лицензии, базовая сборка | P0 | COMPLETED |
| 2 | Ребрендинг, совместная установка, режимы Local/Self-Hosted/Enterprise | P1 | IMPLEMENTED |
| 3 | Открытый движок Chromium, Engine Manager, автотест изоляции | P1 | TESTED |
| 4 | Шифрование учётных данных прокси, CSV-импорт, срок действия подключений | P1 | TODO |
| 5 | `jft-server`: пользователи, организации, RBAC, квоты, аудит, API-ключи, обновления; `deploy/` | P2 | TESTED (стек Docker не запускался) |
| 6 | Enterprise-вход в desktop, sync-токен от JFT Server, политики | P2 | TODO |
| 7 | Cookie Bot для тестирования сессий (локальный, allowlist доменов) | P3 | TODO |
| 8 | REST API `/api/v1` + Swagger UI, SDK Python/TS | P3 | TODO |
| 9 | Extension Manager: корпоративные allow/deny-списки | P3 | TODO |
| 10 | Web Admin Panel (React, TanStack, shadcn) | P4 | TODO |
| 11 | Мониторинг ресурсов профилей, очередь запусков | P4 | TODO |
| 12 | CI/CD JFT, подпись обновлений, сборки Windows/Linux/macOS (вкл. Intel) | P5 | TODO |
| 13 | Нагрузочное тестирование, документация, релиз | P5 | TODO |
