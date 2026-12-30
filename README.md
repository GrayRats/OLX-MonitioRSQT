<p align="center">
  <img src="docs/assets/banner.svg" alt="OLX-RadaRS-QT: a radar for marketplace listings" width="100%">
</p>

# OLX-RadaRS-QT

**A radar for marketplace listings.**

Set up a search once — OLX, Kaspi Shop or Kaspi Classifieds — and the program watches it for you. New listings land in Telegram within minutes; the desktop window shows everything else: tables, statistics, market prices and an optional AI opinion on each ad.

**English** · [Русский](README.ru.md) · [Polski](README.pl.md)

![Rust](https://img.shields.io/badge/Rust-2024-orange) ![Qt](https://img.shields.io/badge/Qt-6.12%20LTS-41cd52) ![Linux](https://img.shields.io/badge/Linux-x64-blue) ![Windows](https://img.shields.io/badge/Windows%2011-x64-blue)

---

## Why you will like it

- 🔔 **Telegram alerts** — new listings, price drops, AI verdicts, with photos on request.
- 🔎 **Smart searches** — several phrases at once, city and radius, categories and their real filters.
- 📊 **Market at a glance** — average, median, price distribution, best offers and suspicious prices.
- 🧠 **AI, only if you want it** — any OpenAI-compatible API, Ollama or an MCP tool. Off by default.
- 🛡️ **Private and polite** — chats see only their own searches; the program respects `robots.txt` and never sends sellers or phone numbers to AI.
- 🌍 **Four languages, four themes** — English, Русский, Українська, Polski; White, Gruvbox, Discord Dark, OLED Black.

## Screenshots

| | |
|---|---|
| ![Searches](docs/screenshots/searches.png) **Searches** — one card per search | ![Listings](docs/screenshots/listings-bulk.png) **Listings** — pages, bulk actions, select-all |
| ![Market](docs/screenshots/market.png) **Market** — median, distribution, suspicious prices | ![Analysis](docs/screenshots/mass-analysis.png) **Analysis** — up to 20 listings at once |

Screenshots show demo data only; no real listings, accounts or keys.

## Download

Ready-made builds are on the [Releases page](https://github.com/GrayRats/OLX-RadaRS-QT/releases/latest):

| File | For |
|---|---|
| `OLX-RadaRS-QT-0.9.0-windows-x64.zip` | Windows 11 (x64): unzip and run `olx-radars-qt.exe`, keep the folder together |
| `olx-radars-qt-0.9.0-1-x86_64.pkg.tar.zst` | Arch Linux (x64): `sudo pacman -U <file>` |
| `OLX-RadaRS-QT-0.9.0.tar.gz` | source code |

Building yourself: [Linux and Windows](docs/BUILD.md) · [Arch Linux, step by step](docs/BUILD-ARCH.md).

## Get started in five minutes

1. **Run it.** Start `olx-radars-qt` (Linux) or `olx-radars-qt.exe` (Windows).
2. **Create a Telegram bot.** Open [@BotFather](https://t.me/BotFather), send `/newbot`, copy the token.
3. **Connect the bot.** In the *Telegram* tab paste the token, send your bot `/start`, then approve the chat in the program.
4. **Add a search.** *Searches → New search*: type a phrase (or several, separated by commas), choose the marketplace, city and category. The dialog shows exactly what will be applied.
5. **Relax.** The first run loads up to 300 listings in the background; from then on you get only the new ones.

Handy Telegram commands (from an approved chat):

| Command | What it does |
|---|---|
| `/add olx.kz iphone \| 50000-300000 \| Алматы` | add a search |
| `/list` · `/pause ID` · `/resume ID` · `/del ID` | manage searches |
| `/search iphone` | one-off search, no monitoring |
| `/favorites` · `/top [N]` | your saved and best listings |
| `/ai pl:123` · `/price pl:123` | AI verdict and price context for a listing |
| `/export xlsx all` | export to a spreadsheet |

## What it protects

- **Your token and keys** are never written into logs or screens; they are masked as `***`.
- **Your data stays on your machine:** a local database, file mode `0600`, backups before every upgrade.
- **AI sees the ad, not the person.** Seller, seller type, publication date, delivery, bonuses and discounts are never sent. Photos are never sent to online services; if you switch it on, a model on your own computer can rate the condition of a flat from its photos.
- **Polite to websites:** read-only requests, pauses between them (Kaspi Shop: 10 s, as `robots.txt` asks), retries with growing waits.

## Configuration

Most things are set in the app. These environment variables are useful on servers and for tests:

| Variable | Purpose |
|---|---|
| `OLX_RADARS_QT_HOME` | data folder (default `~/.local/share/olx-radars-qt`) |
| `OLX_RADARS_QT_BOT_TOKEN` | register a Telegram bot at start-up |
| `OLX_RADARS_QT_PROXY` | proxy for requests (`http://`, `socks5://`) |
| `OLX_RADARS_QT_OFFLINE=1` | no contact with OLX or Telegram; for demos and tests |
| `QT_SCALE_FACTOR` | interface scale |

Headless server mode (no window, no graphical session needed):

```sh
olx-radars-qt --headless
```

## Development

```sh
cargo build --release     # program with the window
cargo test                # 400+ tests: mock servers and fixtures, no network
cargo clippy --all-targets
```

More: [CHANGELOG](CHANGELOG.md) · [testing and what is not verified](docs/TESTING.md) · [Kaspi and OLX research](docs/RESEARCH-OLX-KZ.md) · [help inside the app](assets/help.json).

Ideas and algorithms from open MIT projects are credited in [NOTICE](NOTICE).

## Licence

**No licence is chosen yet.** There is no `LICENSE` file, and the package is marked `publish = false`. Please ask before reusing the code.
