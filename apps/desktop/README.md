# Табло «Своей игры»

Приложение на Tauri 2 для большого экрана: комната с QR-кодами, табло, вопрос с таймером, счёт.

![Табло](docs/board.png)

| Комната | Кто отвечает | Правильный ответ |
| --- | --- | --- |
| ![Комната](docs/lobby.png) | ![Отвечает игрок](docs/answering.png) | ![Правильный ответ](docs/reveal.png) |

| Аукцион | Финал | Итоги |
| --- | --- | --- |
| ![Аукцион](docs/auction.png) | ![Финал](docs/final.png) | ![Итоги](docs/results.png) |

Телефоны: выбор вопроса, кнопка и экран ведущего.

![Телефоны](docs/phones.png)

## Сборка на macOS

Нужны macOS 12 или новее, инструменты командной строки Xcode, [Rust](https://rustup.rs) и Node.js
(только ради `npx`, самому приложению он не нужен).

```sh
xcode-select --install
cd apps/desktop/src-tauri
npx @tauri-apps/cli@2 build
```

Готовые файлы появятся в корне репозитория: `target/release/bundle/macos/Svoyak.app` и
`target/release/bundle/dmg/`.

Одна сборка для Apple Silicon и Intel:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npx @tauri-apps/cli@2 build --target universal-apple-darwin
```

Готовая сборка для скачивания и первый запуск описаны в
[docs/install-macos.md](../../docs/install-macos.md). У приложения локальная подпись, чтобы открывать его
без предупреждения, нужны сертификат Apple Developer и
[нотаризация](https://v2.tauri.app/distribute/sign/macos/).

Новый выпуск собирается сам, когда в репозитории появляется тег вида `v0.3.0`, в том числе когда релиз
с таким тегом опубликован на сайте GitHub.

## Запуск при разработке

```sh
cd apps/desktop/src-tauri
npx @tauri-apps/cli@2 dev
cargo test
```

В Linux сначала поставьте `libwebkit2gtk-4.1-dev` и `librsvg2-dev`.

## Партия целиком для проверки

`e2e/play.mjs` подключает к запущенному приложению ведущего и трёх игроков в браузерах размером с телефон
и доигрывает партию до финала. Та же проверка идёт на macOS в GitHub Actions, снимки экрана лежат в
артефактах `screenshots-*`.

```sh
npm install --prefix e2e --no-save playwright && npx --prefix e2e playwright install webkit
../../target/debug/svoyak-desktop > app.log &
node e2e/play.mjs app.log screenshots
```

Без `tauri dev` приложение для этого собирается с `--features tauri/custom-protocol`.

## Проверка внешнего вида

`e2e/board.mjs` рисует в браузере все экраны табло, в том числе с длинными текстами и десятью игроками, и
проверяет, что ничего не вылезает за край. С папкой в аргументе сохраняет снимки.

## Устройство

- `ui/`: окно на HTML, CSS и JavaScript без сборщика. Рисует состояние партии, правил не знает.
- `ui/theme.css`: шрифты и цвета табло и редактора. Телефоны берут свои из `crates/room/web`.
- `src-tauri/src/lib.rs`: запускает комнату и партию, пересылает их состояние в окно.
- `ui/editor.*` и `src-tauri/src/editor.rs`: редактор паков, проверяется тестом `e2e/editor.mjs`.
- `src-tauri/src/library.rs`: паки в папке данных приложения и импорт `.siq`.

Партию ведёт крейт `svoyak-session`, телефоны обслуживает `svoyak-room`. Табло видят все, поэтому
правильный ответ приходит в окно только после того, как вопрос разыгран, а код ведущего скрыт, пока
его не попросят.

В Linux окно не проигрывает звук и видео из паков: WebKitGTK не умеет читать их через протокол Tauri.
