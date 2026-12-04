# Перенос Wieen на Rust — план и текущая подготовка

Цель: переписать **хостовую** часть (CLI + компилятор + GUI) на Rust, оставив
**агент** на C. Агент — единственная часть, которая обязана быть нативной,
внедряемой в процесс клиента и совместимой по ABI с `libroblox.so`; трогать
его незачем. Хост же — это «контроллер»: он компилирует Luau, говорит с
агентом по UNIX-сокету и показывает интерфейс. Его перенос даёт один
статический бинарник, отсутствие зависимости от Python/PyQt6/tkinter и меньше
мелких сбоев.

> Статус подготовки:
> - **Фаза 0 — FFI-линковка Luau: ГОТОВО** (см. раздел «PoC»). Rust компилирует
>   Luau в валидный байткод клиента (`0x0e` / LBC 14).
> - **Фаза 1 — `wieen-proto`: ГОТОВО** (см. раздел «Фаза 1»). Контейнер v1,
>   кадры сокета и маркеры портированы на Rust и **проверены байт-в-байт**
>   против C++-инструмента (3/3 кросс-теста, +10 юнит-тестов).
> - **Фаза 2 — `wieen-compiler`: ГОТОВО (для чистых сниппетов)**. Порт
>   `translate_opcodes` + `frame_parts`/`frame_loadstring`; 5/5 кросс-тестов
>   байт-в-байт против C++. Не портированы `rewrite_httpget`/`stop_returns`/
>   `split_script` (нужен Luau AST — фаза 2b).
> - **Фаза 3 — `wieen-cli`: ГОТОВО (end-to-end)**. `wieen 'return 6*7'` через
>   Rust-хост против живого C-агента вернул `42` и `5050` — весь путь
>   wrap+compile+translate+container+frame+socket+read без Python.
> - **Фаза 3 (полный цикл маркеров): ГОТОВО.** Rust-хост обслуживает
>   `\x00http:` (curl), `\x00fetch:` (curl+compile), `\x00file:` (flush_op +
>   snapshot + file_op), `\x00request:`, `\x00clipboard:`, `\x00asset:`,
>   `\x00key:`/`\x00mouse:` (ydotool) и `\x00compile:`, отвечая
>   `\x00compiled:`+bytecode. Проверено вживую: `game:HttpGet` → `Example
>   Domain`; `writefile`→`readfile` между чанками → `hi`; signal 11 = 0.
>   BOOTSTRAP и FILES_PRELUDE_BODY берутся из ассетов байт-в-байт.
>
- **Фаза B — нативный `translate` по умолчанию: ГОТОВО**. `compile()` в `main.rs` использует нативный `compile_client` (wrap+luau_compile+translate+container в процессе) для чистых сниппетов; C++-тул — только для `game:HttpGet`/`HttpPost` (AST-rewrite), `keep_upstream` и >8МиБ (split). Спавн процесса на каждый exec убран: `return 6*7` -> 42 за ~60 мс round-trip, HttpGet всё так же через тул.

- **Скорость — условный флеш: ГОТОВО**. `exec()` делает второй прогон (флеш файловых записей) только если скрипт может писать (`may_write`: токены writefile/appendfile/makefolder/delfile/delfolder/wax*/__wieen_fs). Read-only сниппет больше не платит второй resume-тик: ~66 мс -> ~32 мс round-trip (2x). Динамическая запись не теряется — её флешит prelude следующего exec.

- **Фаза speed #2 подтверждена in-game**: IY-лонч через Rust-хост -> `load ok=true err=nil`; probe -> `IY_LOADED=true heavy=1 cmdbar=true player=Powerspark4798`; signal11=0. Косметика `IY_LOADED` теперь видна (getgenv->_G). Итог скорости: ~66ms -> ~16ms (~4x). Фаза скорости ЗАКРЫТА.

> Остаются фазы 2b (нативный rewrite_httpget/split — сейчас эти пути идут
> через C++-инструмент), GUI и обновление README.

## 1. Границы: что НЕ переносим

