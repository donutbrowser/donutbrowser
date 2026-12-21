# Установка JFT Browser

> [!IMPORTANT]
> На 21.12.2026 у JFT Browser **нет опубликованных релизов**. Конвейер выпуска
> (`.github/workflows/release.yml`) готов, но ещё не запускался. Пока приложение
> устанавливается сборкой из исходников — см. [DEVELOPMENT.md](DEVELOPMENT.md).
> Разделы ниже описывают, как будут выглядеть релизы, и отмечают, что не проверено.

## Где брать сборки

Релизы публикуются на странице
<https://github.com/JFT-git/donutbrowser/releases>. Конвейер создаёт релиз как
черновик; сопровождающий проверяет его и публикует. Встроенное обновление видит
только опубликованные релизы.

Файлы релиза (имена Tauri, пробел заменён точкой; `<v>` — версия, например `0.38.0`):

| Платформа | Файл | Проверено |
| --- | --- | --- |
| macOS Apple Silicon | `JFT.Browser_<v>_aarch64.dmg`, `JFT.Browser_<v>_aarch64.app.zip` | локальная debug-сборка `.app` на macOS 27 arm64 |
| macOS Intel | `JFT.Browser_<v>_x64.dmg`, `JFT.Browser_<v>_x64.app.zip` | только запуск под Rosetta 2, не на настоящем Intel Mac |
| Windows x64 | `JFT.Browser_<v>_x64-setup.exe` (NSIS), `JFT.Browser_<v>_x64_en-US.msi` | не собиралось |
| Linux x64 | `JFT.Browser_<v>_amd64.deb`, `JFT.Browser_<v>_amd64.AppImage` | не собиралось |
| Все | `SHA256SUMS.txt`, SBOM `*.cdx.json` (CycloneDX) | формат проверен локально |

Серверные компоненты в релиз приложения не входят: их ставят Docker-образами
`ghcr.io/jft-git/jft-server` и `ghcr.io/jft-git/donut-sync` (см. [DEPLOYMENT.md](DEPLOYMENT.md)).

## Проверка загрузки

Каждый релиз содержит `SHA256SUMS.txt`. Проверьте файл до установки:

