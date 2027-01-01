# Windows x64 · BloodCode 0.5.0 and OpenCode 2.7.0

[English tables](results.en.md) · [Таблицы на русском](results.ru.md) · [Методика](#методика)

| Raw measurements | What was timed |
|---|---|
| [api.csv](api.csv) | Server process start through a valid `/api/info` response, file search, project and session data, simulated chat, CPU and memory |
| [desktop.csv](desktop.csv) | Rune startup trace with an already running server. `pixels.stable` lacks paired readings and is excluded. |
| [terminal.csv](terminal.csv) | Process launch through CLI `--version` exit, plus a separate test from PTY creation to command output including resize, ticket and WebSocket setup |

The test rotated app order on one Windows x64 PC and used isolated profiles. The dataset had 40 projects, 4,800 sessions, 10,000 messages and 8,000 files. Each of the 16 timing metrics has 15 observations per app after warm-up. The median is the eighth sorted sample. The nearest-rank p95 is the fifteenth. Each row has a separate linear scale from zero to the larger value. Ratios divide OpenCode by BloodCode before rounding. Small differences may reflect run-to-run variation.

The seven single observations cover first start on an empty profile, accumulated server CPU time for each test phase and server process memory. The read and chat CPU counters cover the whole phase, including chat setup and warm-up. Each memory peak is cumulative since process start. The chat tests replay a fixed local response and report elapsed time for the entire batch. No model inference, output quality or macOS speed was measured here.

`BloodCode` denotes Windows 0.5.0 development builds linked to the Blood library via a DLL. The server and desktop runs preceded the final PTY history and CLI split. Terminal tests followed those changes. `Windows05` in the API file is the earlier Rust build without Blood. Its median server start was 27.93 ms, compared with 25.91 ms with Blood and 171.82 ms in OpenCode. Most of the startup gain was already present in the Rust build. These tests compare apps, not language implementations.

## Методика

На одном компьютере с Windows x64 использовали отдельные профили и чередовали порядок запуска. В тестовой базе было 40 проектов, 4 800 сессий, 10 000 сообщений и 8 000 файлов. По каждой из 16 операций после прогрева собрали 15 замеров на приложение. Медиана соответствует восьмому значению в упорядоченном ряду, p95 — пятнадцатому. Каждая строка имеет линейную шкалу от нуля до большего значения. Коэффициент рассчитан делением результата OpenCode на результат BloodCode до округления. Небольшие различия могут объясняться разбросом между прогонами.

- Запуск сервера измеряли до ответа `/api/info` с верным идентификатором процесса. Окно открывали при работающем сервере. Метку `pixels.stable` исключили из сравнения, поскольку у BloodCode нет парных значений.
- Для CLI измеряли время до завершения `--version`. Для терминала измеряли время от создания PTY до получения ответа команды, включая изменение размера, выдачу билета и подключение WebSocket.
- Чат получал один и тот же ответ от локального имитатора. Измеряли время до завершения всей группы запросов. Эти данные ничего не говорят о скорости генерации модели, качестве ответов и производительности на Mac.
- Семь разовых измерений охватывают запуск с пустой базой, суммарное время CPU процесса сервера за этапы чтения и чата, а также его память. Время CPU для чата включает подготовку и прогрев. Пиковые значения памяти накоплены с момента запуска процесса.
- `BloodCode` обозначает промежуточные сборки Windows 0.5.0 с библиотекой Blood через DLL. API и интерфейс замеряли до переноса истории PTY и выделения CLI в отдельный пакет. Терминал проверяли после этих изменений. В `api.csv` также есть `Windows05` — более ранняя сборка на Rust без Blood. Сервер уже тогда запускался за 27,93 мс против 25,91 мс с Blood и 171,82 мс у OpenCode. Основное ускорение запуска появилось до подключения Blood.

## Rebuild the charts / Построить графики

Run from the repository root with Node.js 24. Команда пересчитывает графики и таблицы из трёх файлов CSV.

```sh
node docs/bloodcode/benchmarks/windows-0.5/render.mjs
```

[Server benchmark](https://github.com/Hqzdev/BloodCode/blob/afb793b8996f5fce2434474edb9c83d6af1c5e28/packages/server-rs/scripts/benchmark.mjs) · [Desktop](https://github.com/Hqzdev/BloodCode/blob/afb793b8996f5fce2434474edb9c83d6af1c5e28/packages/server-rs/scripts/compare-desktop.mjs) · [Terminal](https://github.com/Hqzdev/BloodCode/blob/afb793b8996f5fce2434474edb9c83d6af1c5e28/packages/server-rs/scripts/compare-terminal.mjs)
