# OLX Radar

[English](README.md) · [Русский](README.ru.md) · **Polski**

> Wersja 0.6.0 · [CHANGELOG](CHANGELOG.md) · [testy i uczciwa lista tego, czego nie sprawdzono](docs/TESTING.md) · [badanie OLX.kz](docs/RESEARCH-OLX-KZ.md)

Serwer w Rust, który śledzi wyszukiwania na OLX i wysyła nowe ogłoszenia do Telegramu, z interfejsem Qt Quick (oficjalny [Qt Bridge for Rust](https://github.com/qt/qtbridge-rust), Qt ≥ 6.10, sprawdzone na 6.12.1). Opcjonalna ocena ogłoszeń przez AI (MCP, API zgodne z OpenAI lub lokalna Ollama), eksport do XLSX/CSV, cztery motywy i cztery języki interfejsu (English, Русский, Українська, Polski).

## Zrzuty ekranu
Wszystkie zrzuty pokazują dane demonstracyjne i lokalny serwer testowy: żadnych prawdziwych ogłoszeń, kont ani kluczy.

| | |
|---|---|
| ![Wyszukiwania](docs/screenshots/searches.png)<br>**Wyszukiwania** — karta dla każdego wyszukiwania; „Wyniki” otwiera je we własnej karcie | ![Ogłoszenia i akcje zbiorcze](docs/screenshots/listings-bulk.png)<br>**Ogłoszenia** — pola wyboru, „zaznacz wszystko”, pasek akcji (eksport, ulubione, status, linki, porównanie AI, Telegram, usuwanie) |
| ![Ulubione](docs/screenshots/favorites.png)<br>**Ulubione** — wspólne dla wszystkich wyszukiwań | ![Karta ogłoszenia](docs/screenshots/listing-card.png)<br>**Karta** — historia ceny, ocena AI i sposób jej uzyskania |
| ![AI Setup Center](docs/screenshots/ai-setup-center.png)<br>**AI Setup Center** — test połączenia, lista modeli, znaczek „lokalnie” | ![Test modelu](docs/screenshots/ai-model-test.png)<br>**Test modelu i parametry** — tylko te, które obsługuje dostawca |
| ![Diagnostyka](docs/screenshots/diagnostics.png)<br>**Diagnostyka** — przyczyna, kroki naprawy i szczegóły techniczne błędów API / MCP / Telegram | ![Pomoc](docs/screenshots/help.png)<br>**Pomoc** — tematy z wyszukiwarką i odnośnikami za każdym „?” |
| ![Cechy kategorii](docs/screenshots/search-attributes.png)<br>**Cechy kategorii** — marka, model, rok, zakresy, wybór wielu wartości | ![Ustawienia](docs/screenshots/settings.png)<br>**Ustawienia** — motywy, język, podpowiedzi, usunięte ogłoszenia |

## Szybki start
```sh
cargo run --release                  # okno (Qt 6.10+; sprawdzone na 6.12.1)
cargo run --release -- --headless    # serwer bez okna (sesja graficzna niepotrzebna, zatrzymanie — Ctrl+C)
cargo test                           # ~220 testów, bez sieci
```
Pierwsze uruchomienie: karta Telegram → dodaj bota (token od @BotFather) → napisz do bota `/start` → zatwierdź czat → „Wyszukiwania” → „Nowe wyszukiwanie” → wybierz odbiorcę. Pierwsze uruchomienie wyszukiwania tylko zapamiętuje bieżące ogłoszenia.

`cargo build --no-default-features` buduje sam serwer bez Qt. `OLX_RADAR_BOT_TOKEN=123:ABC cargo run -- --headless` rejestruje bota ze środowiska (token nie trafia do argumentów wiersza poleceń).

| Zmienna | Znaczenie |
|---|---|
| `OLX_RADAR_HOME` | katalog danych (domyślnie `~/.local/share/olx-radar`: baza `olx-radar.db` z uprawnieniami 0600 — są w niej tokeny botów — oraz profile użytkownika `profiles/*.toml`) |
| `OLX_RADAR_PROXY` | proxy dla zapytań do OLX (`http://`, `socks5://`) |
| `OLX_RADAR_OFFLINE=1` | nie łączyć się z OLX ani z Telegramem (harmonogram i boty wyłączone); do testów i pokazów |
| `OLX_RADAR_BOT_TOKEN` | zarejestruj bota przy starcie |
| `QT_SCALE_FACTOR` | skala interfejsu (ma pierwszeństwo przed ustawieniem w aplikacji) |
| `RUST_LOG` | poziom logów, domyślnie `olx_radar=info` |

**Licencja nie została wybrana**: nie ma pliku LICENSE, a w `Cargo.toml` jest `publish = false`. Przed publikacją wybierz licencję.

## Funkcje
### Telegram
* Potrzebny jest **token** bota (samo Bot ID nie wystarcza: wynika z tokenu i jest sprawdzane przez `getMe`). Czat: napisz do bota `/start`, a potem zatwierdź czat w aplikacji albo wpisz Chat ID ręcznie.
* Polecenia wykonują tylko zatwierdzone czaty: `/add [domena] zapytanie | min-maks | miasto,km`, `/list`, `/search`, `/pause ID`, `/resume ID`, `/del ID`, `/id`, `/favorites`, `/fav pl:123`, `/top [N]`, `/ai pl:123`, `/price pl:123`, `/export [csv|xlsx] [all|rated|ai]`. ID ogłoszenia (`pl:123`) jest na dole każdego powiadomienia, pod którym są przyciski „⭐ Do ulubionych” i „🤖 Analiza”.
* **Czat widzi tylko dane własnych wyszukiwań.**
* Powiadomienia: nowe ogłoszenie, obniżka ceny, ponowne pojawienie się (po 48 h), ocena AI powyżej progu, wysokie ryzyko. Każdy rodzaj włącza się osobno. Do powiadomienia można dołączyć obrazy przez link (nic nie jest pobierane).
* Wiadomości są w języku interfejsu.

### Działanie
* Pierwsze uruchomienie wyszukiwania tylko zapamiętuje ogłoszenia. „Nowe” rozpoznaje się po ID i czasie utworzenia (według zegara OLX, nie Twojego komputera).
* Ogłoszenie jest oznaczane jako wysłane dopiero po udanym `sendMessage`; błędy są ponawiane. 429 uwzględnia `retry_after`.
* Obniżki cen, wyrazy wykluczające, miasto + promień, filtr ceny.

### Serwisy, kategorie, filtry
* Serwisy to profile TOML (`profiles/*.toml`): olx.pl, olx.ua, olx.ro, olx.bg, olx.pt, olx.kz, olx.uz oraz **kaspi.kz** (Kaspi Shop: tekst, cena, 346 miast, stała lista kategorii) i **obyavleniya.kaspi.kz** (Kaspi Ogłoszenia: kategoria wymagana, pierwsza strona kategorii, `robots.txt` jest przestrzegany, tekst i cena filtrowane lokalnie). Kaspi nie ma atrybutów ani filtra stanu; Kaspi Ogłoszenia nie mają też miast. Nowy rynek to nowy plik, bez zmian w kodzie. `olx.by` nie istnieje i jest zablokowany; olx.ba i olx.com.br nie są obsługiwane.
* Miasta (podpowiedzi, z powiatem), kategorie (poziomy 1–2 jednym zapytaniem, głębsze na żądanie).
* Filtry: cena, kilka miast + promień, region, kilka kategorii, stan (nowy/używany), typ sprzedawcy, okres publikacji, zamiana, wyrazy wykluczające (bez rozróżniania znaków diakrytycznych).
* **Cechy kategorii (v0.5):** marka, model, rok, przebieg, pamięć, pokoje, powierzchnia… Lista pochodzi z publicznego katalogu filtrów samego serwisu, więc dla każdej kategorii i rynku jest inna. Przy listach można wybrać kilka wartości (LUB), dla liczb podaje się zakres; wybór jest sprawdzany przed zapisem, a stare wyszukiwania działają jak dotąd. Filtr stanu jest oferowany tylko tam, gdzie serwis go ma (nie ma go w nieruchomościach). Dowody i analiza luk: [docs/RESEARCH-OLX-KZ.md](docs/RESEARCH-OLX-KZ.md).

### Tabela ogłoszeń i akcje zbiorcze
* Jeden wiersz na ogłoszenie (bez duplikatów między wyszukiwaniami), 14 kolumn, sortowanie, kolejność/szerokość/widoczność kolumn, szybkie filtry, statystyki, karta z obrazami (opcjonalnie) i historią ceny.
* **Zaznaczanie polami wyboru**, które przetrwa sortowanie i filtry, „zaznacz wszystko” dla bieżącego wyboru oraz pasek akcji: eksport, ulubione, status (Nowe / Obserwuję / Skontaktowano się / Odrzucone / Zakończone), kopiowanie i otwieranie linków, **porównanie AI** (2–6 ogłoszeń), **wysyłanie do Telegramu**, **usuwanie** (ukrywa ogłoszenie i wstrzymuje jego odświeżanie przez wyszukiwania; historia zostaje, przywracanie w „Ustawieniach”). Częściowe błędy są pokazywane dla każdego ogłoszenia.
* Karta dla każdego otwartego wyszukiwania; otwarte karty, bieżąca strona, motyw i język są zapamiętywane.

### AI (opcjonalnie)
* Domyślnie wyłączone, monitoring działa bez niego. Dostawcy: **MCP** (polecenie stdio lub HTTP; narzędzie `analyze_listing`, do porównania `compare_listings`), **API zgodne z OpenAI** (LM Studio, llama.cpp, vLLM, OpenAI…), **Ollama**. Klucz API jest czytany ze zmiennej środowiskowej, której nazwę podasz; sam klucz nigdzie nie jest zapisywany.
* **AI Setup Center**: test połączenia z listą modeli / narzędzi MCP, test modelu, parametry (temperatura, Top P, maks. tokenów, okno kontekstu, odpowiedź strukturalna, tryb rozumowania — tylko jeśli dostawca je obsługuje), limit czasu/powtórzenia/równoległość/częstotliwość, profile konfiguracji, edytor promptu systemowego z przywracaniem, porównanie modeli na jednym ogłoszeniu (jakość, szybkość, koszt przy znanych cenach), statystyki użycia, katalog modeli, kolejka, znaczek „lokalnie” dla w pełni lokalnych konfiguracji.
* Wysyłane są tylko publiczne dane ogłoszenia (tytuł, cena, stan, miasto, data, opis, znacznik „firma”, historia ceny); nazwa sprzedawcy nie jest wysyłana. Ocena (0–100) to rekomendacja modelu, a nie gwarancja. Werdykt zawsze wynika z oceny według stałej tabeli; błędna odpowiedź to błąd zadania, a nie wymyślona ocena. Język odpowiedzi jest taki sam jak język interfejsu.

### Diagnostyka i pomoc
* **Diagnostyka** zbiera błędy API / MCP / Telegramu: tytuł, przyczynę (także tę podaną przez serwer), kroki naprawy, kod HTTP, endpoint, etap, odpowiedź serwera, czas i licznik powtórzeń; filtr, „Ponów”, kopiowanie raportu. Klucze, tokeny i hasła są wszędzie maskowane (`***`).
* **Pomoc**: znaczek „?” przy sekcjach i ustawieniach otwiera tematy z wyszukiwarką i odnośnikami; podpowiedzi wyłącza się w „Ustawieniach”.

### Eksport
XLSX (arkusze: Ogłoszenia, Analiza AI, Historia cen, Statystyki; prawdziwe liczby i daty, formatowanie warunkowe, hiperłącza) oraz CSV (UTF-8, opcjonalny BOM, `,` `;` lub tabulator). Tryby: wszystkie / bieżący wybór / zaznaczone / AI ≥ 80 / z AI / bez AI. Wstrzykiwanie formuł jest neutralizowane.

### Interfejs
Cztery motywy — White-Blue-Green (domyślny), Gruvbox Light (Sepia), Discord Dark, Black OLED — i cztery języki — English, Русский, Українська, Polski — przełączane w locie. Tłumaczenia są w `assets/i18n/{en,uk,pl}.json` (kluczem jest tekst rosyjski); test nie przepuszcza nieprzetłumaczonego tekstu.

## Rozwój
* `cargo test` — atrapy serwerów OLX/Telegram/AI, prawdziwe fixture'y; `cargo test -- --ignored live` — prawdziwy OLX (tylko odczyt).
* Schemat bazy jest wersjonowany (`PRAGMA user_version`); przed aktualizacją powstaje kopia `olx-radar.db.bak-vN`.
* Pomysły i algorytmy z otwartych projektów MIT wymieniono w `NOTICE`: nikuscs/olx-tracker, OLXRadar, olx-monitor, olx-mcp.