| часть | файл | язык | переносить? |
|---|---|---|---|
| агент (инъекция, хук `preresume`, VM, сокет) | `src/agent/wieen_agent.c` | C | **нет**, остаётся как есть |
| хостовый CLI | `src/cli/wieen.py` | Python | да → Rust (фаза 3) |
| компилятор + перевод опкодов | `tools/wieen_compile.cpp` | C++ | да → Rust + FFI (фаза 2) |
| GUI | `src/gui/wieen_gui.py` | PyQt6 | да → Rust GUI (фаза 4, опционально) |

Агент и хост связаны **стабильным контрактом** (сокет + байткод-контейнер).
Пока контракт не меняется, хост можно переписывать независимо — а значит
Rust-хост можно тестировать рядом с текущим Python-хостом на том же агенте.

## 2. Контракт агент ↔ хост (стабильный)

### 2.1 Транспорт
- UNIX-сокет по пути `~/.var/app/org.vinegarhq.Sober/data/wieen/wieen.sock`.
- Кадр: `LE u32 (длина) + payload`. Ответ агента — тоже `LE u32 + payload`.
  (см. `_recv_exact` и `_run` в `wieen.py`.)
- `payload` — контейнер версии 1 (см. ниже), внутри — скомпилированный чанк.

### 2.2 Контейнер v1 (для чанка ≥ 0x118 байт)
Payload = `bytecode`, затем `0x10` байт нулевого паддинга, затем футер `0x18`:

```
pad[0x00..0x03] ^ pad[0x08..0x0b] == 0x946ac432
u16(footer[0x00])                == 0xc432
footer[0x02], footer[0x03]       == 0x6a, 0x01
footer[0x10..0x13]               == 0x016ac432 ^ 0x74171870
```

Чанк < `0x118` байт шлётся как есть (без контейнера). Реализация —
`with_container()` в `wieen_compile.cpp`; на стороне Rust это чистая функция
над `Vec<u8>`.

### 2.3 Исходящие host-вызовы из чанка (маркеры)
Чанк, выполняющийся в клиенте, не имеет своих I/O — он «просит» хост. Он
делает `coroutine.yield`, и маркер приходит хосту:

| маркер | смысл |
|---|---|
| `\1h:` | `game:HttpGet(url)` — хост скачивает текст |
| `\1f:` … `\31\31` | flush файлов рабочей папки |
| `\x00http:` | ответ на HttpGet |
| `\x00fetch:` | хост скачивает и компилирует (loadstring по URL) |
| `\x00file:` | файловые операции workspace |
| `\x00request:` | HTTP-запрос (`request`/`syn.request`) |
| `\x00clipboard:` | буфер обмена |
| `\x00asset:` | `getcustomasset` |
| `\x00key:` / `\x00mouse:` | ввод (ydotool) |
| `\x00compile:` | хост компилирует присланный источник |
| `\x00compiled:` | ответ с байткодом |

Точные строки — в `wieen.py` (`_run`, ~1660+) и в `wieen_agent.c`
(`memcmp(... "\1h:", 3)`, `"\x00" "http:"`, ~1700+). Перенос должен сохранять
эти маркеры байт-в-байт, иначе агент не поймёт хост.

### 2.4 Пайплайн компиляции (что делает хост на каждый `exec`)
1. `wrapped = BOOTSTRAP + source`, плюс `files_prelude()` (снимок
   workspace) и, при HttpGet, `kHttpPrelude`.
2. `luau_compile(wrapped)` → сырой LBC.
3. `translate_opcodes()` — переписать опкоды в нумерацию клиента
   (таблицы `kWireOpcode`/`kOpWords` из `opcode_map.h`; 95 опкодов,
   AUX-слово у двухсловных инструкций не трогать).
4. `with_container()` если ≥ `0x118`.
5. Длинный скрипт → `split_script()` + `frame_parts()` (или
   `frame_loadstring()` для `loadstring`).
6. Отправить кадр в сокет, прочитать ответ, обслуживать маркеры (§2.3).

## 3. PoC: линковка Luau из Rust (СДЕЛАНО)

`rust/crates/wieen-compiler-ffi` реально собирается и работает:

```
$ cargo build --offline && ./target/debug/wieen-compile-poc
shim abi marker = 0x5759454e (expect 0x5759454e)
compiled "return 6*7" -> 42 bytes, version byte = 0x0e
compiled "local t={} for i=1,10 do t[i]=i*i end return #t" -> 87 bytes, version byte = 0x0e
OK: version 0x0e (LBC 14), 42 bytes
```