```bash
# Linux
sha256sum -c SHA256SUMS.txt --ignore-missing
# macOS
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

```powershell
# Windows: сравните вывод со строкой файла в SHA256SUMS.txt
Get-FileHash .\JFT.Browser_0.38.0_x64-setup.exe -Algorithm SHA256
```

Происхождение сборки (подпись GitHub Actions, нужен `gh`):

```bash
gh attestation verify JFT.Browser_0.38.0_amd64.deb --repo JFT-git/donutbrowser
```

Встроенное обновление делает ту же проверку SHA-256 само и отказывается
устанавливать релиз без `SHA256SUMS.txt`. Цифровая подпись обновлений не
проверяется (см. [SECURITY.md](../SECURITY.md)).

## macOS

1. Откройте DMG и перетащите **JFT Browser** в «Программы».
2. Первый запуск. Сборки подписываются и нотаризуются, только если в CI заданы
   секреты Apple (`build-macos.yml`). Неподписанное приложение Gatekeeper
   блокирует: откройте **Системные настройки → Конфиденциальность и
   безопасность** и нажмите «Всё равно открыть» для JFT Browser. Сначала
   сверьте контрольную сумму.
3. Приложение может запросить доступ к микрофону и камере — он нужен сайтам в
   профилях; разрешения описаны в `src-tauri/Info.plist`.

Intel Mac: работает только движок Chromium, у Wayfern нет сборки для x86_64
([ENGINES.md](ENGINES.md#macos-intel-x86_64)). Встроенное обновление на Intel Mac
не работает: оно ищет только DMG для Apple Silicon (`app_auto_updater.rs`).

## Windows

- **NSIS** (`*-setup.exe`) — основной установщик; Tauri по умолчанию ставит его
  для текущего пользователя.
- **MSI** — для развёртывания средствами администрирования.

Сборки не подписаны (сертификата Authenticode нет), поэтому SmartScreen
показывает предупреждение: **Подробнее → Выполнить в любом случае** — после
проверки контрольной суммы.

> [!WARNING]
> Не проверено на Windows. Встроенное обновление выбирает файл в порядке
> MSI → EXE → ZIP (`app_auto_updater.rs`), поэтому установку из NSIS оно может
> обновить через MSI. MSI не выполняет хук NSIS, который останавливает
> `donut-proxy.exe` перед заменой файлов (`src-tauri/installer-hooks.nsh`).
> Пока это не исправлено, держитесь одного типа установщика и при сбоях
> обновляйте вручную тем же установщиком.

Портативной ZIP-сборки у JFT Browser нет.

## Linux

Сборка делается на Ubuntu 22.04, поэтому нужен glibc 2.35 или новее.

```bash
# Debian, Ubuntu и производные
sudo apt install ./JFT.Browser_0.38.0_amd64.deb
```

Пакет зависит от `xdg-utils`, `libxdo3`, `libayatana-appindicator3-1`
(`src-tauri/tauri.conf.json`). Репозитория apt/rpm у JFT нет; RPM в релиз не
входит, хотя `tauri.conf.json` умеет его собирать.

AppImage:

```bash
chmod +x JFT.Browser_0.38.0_amd64.AppImage
./JFT.Browser_0.38.0_amd64.AppImage
```

AppImage не обновляется сам: приложение сообщает о новом релизе, файл нужно
заменить вручную. При ошибках запуска — [TROUBLESHOOTING.md](TROUBLESHOOTING.md#linux-appimage).

Flatpak и Snap в JFT не собираются (манифесты в `packaging/` и `snap/` остались от
upstream и не адаптированы).

## Рядом с Donut Browser

JFT Browser ставится параллельно с Donut Browser и не делит с ним данные:
другой идентификатор (`com.jft.browser`), исполняемый файл `jft-browser`,
каталоги `JFTBrowser`, свои записи в реестре Windows и `.desktop`-файл Linux.

## Где хранятся данные

| ОС | Данные (профили, настройки, движки) | Журналы |
| --- | --- | --- |
| macOS | `~/Library/Application Support/JFTBrowser/` | `~/Library/Logs/com.jft.browser/JFTBrowser.log` |
| Linux | `~/.local/share/JFTBrowser/` | `~/.local/share/com.jft.browser/logs/JFTBrowser.log` |
| Windows | `%LOCALAPPDATA%\JFTBrowser\` | `%LOCALAPPDATA%\com.jft.browser\logs\JFTBrowser.log` |

Debug-сборки (`pnpm tauri dev`) пишут в `JFTBrowserDev` и `JFTBrowserDev.log`.
Кэш (служебные файлы прокси-воркеров, DNS-списки) — в системном каталоге кэша
(`~/Library/Caches/JFTBrowser`, `~/.cache/JFTBrowser`; на Windows — тот же
`%LOCALAPPDATA%\JFTBrowser`). Переопределение каталогов — [CONFIGURATION.md](CONFIGURATION.md#3-переменные-окружения-приложения).

## Удаление

Удалите приложение средствами ОС. Каталоги данных и журналов при этом
остаются; чтобы удалить профили и настройки, удалите их вручную (это
необратимо).

## Обновления

Стабильная сборка раз в час проверяет последний опубликованный релиз
`JFT-git/donutbrowser` (репозиторий задаётся при сборке переменной
`JFT_RELEASES_REPO`) и, если задан, сервер обновлений организации
([CONFIGURATION.md](CONFIGURATION.md#2-режим-работы)). Сборки разработки
(`dev-…`) не обновляются. Автообновление отключается в **Настройки →
Дополнительно → Отключить автообновление приложения**.

## Сервер

Установка `jft-server`, `donut-sync`, PostgreSQL, S3 и мониторинга одной
командой — [DEPLOYMENT.md](DEPLOYMENT.md).
