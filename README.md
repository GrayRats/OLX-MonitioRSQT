<p align="center">
  <img src="docs/assets/banner.svg" alt="OLX-RadaRS-QT: a radar over a grid of listings" width="100%">
</p>

# OLX-RadaRS-QT

**English** · [Русский](README.ru.md) · [Polski](README.pl.md)

> Version 0.6.0 · [CHANGELOG](CHANGELOG.md) · [testing and an honest list of what is not verified](docs/TESTING.md) · [OLX.kz research](docs/RESEARCH-OLX-KZ.md)

A Rust server that watches OLX searches and sends new listings to Telegram, with a Qt Quick GUI (the official [Qt Bridge for Rust](https://github.com/qt/qtbridge-rust), Qt ≥ 6.10, tested on 6.12.1). Optional AI scoring of listings (MCP, OpenAI-compatible APIs or a local Ollama), XLSX/CSV export, four themes and four interface languages (English, Русский, Українська, Polski).

## Screenshots
All screenshots use demo data and a local test server; no real listings, accounts or keys are shown.

| | |
|---|---|
| ![Searches](docs/screenshots/searches.png)<br>**Searches** — one card per search; *Results* opens it in its own tab | ![Listings with bulk actions](docs/screenshots/listings-bulk.png)<br>**Listings** — pages, loading of older results, select-all, bulk action bar (export, favorites, status, links, AI, Telegram, delete) |
| ![Market](docs/screenshots/market.png)<br>**Market** — average, median, distribution, models, good and suspicious prices; from listings, not from deals | ![Mass analysis](docs/screenshots/mass-analysis.png)<br>**Analysis of up to 20 listings** — price, market price, difference, AI score, verdict and main risk |
| ![Favorites](docs/screenshots/favorites.png)<br>**Favorites** — global, shared by all searches | ![Listing card](docs/screenshots/listing-card.png)<br>**Listing card** — Kaspi Shop: sellers, description, characteristics, reviews; AI score and how it was produced |
| ![AI Setup Center](docs/screenshots/ai-setup-center.png)<br>**AI Setup Center** — connection test, model discovery, “local” badge | ![Model test](docs/screenshots/ai-model-test.png)<br>**Model test and parameters** — only the parameters the provider supports |
| ![Diagnostics](docs/screenshots/diagnostics.png)<br>**Diagnostics** — cause, fix steps and technical details of API / MCP / Telegram errors | ![Help](docs/screenshots/help.png)<br>**Help** — searchable, linked topics behind every “?” |
| ![Search attributes](docs/screenshots/search-attributes.png)<br>**New search** — several phrases, only the filters the marketplace and category have, and what will be applied | ![Settings](docs/screenshots/settings.png)<br>**Settings** — themes, language, hints, deleted listings |
| ![Statistics](docs/screenshots/statistics.png)<br>**Statistics** — found, loaded, viewed; progress of every request; reviews counted apart | |

## Quick start
```sh
cargo run --release                  # window (Qt 6.12 LTS; tested on 6.12.1)
cargo run --release -- --headless    # server without a window (no graphical session needed, stop with Ctrl+C)
cargo test                           # ~220 tests, no network
```
First run: Telegram tab → add a bot (token from @BotFather) → send the bot `/start` → approve the chat → Searches → *New search* → choose the recipient. The first run of a search loads up to 300 listings, saved page by page in the background, and only remembers them.

`cargo build --no-default-features` builds the server without Qt. `OLX_RADARS_QT_BOT_TOKEN=123:ABC cargo run -- --headless` registers a bot from the environment (the token never appears in command-line arguments).

| Variable | Purpose |
|---|---|
| `OLX_RADARS_QT_HOME` | data directory (default `~/.local/share/olx-radars-qt`: the database `olx-radars-qt.db`, mode 0600 because it holds bot tokens, and user profiles `profiles/*.toml`) |
| `OLX_RADARS_QT_PROXY` | proxy for OLX requests (`http://`, `socks5://`) |
| `OLX_RADARS_QT_OFFLINE=1` | do not contact OLX or Telegram (scheduler and bots off); for tests and demos |
| `OLX_RADARS_QT_BOT_TOKEN` | register a bot at startup |
| `QT_SCALE_FACTOR` | interface scale (overrides the in-app setting) |
| `RUST_LOG` | log level, default `olx_radars_qt=info` |

**No licence is chosen**: there is no LICENSE file and `Cargo.toml` has `publish = false`. Pick a licence before publishing.

## Features
### Telegram
* A **bot token** is required (Bot ID alone is not enough; it is derived from the token and verified with `getMe`). Chat: send the bot `/start`, then approve the chat in the GUI, or enter a Chat ID by hand.
* Commands work only from approved chats: `/add [domain] query | min-max | city,km | category`, `/list`, `/search` (same syntax, one-off), `/pause ID`, `/resume ID`, `/del ID`, `/id`, `/favorites`, `/fav pl:123`, `/top [N]`, `/ai pl:123`, `/price pl:123`, `/export [csv|xlsx] [all|rated|ai]`. Example: `/add obyavleniya.kaspi.kz ноутбук | 0-300000 | Алматы | Ноутбуки`. Every part after the query is optional; the query may be left out only on Kaspi Classifieds with a category; a radius works only on OLX.
* **A chat sees only the data of its own searches.**
* Notifications: new listing, price drop, listing back in the results (after 48 h), AI score above a threshold, high risk. Each type can be switched on or off.
* A message is compact: title as a link, price, AI score (when there is one), city, condition, characteristics and the listing ID (`pl:123`); a line without a value is left out. 0–2 photos are sent by URL (default 1, nothing is downloaded); if Telegram refuses them, the text still arrives.
* Buttons: **Show / Hide AI analysis** (when there is an analysis) changes the same message, plus Add to favorites and Analysis / Analyze again. The AI buttons appear only when AI is on and enabled in the message settings. A finished analysis is added to the message already sent.
* Message settings: number of photos, AI analysis (off, behind the button or shown at once), characteristics (on/off, how many, only the named ones).
* Messages follow the interface language.

### Behaviour
* The first run of a search loads up to 300 listings, saved page by page in the background, and only remembers them. “New” is decided by listing ID and creation time (OLX's clock, not yours).
* **Load more** adds the next 50 older listings without duplicates, Telegram messages or AI jobs. With a publication period set, loading goes on until the period is covered, up to 5000 listings.
* Read requests to the marketplaces get up to 3 attempts with a growing pause on time-outs, dropped connections and 5xx; 429 is retried only when `Retry-After` is at most 30 s. A failure for one city does not discard the results of the others. A failed page of a search is retried after 30 s, 2 min, 10 min and 1 h, then a *Repeat* button stays; loading continues after a restart.
* **Completeness** is shown per search: found by the site, loaded, viewed, not viewed, and state (loading, waiting for a retry, complete, limited by the site, failed). OLX returns at most 1000 results per query; beyond that the search is split into price ranges, and where completeness cannot be proven it is shown as *limited*, never as complete.
* A listing is marked as sent only after `sendMessage` succeeded; failures are retried. Telegram's 429 honours `retry_after`.
* **Queries:** several phrases separated by commas; each phrase × city × category is one request, 12 at most; the dialog shows what will be applied. Adding phrases keeps the listings already loaded; removing one loads the list again (the dialog says so).
* Search history, price drops, exclude words, city + radius, price filter. When a publication period is set, listings without a date are hidden. Input errors (price range, date, radius without a city, unknown city or category) are shown before saving.

### Marketplaces, categories, filters
* Marketplaces are TOML profiles (`profiles/*.toml`): olx.pl, olx.ua, olx.ro, olx.bg, olx.pt, olx.kz, olx.uz, plus **kaspi.kz** and **obyavleniya.kaspi.kz** (below). A new market is a new file, no code changes. `olx.by` does not exist and is blocked; olx.ba and olx.com.br are not supported.
* **Kaspi Shop**: words, price (checked by the app), 346 cities, fixed category list (including smartphones and gadgets), page by page with a 10 s pause (`Crawl-delay`). Category attributes (brand, memory…) are available; there is no condition filter.
* **Kaspi Classifieds**: words, 433 cities and towns, categories and their attributes, page by page; words or a category are required. The site's answer is checked: if the city, category or an attribute was not applied, no results are shown. New listings are completed from their own page. `robots.txt` is obeyed: it does not allow numeric ranges or the site's sorting, so price, seller type and publication date are checked locally.
* Cities (autocomplete, with district), categories (levels 1–2 in one request, deeper levels on demand).
* Filters: price, several cities + radius, region, several categories, condition (new/used), seller type, publication window, exchange, exclude words (diacritics-insensitive). Only the filters a marketplace and category support are offered; the others are hidden, and a saved one is dropped with a notice.
* **Category attributes (v0.5):** brand, model, year, mileage, memory, rooms, area… The list comes from the marketplace's own public filter catalogue, so it is different for every category and market. Lists accept several values (OR), numbers take a range, choices are validated before saving, old searches keep working. A condition filter is offered only where the marketplace has one (not for real estate). Evidence and gap analysis: [docs/RESEARCH-OLX-KZ.md](docs/RESEARCH-OLX-KZ.md).

### Listings table and bulk actions
* One row per listing (deduplicated across searches), 14 columns, sorting, column order/width/visibility, quick filters, statistics per search and per marketplace, 50 rows per page (first, previous, next, last, page number), a card with images (optional) and price history. Reviews (total, positive 4–5, neutral 3, negative 1–2) are counted apart from listings.
* **Listing card:** Kaspi Shop shows description, characteristics, sellers with prices and reviews on request (review authors are not stored); Kaspi Classifieds shows seller, date on the site, views and characteristics. Price history is “as observed by the app”.
* **Checkbox selection** that survives sorting and filtering, select-all for the current selection, and a bulk bar: export, favorites, status (New / Watching / Contacted / Rejected / Done), copy and open links, **AI comparison** of 2–6 listings, **send to Telegram**, **delete** (hides the listing and stops searches from refreshing it; history is kept, restore in Settings). Partial errors are reported per listing.
* One tab per opened search; open tabs, the current page, theme and language are remembered.

### AI (optional)
* Off by default; monitoring works without it. Providers: **MCP** (stdio command or HTTP; tool `analyze_listing`, comparison tool `compare_listings`), **OpenAI-compatible API** (LM Studio, llama.cpp, vLLM, OpenAI…), **Ollama**. The API key is read from an environment variable you name; the key itself is never stored.
* **AI Setup Center**: connection test with model / MCP-tool discovery, model test, parameters (temperature, Top P, max tokens, context window, structured output, thinking mode — shown only when the provider supports them), timeout/retries/concurrency/rate, configuration profiles, system-prompt editor with restore, model comparison on one listing (quality, speed, cost when prices are known), usage statistics, model catalog, queue, a “local” badge for fully local setups.
* Sent to the model: public listing data (title, price, condition, exchange, city, marketplace, description, price history, the ad's parameters), what the search asked for (query, price range, categories, cities, condition, attributes) and the local matching data; the seller, seller type, publication date, delivery, bonuses, discounts and photos are never sent. The score (0–100) is a recommendation of the model, not a guarantee. The verdict is always computed from the score by a fixed table; invalid answers become job errors, never invented scores. The answer language follows the interface language.
* **History**: every AI comparison is saved with links, date, input data and answer; the same set opens the saved report, a new request is made only by **Refresh AI analysis**. Earlier assessments of a listing are shown on its card.
* **Mass analysis** of 1 to 20 listings marked in the table: each is scored separately, an error in one does not stop the rest; progress is shown, the remaining tasks can be cancelled, failures retried, earlier results reused, and the work continues after a restart. The market price is computed by the program. The estimate is approximate for real estate (city and price per m² are not considered) and weak for clothes (size is not considered).
* **Similar listings** (local, no AI needed): matching by brand, model, memory, area and other characteristics, probable duplicates and the usual (median) price; a characteristic that one ad does not state is neither a match nor a difference. The model gets this data too.
* **Market window** (computed by the program from listings, not deals): average, median, minimum, maximum, the most common price range, distribution, models, best offers and suspicious prices with the reason. New and used items and different currencies are never mixed.

### Diagnostics and help
* **Diagnostics** collects API / MCP / Telegram errors: title, cause (including the server's own reason), fix steps, HTTP code, endpoint, stage, server response, time and repeat counter; filter, *Repeat*, copy a report. Keys, tokens and passwords are masked (`***`) everywhere.
* **Help**: a “?” beside sections and settings opens searchable, linked topics; hints can be turned off in Settings.

### Export
XLSX (sheets: Listings, AI analysis, Price history, Statistics; typed numbers and dates, conditional formatting, hyperlinks) and CSV (UTF-8 with optional BOM, `,` `;` or tab). Modes: all / current selection / selected rows / AI ≥ 80 / with AI / without AI. Formula injection is neutralised.

### Interface
Four themes — White-Blue-Green (default), Gruvbox Light (Sepia), Discord Dark, Black OLED — and four languages — English, Русский, Українська, Polski — switchable at run time. Translations live in `assets/i18n/{en,uk,pl}.json` (the key is the Russian text); a test refuses untranslated text.

## Development
* `cargo test` — mock OLX/Telegram/AI servers, real fixtures; `cargo test -- --ignored live` — real OLX (read-only).
* Database migrations are versioned (`PRAGMA user_version`); a backup `olx-radars-qt.db.bak-vN` is made before an upgrade (migration 012, loading, runs automatically; its backup is `olx-radars-qt.db.bak-v11`).
* Ideas and algorithms from open MIT projects are listed in `NOTICE`: nikuscs/olx-tracker, OLXRadar, olx-monitor, olx-mcp.
