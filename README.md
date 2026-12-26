# OLX Radar

**English** · [Русский](README.ru.md) · [Polski](README.pl.md)

> Version 0.6.0 · [CHANGELOG](CHANGELOG.md) · [testing and an honest list of what is not verified](docs/TESTING.md) · [OLX.kz research](docs/RESEARCH-OLX-KZ.md)

A Rust server that watches OLX searches and sends new listings to Telegram, with a Qt Quick GUI (the official [Qt Bridge for Rust](https://github.com/qt/qtbridge-rust), Qt ≥ 6.10, tested on 6.12.1). Optional AI scoring of listings (MCP, OpenAI-compatible APIs or a local Ollama), XLSX/CSV export, four themes and four interface languages (English, Русский, Українська, Polski).

## Screenshots
All screenshots use demo data and a local test server; no real listings, accounts or keys are shown.

| | |
|---|---|
| ![Searches](docs/screenshots/searches.png)<br>**Searches** — one card per search; *Results* opens it in its own tab | ![Listings with bulk actions](docs/screenshots/listings-bulk.png)<br>**Listings** — checkboxes, select-all, bulk action bar (export, favorites, status, links, AI comparison, Telegram, delete) |
| ![Favorites](docs/screenshots/favorites.png)<br>**Favorites** — global, shared by all searches | ![Listing card](docs/screenshots/listing-card.png)<br>**Listing card** — price history, AI score and how it was produced |
| ![AI Setup Center](docs/screenshots/ai-setup-center.png)<br>**AI Setup Center** — connection test, model discovery, “local” badge | ![Model test](docs/screenshots/ai-model-test.png)<br>**Model test and parameters** — only the parameters the provider supports |
| ![Diagnostics](docs/screenshots/diagnostics.png)<br>**Diagnostics** — cause, fix steps and technical details of API / MCP / Telegram errors | ![Help](docs/screenshots/help.png)<br>**Help** — searchable, linked topics behind every “?” |
| ![Search attributes](docs/screenshots/search-attributes.png)<br>**Category attributes** — brand, model, year, ranges, multi-select | ![Settings](docs/screenshots/settings.png)<br>**Settings** — themes, language, hints, deleted listings |

## Quick start
```sh
cargo run --release                  # window (Qt 6.10+; tested on 6.12.1)
cargo run --release -- --headless    # server without a window (no graphical session needed, stop with Ctrl+C)
cargo test                           # ~220 tests, no network
```
First run: Telegram tab → add a bot (token from @BotFather) → send the bot `/start` → approve the chat → Searches → *New search* → choose the recipient. The first run of a search only remembers the current listings.

`cargo build --no-default-features` builds the server without Qt. `OLX_RADAR_BOT_TOKEN=123:ABC cargo run -- --headless` registers a bot from the environment (the token never appears in command-line arguments).

| Variable | Purpose |
|---|---|
| `OLX_RADAR_HOME` | data directory (default `~/.local/share/olx-radar`: the database `olx-radar.db`, mode 0600 because it holds bot tokens, and user profiles `profiles/*.toml`) |
| `OLX_RADAR_PROXY` | proxy for OLX requests (`http://`, `socks5://`) |
| `OLX_RADAR_OFFLINE=1` | do not contact OLX or Telegram (scheduler and bots off); for tests and demos |
| `OLX_RADAR_BOT_TOKEN` | register a bot at startup |
| `QT_SCALE_FACTOR` | interface scale (overrides the in-app setting) |
| `RUST_LOG` | log level, default `olx_radar=info` |

**No licence is chosen**: there is no LICENSE file and `Cargo.toml` has `publish = false`. Pick a licence before publishing.

## Features
### Telegram
* A **bot token** is required (Bot ID alone is not enough; it is derived from the token and verified with `getMe`). Chat: send the bot `/start`, then approve the chat in the GUI, or enter a Chat ID by hand.
* Commands work only from approved chats: `/add [domain] query | min-max | city,km`, `/list`, `/search`, `/pause ID`, `/resume ID`, `/del ID`, `/id`, `/favorites`, `/fav pl:123`, `/top [N]`, `/ai pl:123`, `/price pl:123`, `/export [csv|xlsx] [all|rated|ai]`. The listing ID (`pl:123`) is at the bottom of every notification, which also has “⭐ Favorite” and “🤖 Analyze” buttons.
* **A chat sees only the data of its own searches.**
* Notifications: new listing, price drop, listing back in the results (after 48 h), AI score above a threshold, high risk. Each type can be switched on or off. Images can be attached by URL (nothing is downloaded).
* Messages follow the interface language.

### Behaviour
* The first run of a search only remembers listings. “New” is decided by listing ID and creation time (OLX's clock, not yours).
* A listing is marked as sent only after `sendMessage` succeeded; failures are retried. 429 honours `retry_after`.
* Search history, price drops, exclude words, city + radius, price filter.

### Marketplaces, categories, filters
* Marketplaces are TOML profiles (`profiles/*.toml`): olx.pl, olx.ua, olx.ro, olx.bg, olx.pt, olx.kz, olx.uz, plus **kaspi.kz** (Kaspi Shop: text, price, 346 cities, fixed category list) and **obyavleniya.kaspi.kz** (Kaspi Classifieds: category required, first page of a category, `robots.txt` obeyed, text and price filtered locally). Kaspi sources have no attributes or condition filters; Kaspi Classifieds has no cities either. A new market is a new file, no code changes. `olx.by` does not exist and is blocked; olx.ba and olx.com.br are not supported.
* Cities (autocomplete, with district), categories (levels 1–2 in one request, deeper levels on demand).
* Filters: price, several cities + radius, region, several categories, condition (new/used), seller type, publication window, exchange, exclude words (diacritics-insensitive).
* **Category attributes (v0.5):** brand, model, year, mileage, memory, rooms, area… The list comes from the marketplace's own public filter catalogue, so it is different for every category and market. Lists accept several values (OR), numbers take a range, choices are validated before saving, old searches keep working. A condition filter is offered only where the marketplace has one (not for real estate). Evidence and gap analysis: [docs/RESEARCH-OLX-KZ.md](docs/RESEARCH-OLX-KZ.md).

### Listings table and bulk actions
* One row per listing (deduplicated across searches), 14 columns, sorting, column order/width/visibility, quick filters, statistics, a card with images (optional) and price history.
* **Checkbox selection** that survives sorting and filtering, select-all for the current selection, and a bulk bar: export, favorites, status (New / Watching / Contacted / Rejected / Done), copy and open links, **AI comparison** of 2–6 listings, **send to Telegram**, **delete** (hides the listing and stops searches from refreshing it; history is kept, restore in Settings). Partial errors are reported per listing.
* One tab per opened search; open tabs, the current page, theme and language are remembered.

### AI (optional)
* Off by default; monitoring works without it. Providers: **MCP** (stdio command or HTTP; tool `analyze_listing`, comparison tool `compare_listings`), **OpenAI-compatible API** (LM Studio, llama.cpp, vLLM, OpenAI…), **Ollama**. The API key is read from an environment variable you name; the key itself is never stored.
* **AI Setup Center**: connection test with model / MCP-tool discovery, model test, parameters (temperature, Top P, max tokens, context window, structured output, thinking mode — shown only when the provider supports them), timeout/retries/concurrency/rate, configuration profiles, system-prompt editor with restore, model comparison on one listing (quality, speed, cost when prices are known), usage statistics, model catalog, queue, a “local” badge for fully local setups.
* Only public listing data is sent (title, price, condition, city, date, description, company flag, price history); the seller's name is not. The score (0–100) is a recommendation of the model, not a guarantee. The verdict is always computed from the score by a fixed table; invalid answers become job errors, never invented scores. The answer language follows the interface language.

### Diagnostics and help
* **Diagnostics** collects API / MCP / Telegram errors: title, cause (including the server's own reason), fix steps, HTTP code, endpoint, stage, server response, time and repeat counter; filter, *Repeat*, copy a report. Keys, tokens and passwords are masked (`***`) everywhere.
* **Help**: a “?” beside sections and settings opens searchable, linked topics; hints can be turned off in Settings.

### Export
XLSX (sheets: Listings, AI analysis, Price history, Statistics; typed numbers and dates, conditional formatting, hyperlinks) and CSV (UTF-8 with optional BOM, `,` `;` or tab). Modes: all / current selection / selected rows / AI ≥ 80 / with AI / without AI. Formula injection is neutralised.

### Interface
Four themes — White-Blue-Green (default), Gruvbox Light (Sepia), Discord Dark, Black OLED — and four languages — English, Русский, Українська, Polski — switchable at run time. Translations live in `assets/i18n/{en,uk,pl}.json` (the key is the Russian text); a test refuses untranslated text.

## Development
* `cargo test` — mock OLX/Telegram/AI servers, real fixtures; `cargo test -- --ignored live` — real OLX (read-only).
* Database migrations are versioned (`PRAGMA user_version`); a backup `olx-radar.db.bak-vN` is made before an upgrade.
* Ideas and algorithms from open MIT projects are listed in `NOTICE`: nikuscs/olx-tracker, OLXRadar, olx-monitor, olx-mcp.
