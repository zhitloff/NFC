# Network File Commander

Двухпанельный файловый менеджер для локальной сети: устройства с этим
приложением находят друг друга, показывают свои каталоги и обмениваются файлами
напрямую, без облака и без интернета.

Идея взаимодействия взята из [LocalSend](https://github.com/localsend/localsend)
(multicast-обнаружение + REST API поверх HTTPS), но NFC — это **browse-протокол**:
удалённую файловую систему можно листать, а не только «пушить» в неё файлы.

## Стек

* **Ядро — Rust**: `tokio`, `axum`, `reqwest`, `socket2`, `rustls` (в планах).
* **Оболочка — Tauri 2**: одно приложение на Windows / macOS / Linux,
  с заделом на Android / iOS.
* **UI — Svelte 5 + Vite + TypeScript**.

Ядро не зависит от Tauri и переиспользуется мобильной оболочкой.

## Структура

```
crates/
  nfc-protocol/   типы протокола, нормализация виртуальных путей
  nfc-vfs/        трейт Vfs + LocalVfs (позже SAF / iOS bookmarks)
  nfc-discovery/  UDP multicast 224.0.0.167:53317
  nfc-server/     axum: browse / stat / download / upload / mkdir / rename / delete
  nfc-client/     HTTP-клиент с потоковой передачей и прогрессом
  nfc-core/       конфиг, идентичность, сервер + discovery + трансферы
src-tauri/        команды Tauri и проброс событий в webview
ui/               Svelte-интерфейс (две панели + очередь передач)
```

## Протокол

Обнаружение — JSON-анонсы в multicast-группе `224.0.0.167` на UDP-порту 53317:

```json
{ "info": { "alias": "Paul-PC", "fingerprint": "…", "port": 53317, "protocol": "http", "capabilities": { "browse": true, "download": true, "upload": true } },
  "announce": true, "goodbye": false }
```

`announce: true` — запрос, на него отвечают `announce: false`. Периодические
heartbeat-ы идут с `announce: false`, поэтому число сообщений растёт линейно,
а не квадратично. Молчащие дольше 30 секунд устройства пропадают из списка.

HTTP API (`/api/nfc/v1`):

| Метод | Маршрут | Назначение |
|---|---|---|
| GET | `/info` | идентичность пира |
| POST | `/register` | рукопожатие |
| POST | `/browse` | листинг каталога с пагинацией |
| GET | `/stat` | метаданные записи |
| GET | `/download` | поток файла, поддерживает `Range` |
| PUT | `/upload?path=&offset=` | поток файла, `offset` для докачки |
| POST | `/mkdir`, `/rename`, `/delete` | изменение (если пир разрешил) |

Виртуальные пути всегда абсолютные, `/`-разделители, `..` и `:` запрещены —
это защищает от выхода за пределы расшаренного каталога на любом бэкенде.

## Запуск

Нужны Rust (stable, MSVC на Windows), Node.js 20+ и WebView2 (на Windows 10/11
уже стоит).

```powershell
cd ui
npm install

cd ..
.\ui\node_modules\.bin\tauri.cmd dev
```

`@tauri-apps/cli` уже в devDependencies, отдельно ставить `cargo-tauri` не нужно.
Запускать нужно из корня проекта (Tauri CLI ищет `src-tauri`), а фронтенд он
поднимает сам в `ui/`.

Для проверки без сборки Tauri:

```powershell
cargo test --workspace
```

### Портативная сборка под Windows

```powershell
.\scripts\build-portable.ps1
```

Скрипт делает release-сборку и кладёт готовый файл в
`dist\windows\NetworkFileCommander.exe` — один exe, без инсталлятора, фронтенд
вшит внутрь.

Tauri рисует интерфейс через системный **WebView2**. В Windows 10 (1803+) и
Windows 11 он уже есть. Если на машине его нет (LTSC, Server, урезанные сборки —
приложение покажет «Could not find the WebView2 Runtime»), есть два пути:

1. Поставить рантайм один раз — ~2 минуты:
   <https://go.microsoft.com/fwlink/p/?LinkId=2124701>
   либо тихо: `MicrosoftEdgeWebview2Setup.exe /silent /install`.

2. Собрать полностью автономную папку: скачать **Fixed Version** runtime на
   <https://developer.microsoft.com/microsoft-edge/webview2/>, распаковать cab
   (`expand -F:* file.cab .`) и передать папку скрипту:

   ```powershell
   .\scripts\build-portable.ps1 -WebView2Runtime "C:\...\Microsoft.WebView2.FixedVersionRuntime.140.0.3485.44.x64"
   ```

   На выходе `dist\windows\` содержит `NetworkFileCommander.exe` и
   `WebView2Runtime\` — эту папку можно копировать целиком, ничего не
   устанавливая (около 180 МБ).

### Проверка «сам с собой»

1. Запустите два экземпляра приложения (можно на одной машине — сокеты
   настраиваются с `SO_REUSEADDR`).
2. В одном экземпляре укажите другой alias через `config.json`.
3. Устройство появится в списке сверху; выберите его, откройте каталог,
   скачайте или отправьте файл.

Если устройства не видны — проверьте, что сеть в Windows помечена как
«частная», и разрешите приложению трафик в брандмауэре (порт 53317/TCP+UDP).

## Где что лежит

Настройки и идентичность:

* Windows: `%APPDATA%\nfc\NetworkFileCommander\config\`
* macOS: `~/Library/Application Support/dev.nfc.NetworkFileCommander/`
* Linux: `~/.config/networkfilecommander/`

Скачанные файлы: `~/Downloads/NetworkFileCommander`.

## Безопасность: текущее состояние

Сейчас транспорт — **открытый HTTP** в доверенной локальной сети. Это осознанное
ограничение первого этапа, не финальное состояние:

* любой в сети может прочитать расшаренный каталог;
* запись/удаление включены, если `allowWrites = true`;
* нет PIN и подтверждения на устройстве.

Дальше по плану: TLS с самоподписанным сертификатом, fingerprint = SHA-256
сертификата, pinning при первом подключении (TOFU), PIN на устройство и
подтверждение операций записи.

До этого не выставляйте приложение в гостевые/публичные сети.

## Ограничения текущего MVP

* нет TLS (см. выше);
* папки не скачиваются и не отправляются целиком — только файлы;
* нет превью, поиска, корзины и сравнения каталогов;
* нет докачки при обрыве (сервер принимает `offset`, клиент его пока не
  использует);
* mDNS/Bonjour-адаптер для iOS не реализован.

## Дорожная карта

1. TLS + pinning + PIN.
2. Рекурсивная отправка/скачивание папок, очередь, пауза, докачка.
3. Выбор расшаренного каталога в UI, права на запись, корзина.
4. Поиск, превью, избранные устройства, автоподключение.
5. Адаптивный layout и мобильная оболочка (Tauri 2 mobile, SAF/Kotlin,
   Bonjour/Swift).
