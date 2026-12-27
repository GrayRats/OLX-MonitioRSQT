# Сборка OLX-RadaRS-QT

## Linux (x86_64)

Нужно:
- Rust 1.85 или новее (edition 2024), `cargo`;
- Qt 6.12 LTS (`qt6-base`, `qt6-declarative`), компилятор C++;
- OpenSSL не нужен: HTTP-клиент работает на rustls.

```sh
cargo build --release                         # программа с окном
cargo build --release --no-default-features   # только сервер, без Qt
./target/release/olx-radars-qt                # окно
./target/release/olx-radars-qt --headless     # без окна
```

Проверка перед выпуском:

```sh
cargo test
cargo clippy --all-targets
```

## Windows 11 (x86_64) — кросс-сборка на Linux

Результат: `olx-radars-qt.exe` с окном. Проверено в Wine 11 (режим `--headless` и окно в offscreen-режиме).

Нужно:
- MinGW-w64 GCC (`x86_64-w64-mingw32-gcc`, `x86_64-w64-mingw32-g++`, `x86_64-w64-mingw32-ar`);
- Rust-цель: `rustup target add x86_64-pc-windows-gnu`;
- Qt 6.12.1 под MinGW, собранная из исходников (в репозиториях Arch её нет);
- Qt 6.12.1 для Linux (хостовые инструменты `moc`, `rcc`, `uic`, `qmltyperegistrar`, `qmlcachegen`);
- Wine 11 для проверки.

### 1. Qt 6.12.1 под MinGW

Исходники с `download.qt.io` (`qtbase`, `qtshadertools`, `qtdeclarative`, версия 6.12.1). Нужен файл `mingw-w64.cmake`:

```cmake
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER x86_64-w64-mingw32-gcc)
set(CMAKE_CXX_COMPILER x86_64-w64-mingw32-g++)
set(CMAKE_RC_COMPILER x86_64-w64-mingw32-windres)
set(CMAKE_FIND_ROOT_PATH /usr/x86_64-w64-mingw32)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)   # только для qtbase
```

Для `qtdeclarative` и `qtshadertools` строку `..._PACKAGE ONLY` убрать и добавить корни поиска `-DCMAKE_FIND_ROOT_PATH="$PREFIX;/usr/x86_64-w64-mingw32"`.

`qtbase` (каталог сборки отдельно от исходников; `PREFIX` — каталог установки, например `~/qt-win`):

```sh
cmake -G Ninja -S qtbase-everywhere-src-6.12.1 -B build-win-base \
  -DCMAKE_TOOLCHAIN_FILE=$PWD/mingw-w64.cmake -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX=$PREFIX -DQT_HOST_PATH=/usr \
  -DFEATURE_dbus=OFF -DFEATURE_openssl=OFF \
  -DFEATURE_system_zstd=OFF -DFEATURE_system_doubleconversion=OFF \
  -DFEATURE_system_pcre2=OFF -DFEATURE_system_harfbuzz=OFF -DFEATURE_system_freetype=OFF \
  -DFEATURE_system_zlib=OFF -DFEATURE_system_png=OFF -DFEATURE_system_jpeg=OFF -DFEATURE_system_sqlite=OFF \
  -DQT_BUILD_TESTS=OFF -DQT_BUILD_EXAMPLES=OFF
cmake --build build-win-base --parallel && cmake --install build-win-base
```

Системные библиотеки Linux отключены, чтобы Qt взяла свои встроенные копии. Сборка занимает около 15 минут на 12 ядрах.

Затем по той же схеме `qtshadertools` и `qtdeclarative` с `-DQt6_DIR=$PREFIX/lib/cmake/Qt6` и `-DCMAKE_FIND_ROOT_PATH="$PREFIX;/usr/x86_64-w64-mingw32"`. `qtdeclarative` собирается около 20 минут.

### 2. Прокси для инструментов cxx-qt

`qtbridge` ищет `qtpaths` в хостовых каталогах Qt и получает из них пути Linux, а не Windows. Поэтому нужен каталог-посредник `shim`:

- симлинки на хостовые инструменты: `ln -s /usr/lib/qt6/<tool> shim/`;
- `shim/qtpaths`: скрипт `exec $PREFIX/bin/qtpaths "$@"`;
- `shim/qmake6`: скрипт, который на `-query QT_HOST_*` печатает `$PWD/shim`, а на остальное вызывает `$PREFIX/bin/qmake6 "$@"`.

### 3. Сборка программы

```sh
QMAKE=$PWD/shim/qmake6 \
CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++ \
AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-g++ \
cargo build --release --locked --target x86_64-pc-windows-gnu
```

### 4. Рабочий каталог для Windows

Рядом с `olx-radars-qt.exe` положить:
- DLL Qt: `$PREFIX/bin/Qt6*.dll`;
- рантайм MinGW: `libstdc++-6.dll`, `libgcc_s_seh-1.dll`, `libwinpthread-1.dll` (из `/usr/x86_64-w64-mingw32/bin`);
- каталоги `$PREFIX/plugins` и `$PREFIX/qml`;
- файл `qt.conf`:

```ini
[Paths]
Prefix=.
Plugins=plugins
QmlImports=qml
```

### 5. Проверка в Wine 11

```sh
export WINEPREFIX=$HOME/wineprefix WINEDEBUG=-all
wineboot -i                                    # один раз
OLX_RADARS_QT_HOME=$(mktemp -d) OLX_RADARS_QT_OFFLINE=1 \
  wine olx-radars-qt.exe --headless            # без окна
QT_QPA_PLATFORM=offscreen OLX_RADARS_QT_OFFLINE=1 \
  wine olx-radars-qt.exe                       # окно без экрана
```

Первый запуск выводит миграции базы; ошибок QML и исключений быть не должно. Код выхода 124 означает, что программа работала до остановки по таймеру.

## Данные и настройки

- Папка данных: `~/.local/share/olx-radars-qt` (Linux); `OLX_RADARS_QT_HOME` задаёт другую.
- Остальные переменные (`OLX_RADARS_QT_OFFLINE`, `OLX_RADARS_QT_PROXY`, `OLX_RADARS_QT_BOT_TOKEN`) описаны в README.
