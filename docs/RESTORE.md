# Восстановление из резервной копии

Восстановление базы заменяет все таблицы содержимым копии в одной транзакции
(`pg_restore --clean --if-exists --single-transaction --exit-on-error`): при
любой ошибке база остаётся как была. Перед восстановлением проверяется, что
размер и SHA-256 дампа совпадают с манифестом; повреждённый файл не
восстанавливается.

После восстановления сессии, API-ключи и пользователи — те, что были в момент
копии. Изменения, сделанные позже, теряются (кроме записей журнала о самом
восстановлении).

## Обычный случай: тот же сервер

```bash
cd /opt/jft/deploy
./restore.sh --list            # id, время, размер, sha256, файл
./restore.sh <backup-id>       # спросит подтверждение: введите id ещё раз
```

Сценарий:

1. останавливает `donut-sync` и `jft-server`;
2. выполняет `jft-server backup restore <id> --yes` в отдельном контейнере
   (миграции применяются после восстановления, если копия старее кода);
3. запускает стек и `healthcheck.sh`.

## Копия только на хосте (новый сервер, потерян том)

```bash
./install.sh --no-start        # если это новый сервер: сначала верните .env и secrets/ из архива конфигурации
./restore.sh <backup-id> --from-host
```

`--from-host` копирует `backups/jft-backup-…-<id>.dump` и
`backups/jft-backup-<id>.json` в том `jft_backups`, затем восстанавливает.

## Вместе с хранилищем S3

```bash
./restore.sh <backup-id> --storage seaweedfs-20261221T031500Z.tar.gz
```

Том SeaweedFS очищается и заполняется из архива. Берите архив, сделанный в
то же время, что и дамп базы, иначе реестр и хранилище разойдутся (например,
профили, созданные после копии базы, останутся в S3 без записи в реестре).

## Через API

Только Super Administrator с сессией (не API-ключ), id повторяется в теле:

```bash
curl -s -X POST -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  https://api.example.org/api/v1/backups/<id>/restore -d '{"confirm":"<id>"}'
```

Работающий сервер продолжает обслуживать запросы; на время восстановления
запросы к затронутым таблицам ждут блокировок. Для крупных баз используйте
`restore.sh` (с остановкой сервисов).

## Конфигурация

Архив `config-<время>.tar.gz` (`backup.sh --with-config`) содержит `.env` и
`secrets/`:

```bash
cd /opt/jft/deploy
tar -xzf backups/config-20261221T031500Z.tar.gz
chmod 700 secrets && chmod 644 secrets/* && chmod 600 .env
```

Восстанавливайте конфигурацию до запуска стека: тот же
`secrets/sync_jwt_private.pem` нужен, чтобы выданные устройствам токены
синхронизации продолжили работать, а тот же пароль PostgreSQL — чтобы
jft-server подключился к сохранённому тому базы.

## Проверка после восстановления

```bash
./healthcheck.sh
curl -s https://api.example.org/api/v1/ready
```

Затем войдите администратором, проверьте `GET /api/v1/orgs`, выборочно
профили и журнал (`GET /api/v1/audit?action=backup.restore`).
