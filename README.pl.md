# OLX-RadaRS-QT

[English](README.md) · [Русский](README.ru.md) · **Polski**

> Wersja 0.6.0 · [CHANGELOG](CHANGELOG.md) · [testy i uczciwa lista tego, czego nie sprawdzono](docs/TESTING.md) · [badanie OLX.kz](docs/RESEARCH-OLX-KZ.md)

Serwer w Rust, który śledzi wyszukiwania na OLX i wysyła nowe ogłoszenia do Telegramu, z interfejsem Qt Quick (oficjalny [Qt Bridge for Rust](https://github.com/qt/qtbridge-rust), Qt ≥ 6.10, sprawdzone na 6.12.1). Opcjonalna ocena ogłoszeń przez AI (MCP, API zgodne z OpenAI lub lokalna Ollama), eksport do XLSX/CSV, cztery motywy i cztery języki interfejsu (English, Русский, Українська, Polski).

## Zrzuty ekranu
Wszystkie zrzuty pokazują dane demonstracyjne i lokalny serwer testowy: żadnych prawdziwych ogłoszeń, kont ani kluczy.

| | |
|---|---|
| ![Wyszukiwania](docs/screenshots/searches.png)<br>**Wyszukiwania** — karta dla każdego wyszukiwania; „Wyniki” otwiera je we własnej karcie | ![Ogłoszenia i akcje zbiorcze](docs/screenshots/listings-bulk.png)<br>**Ogłoszenia** — strony, wczytywanie starszych wyników, „zaznacz wszystko”, pasek akcji (eksport, ulubione, status, linki, AI, Telegram, usuwanie) |
| ![Rynek](docs/screenshots/market.png)<br>**Rynek** — średnia, mediana, rozkład, modele, korzystne i podejrzane ceny; na podstawie ogłoszeń, nie transakcji | ![Analiza zbiorcza](docs/screenshots/mass-analysis.png)<br>**Analiza do 20 ogłoszeń** — cena, cena rynkowa, różnica, ocena AI, werdykt i główne ryzyko |
| ![Ulubione](docs/screenshots/favorites.png)<br>**Ulubione** — wspólne dla wszystkich wyszukiwań | ![Karta ogłoszenia](docs/screenshots/listing-card.png)<br>**Karta** — Kaspi Shop: sprzedawcy, opis, cechy, opinie; ocena AI i sposób jej uzyskania |
| ![AI Setup Center](docs/screenshots/ai-setup-center.png)<br>**AI Setup Center** — test połączenia, lista modeli, znaczek „lokalnie” | ![Test modelu](docs/screenshots/ai-model-test.png)<br>**Test modelu i parametry** — tylko te, które obsługuje dostawca |
| ![Diagnostyka](docs/screenshots/diagnostics.png)<br>**Diagnostyka** — przyczyna, kroki naprawy i szczegóły techniczne błędów API / MCP / Telegram | ![Pomoc](docs/screenshots/help.png)<br>**Pomoc** — tematy z wyszukiwarką i odnośnikami za każdym „?” |
| ![Cechy kategorii](docs/screenshots/search-attributes.png)<br>**Nowe wyszukiwanie** — kilka fraz, tylko filtry dostępne w serwisie i kategorii oraz podsumowanie | ![Ustawienia](docs/screenshots/settings.png)<br>**Ustawienia** — motywy, język, podpowiedzi, usunięte ogłoszenia |
| ![Statystyka](docs/screenshots/statistics.png)<br>**Statystyka** — znalezione, wczytane, obejrzane; postęp każdego zapytania; opinie liczone osobno | |

## Szybki start
```sh
cargo run --release                  # okno (Qt 6.12 LTS; sprawdzone na 6.12.1)
cargo run --release -- --headless    # serwer bez okna (sesja graficzna niepotrzebna, zatrzymanie — Ctrl+C)
cargo test                           # ~220 testów, bez sieci
```
Pierwsze uruchomienie: karta Telegram → dodaj bota (token od @BotFather) → napisz do bota `/start` → zatwierdź czat → „Wyszukiwania” → „Nowe wyszukiwanie” → wybierz odbiorcę. Pierwsze uruchomienie wyszukiwania wczytuje do 300 ogłoszeń, zapisując je stronami w tle, i tylko je zapamiętuje.

`cargo build --no-default-features` buduje sam serwer bez Qt. `OLX_RADARS_QT_BOT_TOKEN=123:ABC cargo run -- --headless` rejestruje bota ze środowiska (token nie trafia do argumentów wiersza poleceń).

| Zmienna | Znaczenie |
|---|---|
| `OLX_RADARS_QT_HOME` | katalog danych (domyślnie `~/.local/share/olx-radars-qt`: baza `olx-radars-qt.db` z uprawnieniami 0600 — są w niej tokeny botów — oraz profile użytkownika `profiles/*.toml`) |
| `OLX_RADARS_QT_PROXY` | proxy dla zapytań do OLX (`http://`, `socks5://`) |
| `OLX_RADARS_QT_OFFLINE=1` | nie łączyć się z OLX ani z Telegramem (harmonogram i boty wyłączone); do testów i pokazów |
| `OLX_RADARS_QT_BOT_TOKEN` | zarejestruj bota przy starcie |
| `QT_SCALE_FACTOR` | skala interfejsu (ma pierwszeństwo przed ustawieniem w aplikacji) |
| `RUST_LOG` | poziom logów, domyślnie `olx_radars_qt=info` |

**Licencja nie została wybrana**: nie ma pliku LICENSE, a w `Cargo.toml` jest `publish = false`. Przed publikacją wybierz licencję.

## Funkcje
### Telegram
* Potrzebny jest **token** bota (samo Bot ID nie wystarcza: wynika z tokenu i jest sprawdzane przez `getMe`). Czat: napisz do bota `/start`, a potem zatwierdź czat w aplikacji albo wpisz Chat ID ręcznie.
* Polecenia wykonują tylko zatwierdzone czaty: `/add [domena] zapytanie | min-maks | miasto,km | kategoria`, `/list`, `/search` (ta sama składnia, jednorazowo), `/pause ID`, `/resume ID`, `/del ID`, `/id`, `/favorites`, `/fav pl:123`, `/top [N]`, `/ai pl:123`, `/price pl:123`, `/export [csv|xlsx] [all|rated|ai]`. Przykład: `/add obyavleniya.kaspi.kz ноутбук | 0-300000 | Алматы | Ноутбуки`. Wszystko po zapytaniu jest opcjonalne; zapytanie można pominąć tylko w Kaspi Ogłoszeniach z kategorią; promień działa tylko na OLX.
* **Czat widzi tylko dane własnych wyszukiwań.**
* Powiadomienia: nowe ogłoszenie, obniżka ceny, ponowne pojawienie się (po 48 h), ocena AI powyżej progu, wysokie ryzyko. Każdy rodzaj włącza się osobno.
* Wiadomość jest krótka: tytuł jako link, cena, ocena AI (jeśli jest), miasto, stan, cechy i ID ogłoszenia (`pl:123`); wiersz bez wartości jest pomijany. Dołączane są 0–2 zdjęcia przez link (domyślnie 1, nic nie jest pobierane); jeśli Telegram ich nie przyjmie, przychodzi sam tekst.
* Przyciski: **„Pokaż / Ukryj analizę AI”** (gdy analiza istnieje) zmieniają tę samą wiadomość, a także „Do ulubionych” oraz „Analiza” / „Analizuj ponownie”. Przyciski AI są tylko przy włączonym AI i włączonej analizie w ustawieniach wiadomości. Gotowa analiza jest dopisywana do już wysłanej wiadomości.
* Ustawienia wiadomości: liczba zdjęć, analiza AI (wyłączona, pod przyciskiem lub od razu), cechy (czy pokazywać, ile, tylko wymienione).
* Wiadomości są w języku interfejsu.

### Działanie
* Pierwsze uruchomienie wyszukiwania wczytuje do 300 ogłoszeń, zapisując je stronami w tle, i tylko je zapamiętuje. „Nowe” rozpoznaje się po ID i czasie utworzenia (według zegara OLX, nie Twojego komputera).
* **„Załaduj więcej”** dodaje kolejne 50 starszych ogłoszeń bez powtórzeń, wiadomości w Telegramie i zadań AI. Przy okresie publikacji ładowanie trwa, aż okres zostanie pokryty, do 5000 ogłoszeń.
* Zapytania odczytu do serwisów mają do 3 prób z rosnącą przerwą przy przekroczeniu czasu, zerwanym połączeniu i 5xx; 429 jest ponawiane tylko, gdy `Retry-After` wynosi najwyżej 30 s. Błąd dla jednego miasta nie przekreśla wyników pozostałych.
* Nieudana strona wyszukiwania jest ponawiana po 30 s, 2 min, 10 min i 1 h; potem zostaje przycisk „Ponów”. Ładowanie trwa dalej po restarcie.
* **Kompletność** widać dla każdego wyszukiwania: znalezione przez serwis, wczytane, wyświetlone, niewyświetlone i stan (ładowanie, oczekiwanie na ponowienie, zakończone, ograniczone przez serwis, błąd). OLX zwraca najwyżej 1000 wyników na zapytanie; dalej wyszukiwanie dzieli się na przedziały cen, a tam, gdzie kompletności nie da się udowodnić, jest oznaczone jako *ograniczone*, a nie kompletne.
* Ogłoszenie jest oznaczane jako wysłane dopiero po udanym `sendMessage`; błędy są ponawiane. 429 z Telegramu uwzględnia `retry_after`.
* **Zapytania:** kilka fraz oddzielonych przecinkami; każda fraza × miasto × kategoria to jedno zapytanie, najwyżej 12; okno pokazuje, co zostanie zastosowane. Dodanie fraz zachowuje wczytane ogłoszenia; usunięcie frazy wczytuje listę od nowa (okno o tym informuje).
* Obniżki cen, wyrazy wykluczające, miasto + promień, filtr ceny. Gdy ustawiony jest okres publikacji, ogłoszenia bez daty są ukrywane. Błędy we wpisanych danych (zakres cen, data, promień bez miasta, nieznane miasto lub kategoria) są pokazywane przed zapisem.

### Serwisy, kategorie, filtry
* Serwisy to profile TOML (`profiles/*.toml`): olx.pl, olx.ua, olx.ro, olx.bg, olx.pt, olx.kz, olx.uz oraz **kaspi.kz** i **obyavleniya.kaspi.kz** (niżej). Nowy rynek to nowy plik, bez zmian w kodzie. `olx.by` nie istnieje i jest zablokowany; olx.ba i olx.com.br nie są obsługiwane.
* **Kaspi Shop**: słowa, cena (sprawdzana przez aplikację), 346 miast, stała lista kategorii (w tym smartfony i gadżety), strona po stronie z przerwą 10 s (`Crawl-delay`). Cechy kategorii (marka, pamięć…) są; filtra stanu nie ma.
* **Kaspi Ogłoszenia**: słowa, 433 miejscowości, kategorie i ich cechy, strona po stronie; wymagane są słowa lub kategoria. Odpowiedź serwisu jest sprawdzana: jeśli miasto, kategoria lub cecha nie zostały zastosowane, wyniki nie są pokazywane. Nowe ogłoszenia są uzupełniane danymi z ich własnej strony. `robots.txt` jest przestrzegany: nie pozwala na zakresy liczbowe ani sortowanie serwisu, więc cena, typ sprzedawcy i data publikacji są sprawdzane lokalnie.
* Miasta (podpowiedzi, z powiatem), kategorie (poziomy 1–2 jednym zapytaniem, głębsze na żądanie).
* Filtry: cena, kilka miast + promień, region, kilka kategorii, stan (nowy/używany), typ sprzedawcy, okres publikacji, zamiana, wyrazy wykluczające (bez rozróżniania znaków diakrytycznych). Oferowane są tylko filtry, które obsługuje serwis i kategoria; pozostałe są ukryte, a zapisany — zdjęty z powiadomieniem.
* **Cechy kategorii (v0.5):** marka, model, rok, przebieg, pamięć, pokoje, powierzchnia… Lista pochodzi z publicznego katalogu filtrów samego serwisu, więc dla każdej kategorii i rynku jest inna. Przy listach można wybrać kilka wartości (LUB), dla liczb podaje się zakres; wybór jest sprawdzany przed zapisem, a stare wyszukiwania działają jak dotąd. Filtr stanu jest oferowany tylko tam, gdzie serwis go ma (nie ma go w nieruchomościach). Dowody i analiza luk: [docs/RESEARCH-OLX-KZ.md](docs/RESEARCH-OLX-KZ.md).

### Tabela ogłoszeń i akcje zbiorcze
* Jeden wiersz na ogłoszenie (bez duplikatów między wyszukiwaniami), 14 kolumn, sortowanie, kolejność/szerokość/widoczność kolumn, szybkie filtry, statystyki po każdym wyszukiwaniu i serwisie, po 50 wierszy na stronę (pierwsza, poprzednia, następna, ostatnia, numer strony), karta z obrazami (opcjonalnie) i historią ceny. Opinie (łącznie, pozytywne 4–5, neutralne 3, negatywne 1–2) są liczone osobno od ogłoszeń.
* **Karta ogłoszenia:** Kaspi Shop pokazuje opis, cechy, sprzedawców z cenami i opinie na żądanie (autorzy opinii nie są zapisywani); Kaspi Ogłoszenia — sprzedawcę, datę pojawienia się na stronie, wyświetlenia i cechy. Historia ceny to „wg obserwacji aplikacji”.
* **Zaznaczanie polami wyboru**, które przetrwa sortowanie i filtry, „zaznacz wszystko” dla bieżącego wyboru oraz pasek akcji: eksport, ulubione, status (Nowe / Obserwuję / Skontaktowano się / Odrzucone / Zakończone), kopiowanie i otwieranie linków, **porównanie AI** (2–6 ogłoszeń), **wysyłanie do Telegramu**, **usuwanie** (ukrywa ogłoszenie i wstrzymuje jego odświeżanie przez wyszukiwania; historia zostaje, przywracanie w „Ustawieniach”). Częściowe błędy są pokazywane dla każdego ogłoszenia.
* Karta dla każdego otwartego wyszukiwania; otwarte karty, bieżąca strona, motyw i język są zapamiętywane.

### AI (opcjonalnie)
* Domyślnie wyłączone, monitoring działa bez niego. Dostawcy: **MCP** (polecenie stdio lub HTTP; narzędzie `analyze_listing`, do porównania `compare_listings`), **API zgodne z OpenAI** (LM Studio, llama.cpp, vLLM, OpenAI…), **Ollama**. Klucz API jest czytany ze zmiennej środowiskowej, której nazwę podasz; sam klucz nigdzie nie jest zapisywany.
* **AI Setup Center**: test połączenia z listą modeli / narzędzi MCP, test modelu, parametry (temperatura, Top P, maks. tokenów, okno kontekstu, odpowiedź strukturalna, tryb rozumowania — tylko jeśli dostawca je obsługuje), limit czasu/powtórzenia/równoległość/częstotliwość, profile konfiguracji, edytor promptu systemowego z przywracaniem, porównanie modeli na jednym ogłoszeniu (jakość, szybkość, koszt przy znanych cenach), statystyki użycia, katalog modeli, kolejka, znaczek „lokalnie” dla w pełni lokalnych konfiguracji.
* Do modelu wysyłane są: publiczne dane ogłoszenia (tytuł, cena, stan, zamiana, miasto, serwis, opis, historia ceny, parametry ogłoszenia), warunki wyszukiwania (zapytanie, zakres cen, kategorie, miasta, stan, cechy) i dane lokalnego dopasowania; sprzedawca, typ sprzedawcy, data publikacji, dostawa, bonusy, rabaty i zdjęcia nie są wysyłane. Osobno, jeśli to włączysz, stan mieszkania ze zdjęć może ocenić model na twoim komputerze; zdjęcia nie trafiają do usług internetowych. Ocena (0–100) to rekomendacja modelu, a nie gwarancja. Werdykt zawsze wynika z oceny według stałej tabeli; błędna odpowiedź to błąd zadania, a nie wymyślona ocena. Język odpowiedzi jest taki sam jak język interfejsu.
* **Historia**: każde porównanie AI jest zapisywane z linkami, datą, danymi wejściowymi i odpowiedzią; dla tego samego zestawu otwiera się gotowy raport, a nowe zapytanie tylko przyciskiem **„Odśwież analizę AI”**. Wcześniejsze oceny ogłoszenia widać na jego karcie.
* **Masowa analiza AI** 1–20 ogłoszeń zaznaczonych w tabeli: każde oceniane osobno, błąd w jednym nie zatrzymuje pozostałych; widać postęp, pozostałe zadania można anulować, nieudane ponowić, wcześniejsze wyniki są wykorzystywane ponownie, a praca trwa po restarcie. Cenę rynkową liczy program. Dla nieruchomości ocena jest orientacyjna (miasto i cena za m² nie są uwzględniane), dla odzieży słaba (rozmiar nie jest uwzględniany).
* **Podobne ogłoszenia** (lokalnie, AI niepotrzebne): dopasowanie po marce, modelu, pamięci, powierzchni i innych cechach, prawdopodobne duplikaty i typowa (mediana) cena; cecha niepodana w jednym z ogłoszeń nie liczy się ani jako zgodność, ani jako różnica. Te dane dostaje także model.
* **Okno rynku** (liczone przez program z ogłoszeń, nie z transakcji): średnia, mediana, minimum, maksimum, najczęstszy przedział cen, rozkład, modele, najlepsze oferty i podejrzane ceny z przyczyną. Nowe i używane oraz różne waluty nigdy się nie mieszają.

### Diagnostyka i pomoc
* **Diagnostyka** zbiera błędy API / MCP / Telegramu: tytuł, przyczynę (także tę podaną przez serwer), kroki naprawy, kod HTTP, endpoint, etap, odpowiedź serwera, czas i licznik powtórzeń; filtr, „Ponów”, kopiowanie raportu. Klucze, tokeny i hasła są wszędzie maskowane (`***`).
* **Pomoc**: znaczek „?” przy sekcjach i ustawieniach otwiera tematy z wyszukiwarką i odnośnikami; podpowiedzi wyłącza się w „Ustawieniach”.

### Eksport
XLSX (arkusze: Ogłoszenia, Analiza AI, Historia cen, Statystyki; prawdziwe liczby i daty, formatowanie warunkowe, hiperłącza) oraz CSV (UTF-8, opcjonalny BOM, `,` `;` lub tabulator). Tryby: wszystkie / bieżący wybór / zaznaczone / AI ≥ 80 / z AI / bez AI. Wstrzykiwanie formuł jest neutralizowane.

### Interfejs
Cztery motywy — White-Blue-Green (domyślny), Gruvbox Light (Sepia), Discord Dark, Black OLED — i cztery języki — English, Русский, Українська, Polski — przełączane w locie. Tłumaczenia są w `assets/i18n/{en,uk,pl}.json` (kluczem jest tekst rosyjski); test nie przepuszcza nieprzetłumaczonego tekstu.

## Rozwój
* `cargo test` — atrapy serwerów OLX/Telegram/AI, prawdziwe fixture'y; `cargo test -- --ignored live` — prawdziwy OLX (tylko odczyt).
* Schemat bazy jest wersjonowany (`PRAGMA user_version`); przed aktualizacją powstaje kopia `olx-radars-qt.db.bak-vN`. Migracja 012 (ładowanie) wykonuje się sama; jej kopia to `olx-radars-qt.db.bak-v11`.
* Pomysły i algorytmy z otwartych projektów MIT wymieniono w `NOTICE`: nikuscs/olx-tracker, OLXRadar, olx-monitor, olx-mcp.
