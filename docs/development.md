# Сборка и проверка Rust-версии

## Подготовка среды

Для сборки под Windows x64 установите [Git](https://git-scm.com/), [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) с компонентами разработки классических приложений на C++, компилятором MSVC для x64 и Windows SDK, затем [Rust через rustup](https://rustup.rs/). Выберите стабильный набор инструментов `x86_64-pc-windows-msvc`. Для проверок нужны компоненты `rustfmt` и `clippy`.

Откройте PowerShell и проверьте окружение.

```powershell
rustc -vV
rustup component add rustfmt clippy
git clone --branch rewrite/rust https://github.com/fiksofficial/DynamicIsland.git
cd DynamicIsland
cargo build --release --locked
```

В выводе `rustc -vV` поле `host` должно содержать `x86_64-pc-windows-msvc`. Если компоновщик не находит `link.exe` или библиотеки Windows, проверьте компоненты MSVC и Windows SDK и повторите сборку из Developer PowerShell для Visual Studio.

Результат при стандартных настройках Cargo — `target\release\DynamicIsland.exe`. Для цели x64 MSVC в [настройках Cargo](../.cargo/config.toml) включено статическое связывание среды выполнения C++. Кадры устройств и манифест с поддержкой Per-Monitor DPI Awareness V2 уже внутри файла. Для текста и системных значков используются шрифты Windows, в том числе Segoe UI. Можно скопировать EXE в отдельную папку. Для обновления из приложения потребуется право записи в эту папку.

## Установщик

После сборки EXE запустите из корня проекта в PowerShell команду `.\installer\build.ps1 -FetchCompiler`. Скрипт загрузит [Inno Setup](https://jrsoftware.org/isinfo.php) из пакета Tools.InnoSetup 6.7.3 на NuGet, сверит SHA-256 и распакует компилятор в каталог сборки. Если компилятор уже установлен, укажите его путь через `-Compiler 'C:\Program Files (x86)\Inno Setup 6\ISCC.exe'`.

Готовый файл — `target\installer\DynamicIsland-Setup.exe`. Скрипт учитывает `CARGO_TARGET_DIR`. Номер версии берётся из Cargo.toml. Языки мастера — русский и английский. В установочную папку попадут EXE, описание конфиденциальности и сведения об используемых материалах. Удаление сохраняет настройки и убирает только ссылку автозапуска на этот экземпляр приложения.

Скрипт `.\installer\verify.ps1` во временной папке проверяет установку, регистрацию в Windows, совпадение SHA-256 и удаление. Он предназначен для чистой учётной записи без установленной копии. В Windows CI он выполняется после сборки пакета.

## Автоматические проверки

Выполните из корня репозитория.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --release --locked
```

Тесты охватывают таймер и приоритет звонка, выбор монитора, жесты, анализ звука, обработку текста песен и прогноза, состояние записи OBS, QR-коды и откат обновления. На Windows дополнительно проверяются отрисовка экранов и границы элементов управления при нескольких масштабах.

Для проверки собранного приложения войдите в обычный сеанс Windows с рабочим столом. PowerShell может сразу вернуть управление после запуска графического EXE, поэтому для коротких проверок удобно использовать `Start-Process -Wait`.

```powershell
$exe = (Resolve-Path .\target\release\DynamicIsland.exe).Path
$check = Start-Process -FilePath $exe -ArgumentList '--smoke-test' -Wait -PassThru
if ($check.ExitCode -ne 0) { throw "Ошибка проверки окна. Код $($check.ExitCode)" }

Start-Process -FilePath $exe -ArgumentList '--render target\screens --scale 1.5' -Wait
Start-Process -FilePath $exe -ArgumentList '--devices target\devices.json' -Wait
Get-Content .\target\devices.json
```

| Режим | Что проверяет |
| --- | --- |
| `--smoke-test` | Открывает настоящее окно, отправляет сообщения в его собственную очередь, проходит через меню, таймер, оформление и настройки, проверяет ввод города и завершается. Использует тестовые данные |
| `--render ПАПКА --scale 1.5` | Сохраняет прозрачные PNG всех состояний из `View::ALL` и отдельный `Bass.png`. Масштаб по умолчанию равен 1. Снимки строятся тем же кодом, который рисует окно |
| `--devices ФАЙЛ` | Записывает JSON с количеством экранов и их DPI, доступностью аудиовыхода и подписки на изменение громкости, количеством аудио- и медиасеансов, наличием батареи и поддержкой чтения режима «Не беспокоить». Громкость не меняется |

В JSON значение `null` у счётчика означает, что получить сведения не удалось. Значение `0` означает, что запрос удался и список пуст. Ошибки приложения можно искать в `%TEMP%\DynamicIsland.log`.

## Отладка интерфейса

```powershell
.\target\release\DynamicIsland.exe --demo
.\target\release\DynamicIsland.exe --view MediaBig
.\target\release\DynamicIsland.exe --view Headset --headset 70 --gadget Speaker
```

Запускайте примеры по одному. В `--demo` можно открывать меню и перематывать демонстрационный трек. Для выхода нажмите правой кнопкой и выберите «Закрыть остров». Параметр `--view` фиксирует конкретное состояние, клик левой кнопкой закрывает окно. Все имена состояний перечислены в [`src/app.rs`](../src/app.rs). Для `--gadget` доступны `Earbuds`, `Headphones` и `Speaker`.

Для проверки настоящего сигнала закройте работающий экземпляр и запустите `DynamicIsland.exe --timer 90`. Это обычный запуск с системными службами и таймером на 90 секунд. Сам по себе параметр `--headset` тоже не переводит приложение в деморежим.

### Что проверить вручную перед выпуском

- Включите два плеера, переключите источник через Ctrl + колесо и проверьте, как меняется громкость приложения и всей системы. Проверьте перемотку в плеере с поддержкой этой команды.
- Подключите Bluetooth-наушники, смените устройство вывода. Проверьте индикацию заряда на устройстве, которое передаёт эти данные Windows.
- На мониторах с разным масштабом проверьте привязку к активному окну и скрытие поверх полноэкранного приложения.
- Перетащите тестовый файл на полку и с неё в другую папку. Убедитесь, что оригинал остался на месте. Проверьте распознавание известного QR-кода в выделенной области.
- При включённом сервере WebSocket OBS запишите короткий тестовый ролик с паузой, затем проверьте переход в папку с видео через уведомление.
- Проверьте выбор города при отключённой геолокации и поведение острова без сети.

## Где что находится

| Код | Назначение |
| --- | --- |
| [`src/app.rs`](../src/app.rs), [`config.rs`](../src/config.rs), [`motion.rs`](../src/motion.rs) | Состояния, приоритеты, таймер, настройки и жесты |
| [`src/ui/`](../src/ui/) | Программная отрисовка с tiny-skia и ab_glyph, области нажатия, плеер, меню и тестовые кадры |
| [`src/windows/runtime.rs`](../src/windows/runtime.rs), [`window.rs`](../src/windows/window.rs), [`graphics.rs`](../src/windows/graphics.rs) | Очередь сообщений Win32, позиционирование, прозрачные окна и вывод пикселей |
| [`src/windows/services.rs`](../src/windows/services.rs) | Фоновые задачи и передача результатов в поток интерфейса |
| [`src/windows/media.rs`](../src/windows/media.rs), [`audio.rs`](../src/windows/audio.rs), [`src/spectrum.rs`](../src/spectrum.rs) | Медиасессии Windows, Core Audio, WASAPI и частотный анализ |
| [`src/lyrics.rs`](../src/lyrics.rs), [`weather.rs`](../src/weather.rs), [`obs.rs`](../src/obs.rs) | Подбор синхронного текста, прогноз погоды и клиент OBS WebSocket v5 |
| [`src/activity.rs`](../src/activity.rs), [`src/windows/shelf.rs`](../src/windows/shelf.rs), [`qr.rs`](../src/windows/qr.rs) | Прогресс операций, обмен файлами через OLE и распознавание QR |
| [`src/update.rs`](../src/update.rs), [`src/windows/instance.rs`](../src/windows/instance.rs) | Проверка релиза, замена EXE и передача управления новой версии |

## Обновления

Версия приложения берётся из [`Cargo.toml`](../Cargo.toml). В локальной сборке по умолчанию проверяются релизы `fiksofficial/DynamicIsland`. Для другого репозитория установите переменную среды `ISLAND_REPOSITORY` в формате `владелец/репозиторий` **до сборки**. В GitHub Actions значение берётся из `github.repository`.

[Процесс выпуска](../.github/workflows/release.yml) запускается для тегов вида `vX.Y.Z`. Номер тега должен соответствовать версии пакета. Для списка «Что нового» приложение читает первые шесть строк описания релиза, начинающихся с `- `.

Остров предлагает только более новую стабильную версию. Для установки нужен файл `DynamicIsland.exe` с ожидаемым адресом в выбранном репозитории, размером до 128 МиБ и метаданными `sha256`. После загрузки проверяются размер, заголовок `MZ` и контрольная сумма. Резервная копия сохраняется до подтверждения от новой версии, что она вывела первый кадр. Если замена или запуск завершаются ошибкой, приложение пытается вернуть прежний EXE.

## Графические материалы

В [`Gadgets/`](../Gadgets/) сохранены три листа из исходного проекта. Каждый лист содержит 81 кадр поворота с шагом 2°. Кадры подготовлены в Blender. Исходные модели на Sketchfab распространяются по [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

| Файл | Модель и автор | Изменения модели |
| --- | --- | --- |
| [`Earbuds.png`](../Gadgets/Earbuds.png) | [AirPods (3ᵉ génération)](https://sketchfab.com/3d-models/airpods-3e-generation-ed331e742ab944e683dcddd59ab0713e) · [polyman](https://sketchfab.com/Polyman_3D) | Убран кейс |
| [`Headphones.png`](../Gadgets/Headphones.png) | [Airpods max sky blue](https://sketchfab.com/3d-models/airpods-max-sky-blue-3d0643db08fc4ef89bda55a74077ece4) · [polyman](https://sketchfab.com/ely.haddad) | Наушники перекрашены в серебристый цвет |
| [`Speaker.png`](../Gadgets/Speaker.png) | [JBL Charge 3 speaker](https://sketchfab.com/3d-models/jbl-charge-3-speaker-661f85fe3e4048f59785b2a75ffa52f8) · [Aleksei Rozumnyi](https://sketchfab.com/Aleksei.Rozumnyi) | — |