Как устроено:
- `shim/wieen_shim.cpp` — `extern "C"` обёртка над `luau_compile`
  (`luacode.h`), чтобы Rust мог линковать C++-символ.
- `build.rs` (без внешних крейтов) зовёт `g++ -c` + `ar rcs`, затем
  `cargo:rustc-link-lib=static=Luau.{Compiler,Ast,Bytecode,Common}` +
  `stdc++`/`m`/`pthread`.
- `src/main.rs` — `compile_raw()` + проверка первого байта (`0x0e`), и
  распознавание того, что на синтаксическую ошибку `luau_compile` возвращает
  **текст ошибки** (та же ловушка, что даёт сообщение
  `bytecode version too old` — это просто первый байт ASCII-текста < 12).

Зависимость: собранный `work/luau-src/build-rel/libLuau.*.a` (его собирает
`tools/restore_build.sh`; при обновлении клиента — `make symbols`).

## 3.1 Фаза 1 — `wieen-proto` (ГОТОВО)

Крейт `rust/crates/wieen-proto` — стабильный контракт §2, портированный на Rust:

| модуль | что портировано | тесты |
|---|---|---|
| `container` | `with_container()` (порог `0x118`, `0x10` pad, футер `0x18`, mark/seed) | short/long/threshold/layout |
| `frame` | `LE u32 len + payload`, инкрементальный `FrameDecoder` для частичных `recv` | round-trip, split-across-reads, 2-in-1, empty |
| `marker` | `HostRequest` (`\x00http:`…`\x00compile:`), `YieldMarker` (`\1h:`…`\1m:`), `COMPILED` | classify_each, from_name, yield_prefixes |

Rust-выход **байт-в-байт** равен `build/wieen-compile` для короткого,
длинного (контейнерный путь) и сложного источника —
`cargo test` зелёный: **10 юнит-тестов + 3 кросс-теста**.

## 4. Фазы переноса

- **Фаза 0 (готово):** PoC FFI-компиляции.
- **Фаза 1 — `wieen-proto`:** контейнер v1, кадры сокета, маркеры (§2),
  юнит-тесты на байт-совпадение с `with_container()` из C++.
- **Фаза 2 — `wieen-compiler`:** FFI `luau_compile` (готово) + порт
  `translate_opcodes`, `split_script`, `frame_parts`, `frame_loadstring`.
  Критерий: для набора скриптов байткод Rust **байт-в-байт** равен выводу
  `build/wieen-compile` (сравнение hexdump).
- **Фаза 3 — `wieen-cli`:** `install/launch/status/exec/run/repl`,
  `files_prelude()` (снимок workspace), HttpGet/request/clipboard/asset/
  key/mouse через маркеры, `set_clipboard` на `wl-copy`/`xclip`.
  Критерий: `tools/selftest.py` и `tools/quick_test.py` проходят против
  Rust-хоста; IY грузится ровно один раз.
- **Фаза 4 (опц.) — `wieen-gui`:** редактор + консоль + кнопки
  ATTACH / MOMENTUM RUN / RUN. Кандидаты: `egui` (быстро, без Qt),
  `slint` (декларативный). Критерий: окно открывается, exec из UI работает.
- **Фаза 5 — упаковка:** один статический бинарник (musl или
  `-C target-feature=+crt-static` где применимо), `Makefile`-цели,
  `install_preload.sh` без изменений (агент тот же).

## 5. Риски и меры

| риск | мера |
|---|---|
| ABI/опкоды клиента меняются после апдейта | таблицы генерирует `tools/opcode_map.py`; порт читает те же `opcode_map.h` |
| `luau_compile` отдаёт текст ошибки как «байткод» | проверять `size>=2 && byte==0x0e` до трансляции (PoC уже так делает) |
| синхронизация prelude между Python и Rust | держать `FILES_PRELUDE_BODY` как ресурс-строку, сверять хэш в тесте |
| блокирующий ввод-вывод vs async | сеть/файлы простые — достаточно `std`; async (`tokio`) только если нужен параллельный REPL |
| регресс против текущего агента | гонять Rust-хост против **того же** `wieen_agent.so`, что и Python (контракт не трогаем) |

