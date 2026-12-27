# Сборка на Arch Linux (пример)

Пример проверен на CachyOS (Arch-based), x86_64, Qt 6.12.1, Rust 1.96. Общая инструкция для Linux и Windows — в [BUILD.md](BUILD.md).

## 1. Зависимости

```sh
sudo pacman -S --needed base-devel rust qt6-base qt6-declarative openssl zlib
```

Если Rust установлен через `rustup`, пакет `rust` не нужен; проверьте версию: `rustc --version` (нужна 1.85 или новее, edition 2024).

Проверка Qt (нужна 6.12 LTS):

```sh
pacman -Q qt6-base qt6-declarative
```

## 2. Сборка из исходников

```sh
git clone https://github.com/GrayRats/OLX-RadaRS-QT.git
cd OLX-RadaRS-QT
git checkout v0.8.1
cargo build --release --locked
```

Запуск:

```sh
./target/release/olx-radars-qt               # окно
./target/release/olx-radars-qt --headless    # без окна (сервер и Telegram)
```

Проверка перед использованием:

```sh
cargo test --locked
cargo clippy --all-targets
```

## 3. Пакет pacman (`makepkg`)

Для установки в систему удобнее собрать пакет.

Исходный архив берётся из релиза `v0.8.1`:

```sh
mkdir -p ~/build/olx-radars-qt && cd ~/build/olx-radars-qt
curl -LO https://github.com/GrayRats/OLX-RadaRS-QT/releases/download/v0.8.1/OLX-RadaRS-QT-0.8.1.tar.gz
```

Файл `PKGBUILD` в той же папке:

```bash
pkgname=olx-radars-qt
pkgver=0.8.1
pkgrel=1
pkgdesc='Monitors OLX, Kaspi Shop and Kaspi Classifieds searches and sends listings to Telegram (Qt GUI, optional AI)'
arch=('x86_64')
url='https://github.com/GrayRats/OLX-RadaRS-QT'
license=('custom')
depends=('qt6-base' 'qt6-declarative' 'openssl' 'zlib' 'gcc-libs')
makedepends=('cargo')
provides=('olx-radar')
conflicts=('olx-radar')
replaces=('olx-radar')
source=("OLX-RadaRS-QT-$pkgver.tar.gz")
sha256sums=('8b8c6ec98081770feb0875a7b22b7bbde5ee22cd961104c9b67b1bee602d9a3b')
options=('!lto')

build() {
  cd "OLX-RadaRS-QT-$pkgver"
  cargo build --release --locked
}

package() {
  cd "OLX-RadaRS-QT-$pkgver"
  install -Dm755 "${CARGO_TARGET_DIR:-target}/release/olx-radars-qt" "$pkgdir/usr/bin/olx-radars-qt"
  install -Dm644 README.md "$pkgdir/usr/share/doc/$pkgname/README.md"
  install -Dm644 NOTICE "$pkgdir/usr/share/doc/$pkgname/NOTICE"
  install -Dm644 /dev/stdin "$pkgdir/usr/share/applications/olx-radars-qt.desktop" <<D
[Desktop Entry]
Type=Application
Name=OLX-RadaRS-QT
Comment=Listings monitor with Telegram notifications
Exec=olx-radars-qt
Terminal=false
Categories=Network;Utility;
D
}
```

Сборка и установка:

```sh
makepkg -f --noconfirm
sudo pacman -U olx-radars-qt-0.8.1-1-x86_64.pkg.tar.zst
```

Если пакет `olx-radar` установлен, `pacman -U` заменит его (`conflicts` и `replaces`).

## 4. Данные

- Папка данных: `~/.local/share/olx-radars-qt`, база `olx-radars-qt.db`.
- Старая папка `~/.local/share/olx-radar` не переносится. Чтобы продолжить со старой базой:
  ```sh
  OLX_RADARS_QT_HOME=~/.local/share/olx-radar olx-radars-qt
  ```
- Переменные окружения: `OLX_RADARS_QT_HOME`, `OLX_RADARS_QT_OFFLINE`, `OLX_RADARS_QT_PROXY`, `OLX_RADARS_QT_BOT_TOKEN` (см. README).

## 5. Если что-то не собирается

- `cargo: command not found` — установите `rust` или `rustup`.
- `Could not find Qt` — проверьте, что `qt6-base` и `qt6-declarative` установлены той же версии (6.12.x).
- Ошибки `makepkg` о контрольной сумме — файл скачан не полностью или релиз другой версии; перекачайте архив, сумма указана выше.
