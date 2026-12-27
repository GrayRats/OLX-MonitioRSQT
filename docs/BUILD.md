# Сборка OLX-RadaRS-QT

## Linux (x86_64)

Нужно:
- Rust 1.85 или новее (edition 2024), `cargo`;
- Qt 6.12 LTS (`qt6-base`, `qt6-declarative`), компилятор C++;
- OpenSSL не нужен: HTTP-клиент работает на rustls.

```sh
cargo build --release                 # программа с окном
cargo build --release --no-default-features   # только сервер, без Qt
./target/release/olx-radars-qt        # окно
./target/release/olx-radars-qt --headless     # без окна
```

Проверка перед выпуском:

```sh
cargo test
cargo clippy --all-targets
```

## Windows 11 (x86_64) — кросс-сборка на Linux

Статус: **в работе, ещё не проверено**. Сборка проверяется только через Wine 11.

Что понадобится:
- MinGW-w64 GCC (`x86_64-w64-mingw32-gcc`, `x86_64-w64-mingw32-g++`);
- Rust-цель: `rustup target add x86_64-pc-windows-gnu`;
- Qt 6.12.1 под MinGW. Готового пакета в репозиториях Arch нет, собирается из исходников `qtbase`, `qtdeclarative`, `qtshadertools` (6.12.1), сборка занимает несколько часов.

Сборка программы (после установки Qt для MinGW):

```sh
CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++ \
cargo build --release --target x86_64-pc-windows-gnu
```

Проверка только в Wine 11:

```sh
wine olx-radars-qt.exe --headless
```

Шаги сборки самой Qt для MinGW будут описаны здесь после проверки.

## Данные и настройки

- Папка данных: `~/.local/share/olx-radars-qt` (Linux), переменная `OLX_RADARS_QT_HOME` задаёт другую.
- Остальные переменные (`OLX_RADARS_QT_OFFLINE`, `OLX_RADARS_QT_PROXY`, `OLX_RADARS_QT_BOT_TOKEN`) описаны в README.