## 6. Тесты приёмки (переиспользуем существующие)
- `tools/selftest.py` — набор сниппетов против живого клиента.
- `tools/quick_test.py 'return typeof(game)' --raw`.
- Round-trip файлов: `writefile/appendfile/readfile` между exec'ами → `AAABBB`.
- Traversal блокируется, следующий exec жив.
- Clipboard: `toclipboard(...)` → `wl-paste`.
- IY: ровно одна загрузка в свежем VM → `IY_LOADED=true`, `heavy=1`, `signal 11=0`.

## 7. Каркас воркспейса

```
rust/
  Cargo.toml                     # workspace
  crates/
    wieen-compiler-ffi/          # PoC, готов
      Cargo.toml
      build.rs
      shim/wieen_shim.cpp
      src/main.rs
    wieen-proto/                 # фаза 1: контейнер, кадры, маркеры
    wieen-compiler/              # фаза 2: translate/split/frame
    wieen-cli/                   # фаза 3
    wieen-gui/                   # фаза 4 (опц.)
```

Сборка PoC:
```
cd rust && cargo build --offline
./target/debug/wieen-compile-poc
```

## 8. Фаза C — risk mode (в работе)

Флаг: `getgenv().__WIEEN_RISK` (по умолчанию **false**). Пока false — поведение
не меняется, детект-риск 0. Группа B UNC-тестов (`cache.*`, `debug.*`,
`hookfunction`/`hookmetamethod`, `getrawmetatable`/`setrawmetatable`/`setreadonly`,
`getgc`/`getreg`, `getconnections`, `getscriptbytecode`/`closure`/`hash`,
`decompile`, `getnamecallmethod`, `gethidden/sethiddenproperty`,
`getrender/setrenderproperty`, `getloadedmodules`, `getrenv`, `WebSocket.connect`,
`getcallbackvalue`, `crypt.encrypt`/`hash`) **невозможно** пройти на чистом Lua —
нужны движковые хуки в C-агенте, а это ровно то, что повышает палево. Поэтому —
только за флагом, выключенным по умолчанию.

Этапы C (каждый — отдельно, за флагом, с in-game проверкой + signal11=0):
- **C1 `debug.*`** — сделано (за `__WIEEN_RISK`). Клиентские `lua_getinfo`/
  `lua_getupvalue` не вызываются: символы в `libroblox.so` срезаны, а
  выравнивание по eh_frame нестабильно (в .so несколько копий VM и форк
  Roblox). Вместо этого агент читает TValue/Proto по стабильным смещениям
  после runtime-проверки указателей. Протокол: Lua-обёртка отдаёт настоящий
  объект `coroutine.yield(obj, a, b, c, "\1d:<op>")`, агент разбирает слоты
  над маркером (`top-32/-48/-64/-80`) и кладёт ответ в слот `obj`, выставляя
  `nargs`. Покрыто: `getinfo`, `getupvalue(s)`, `setupvalue`, `getconstant(s)`,
  `setconstant`, `getstack`, `setstack`, `getproto(s)`. Формат upvalue
  (inline `uprefs` vs `UpVal*`) калибруется на месте (`g_upval_layout`), иначе
  доступ не делается.
- **C2 `getgc`/`getreg`/`getrenv`**: обход global_State GC-объектов и registry.
- **C3 `getrawmetatable`/`setrawmetatable`/`setreadonly`**: чтение `Table->metatable`
  напрямую (в обход `__metatable`), снятие/установка readonly-флага.
- **C4 `hookfunction`/`hookmetamethod`/`newcclosure`**: патч C-замыканий и
  `__namecall`/метаметодов на уровне agent (это самый «палевный» этап).
- **C5 `getscriptbytecode`/`decompile`/`getscripthash`/`getconnections`/
  `getcallbackvalue`/`gethiddenproperty`/`getrenderproperty`/`WebSocket.connect`**:
  самые глубокие, по остаточному принципу.

Риск: C1–C2 умеренный, C3–C4 высокий, C5 очень высокий. По умолчанию всё OFF.
