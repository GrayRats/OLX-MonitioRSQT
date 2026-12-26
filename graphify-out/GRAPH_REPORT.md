# Graph Report - OLX  (2026-12-26)

## Corpus Check
- 76 files · ~149,818 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 12 file(s) not represented in the graph (top: .toml 9, (none) 2, .qml 1)

## Summary
- 1425 nodes · 3001 edges · 72 communities (52 shown, 20 thin omitted)
- Extraction: 98% EXTRACTED · 2% INFERRED · 0% AMBIGUOUS · INFERRED: 48 edges (avg confidence: 0.85)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `32db7ceb`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Store
- nuxt.rs
- listings.rs
- ListingsModel
- Backend
- scoring.rs
- core.rs
- analyzer.rs
- olx/mod.rs
- notify.rs
- queue.rs
- profile.rs
- .new
- telegram.rs
- export/mod.rs
- i18n_coverage.rs
- provider.rs
- mcp.rs
- xlsx.rs
- diag.rs
- icons.rs
- secrets.rs
- AnalysisRequest
- AiSettings
- csv.rs
- Val
- Mode
- attrs.rs
- classifieds.rs
- shop.rs
- olx_radar
- setup.rs
- Changelog
- Core
- store.rs
- refs.rs
- bulk.rs
- Row
- Store
- gui.rs
- ollama_tags
- 1. Что найдено
- netinfo.rs
- 002_multidomain.sql
- .spawn_bulk
- Features
- Funkcje
- NotifySettings
- super
- migrate
- errors.rs
- icons/README.md
- Возможности
- 008_diag_ai.sql
- City
- 005_ai_queue.sql
- 007_listing_meta.sql
- 006_favorites_notify.sql
- 009_filter_defs.sql
- robots.rs
- Sort
- OlxClient
- Тестирование OLX Radar 0.6.0
- Where

## God Nodes (most connected - your core abstractions)
1. `Store` - 84 edges
2. `Backend` - 77 edges
3. `Core` - 64 edges
4. `ListingsModel` - 37 edges
5. `Row` - 31 edges
6. `AiSettings` - 29 edges
7. `Store` - 21 edges
8. `AnalysisRequest` - 19 edges
9. `Listing` - 18 edges
10. `mk()` - 18 edges

## Surprising Connections (you probably didn't know these)
- `ai_followups_go_to_the_searchs_chat_only_for_good_or_risky_finds()` --calls--> `job()`  [INFERRED]
  src/core.rs → src/ai/analyzer.rs
- `build_request()` --calls--> `listing_payload()`  [INFERRED]
  src/ai/compare.rs → src/ai/mod.rs
- `openai_sends_schema_and_key_and_returns_content()` --calls--> `header()`  [INFERRED]
  src/ai/provider.rs → src/export/mod.rs
- `ollama_tags_and_latest_suffix()` --calls--> `mk()`  [INFERRED]
  src/ai/setup.rs → src/store.rs
- `parse_add()` --calls--> `num()`  [INFERRED]
  src/bot.rs → src/export/csv.rs

## Import Cycles
- 2-file cycle: `src/olx/mod.rs -> src/olx/refs.rs -> src/olx/mod.rs`
- 2-file cycle: `src/filters.rs -> src/store.rs -> src/filters.rs`

## Communities (72 total, 20 thin omitted)

### Community 1 - "nuxt.rs"
Cohesion: 0.13
Nodes (13): escapes_and_text(), example_from_nuxt(), float(), many_parameters_are_fast(), matches_node_oracle(), MAX_DEPTH, MAX_INPUT, numbers_and_keywords() (+5 more)

### Community 2 - "listings.rs"
Cohesion: 0.12
Nodes (19): ai_tone(), cell(), cells_text_and_tooltips(), COLUMNS, cyrillic_text_search_is_case_insensitive(), dedups_across_searches_and_computes_stats(), EXPORT_FETCH_CAP, FETCH_CAP (+11 more)

### Community 3 - "ListingsModel"
Cohesion: 0.05
Nodes (15): card_gets_two_validated_urls_or_none_when_switched_off(), card_json(), Cell, default_columns(), default_desc(), ListingsModel, path_from_url(), sanitize_columns() (+7 more)

### Community 5 - "scoring.rs"
Cohesion: 0.08
Nodes (22): clamps_defaults_and_alias_fields(), clean_list(), extract_json_object(), list_schema(), MAX_ITEM_CHARS, MAX_ITEMS, MAX_SUMMARY_CHARS, NOW (+14 more)

### Community 6 - "core.rs"
Cohesion: 0.06
Nodes (37): ai_followups_go_to_the_searchs_chat_only_for_good_or_risky_finds(), ai_row(), bodies(), bulk_send_goes_to_the_searchs_chat_and_reports_each_failure(), calls(), DATA_DIR, disabled_event_types_are_skipped_but_remembered(), Env (+29 more)

### Community 7 - "analyzer.rs"
Cohesion: 0.06
Nodes (30): AiEvent, analyzes_stores_and_derives_verdict_from_score(), bad_answers_store_nothing_and_missing_listing_is_gone(), cache_prevents_repeat_calls_until_content_or_model_changes_or_forced(), disabled_ai_queues_nothing(), Engine, finished_jobs_are_announced_with_their_asker(), GOOD (+22 more)

### Community 8 - "olx/mod.rs"
Cohesion: 0.14
Nodes (22): a_server_that_ignores_offset_cannot_trap_the_client(), attributes_travel_as_the_api_expects_and_plain_searches_are_unchanged(), domains(), live_all_domains(), live_filter_catalog_and_attribute_search(), live_images(), live_search_filters_and_city(), Loc (+14 more)

### Community 9 - "notify.rs"
Cohesion: 0.12
Nodes (19): fmt_price(), group_thousands(), state_label(), ai(), ai_report(), buttons_and_callbacks_roundtrip(), clip(), drop_and_comeback_headlines() (+11 more)

### Community 10 - "queue.rs"
Cohesion: 0.11
Nodes (16): analysis(), answer_target_is_remembered_and_attached_to_an_existing_job(), backoff_secs(), claim_is_fifo_and_exclusive(), failures_back_off_then_stick(), Job, JOB_COLS, MAX_ATTEMPTS (+8 more)

### Community 11 - "profile.rs"
Cohesion: 0.12
Nodes (21): domain_error(), EMBEDDED, embedded_profiles_are_consistent(), FilterSupport, init(), new_domain_without_code_changes_and_second_level_tld(), olx_by_is_unavailable_even_if_a_profile_is_supplied(), PLACEHOLDERS (+13 more)

### Community 12 - ".new"
Cohesion: 0.33
Nodes (7): attributes_are_offered_validated_cached_and_saved_with_the_search(), kaspi_classifieds_search_needs_a_category_drops_olx_only_filters_and_reads_the_category_page(), kz_catalog_body(), kz_tree(), refresh_secrets(), save_search_rejects_ids_from_another_marketplace(), the_condition_filter_is_dropped_where_the_marketplace_has_no_such_filter()

### Community 13 - "telegram.rs"
Cohesion: 0.19
Nodes (14): a_refused_album_falls_back_to_single_photos_and_total_failure_is_reported(), api_error_does_not_leak_token(), api_failures_are_classified_with_a_masked_endpoint_and_the_real_reason(), callback_presses_and_messages_are_parsed(), keyboard_document_and_toast_requests(), Me, photos_go_out_by_url_as_photo_or_album(), retries_after_429_and_ok() (+6 more)

### Community 14 - "export/mod.rs"
Cohesion: 0.16
Nodes (19): all_columns(), an_unusable_url_degrades_to_a_plain_title_instead_of_failing_the_export(), empty_selection_still_produces_a_valid_workbook(), export_to_file(), exports_do_not_drop_rows_the_view_would_truncate(), EXTRA_COLUMNS, files_are_written_to_disk(), fixture() (+11 more)

### Community 15 - "i18n_coverage.rs"
Cohesion: 0.09
Nodes (20): headless_runs_without_a_display_keeps_files_private_and_stops_cleanly(), running(), spawn(), stop(), v01_database_is_migrated_by_the_real_binary_without_data_loss_and_restarts_are_idempotent(), wait_until(), asset_strings(), cyrillic_literals() (+12 more)

### Community 16 - "provider.rs"
Cohesion: 0.25
Nodes (13): build(), chat(), http(), live_openai_compatible(), ollama_generate_roundtrip(), openai_errors_are_reported_without_secrets(), openai_falls_back_when_structured_output_is_rejected(), openai_sends_schema_and_key_and_returns_content() (+5 more)

### Community 17 - "mcp.rs"
Cohesion: 0.10
Nodes (17): a_model_server_given_as_mcp_is_named_as_such(), Args, call_kind(), calls_the_tool_with_listing_prompt_and_schema(), connected(), endpoint_label(), is_openai_server(), mcp_fail() (+9 more)

### Community 18 - "xlsx.rs"
Cohesion: 0.14
Nodes (14): Format, Csv, Xlsx, clip(), Fmts, head(), MAX_CELL_CHARS, MAX_LINKS (+6 more)

### Community 19 - "diag.rs"
Cohesion: 0.07
Nodes (39): api_statuses_map_to_specific_kinds(), Category, Api, Mcp, Telegram, classify(), clean_endpoint(), contains_any() (+31 more)

### Community 20 - "icons.rs"
Cohesion: 0.23
Nodes (12): attr(), check_path(), every_embedded_icon_is_valid_unique_and_kebab_case(), every_svg_file_on_disk_is_registered(), get(), Icon, json(), icons! (+4 more)

### Community 21 - "secrets.rs"
Cohesion: 0.06
Nodes (10): idempotent(), is_header_line(), MASK, mask_bearer(), mask_headers(), mask_kv(), mask_sk_keys(), mask_telegram_tokens() (+2 more)

### Community 22 - "AnalysisRequest"
Cohesion: 0.16
Nodes (7): Arc<Mock>, AnalysisRequest, AiProvider, Completion, Ollama, OpenAiCompatible, Client

### Community 23 - "AiSettings"
Cohesion: 0.10
Nodes (15): AiSettings, answer_language(), build_request(), build_request_for(), content_hash(), Kind, Compare, Score (+7 more)

### Community 24 - "csv.rs"
Cohesion: 0.38
Nodes (8): cell(), cols(), guard(), num(), only_selected_columns_in_the_given_order(), row(), utf8_bom_quoting_delimiter_and_numbers(), write()

### Community 25 - "Val"
Cohesion: 0.33
Nodes (7): text_or_empty(), Val, Date, Empty, Num, Text, value()

### Community 26 - "Mode"
Cohesion: 0.25
Nodes (8): Mode, All, Filtered, Rated, Selected, WithAi, WithoutAi, mode_label()

### Community 27 - "attrs.rs"
Cohesion: 0.08
Nodes (22): an_attribute_is_sent_only_with_its_own_category(), applicability_follows_the_category_scope(), applicable(), attr_params(), AttrFilter, catalog(), CATEGORY_BOUND_GENERIC, Choice (+14 more)

### Community 28 - "classifieds.rs"
Cohesion: 0.16
Nodes (14): apply_local(), categories_and_first_page_are_read_and_robots_txt_is_obeyed(), extract_state(), home(), live_kaspi_classifieds(), OlxClient, page(), parse_adverts() (+6 more)

### Community 30 - "shop.rs"
Cohesion: 0.14
Nodes (12): a_429_is_reported_and_not_worked_around(), cards_become_listings_with_a_working_public_link(), CATEGORIES, DEFAULT_CITY, OlxClient, PAGE_SIZE, params(), parse_cards() (+4 more)

### Community 33 - "setup.rs"
Cohesion: 0.15
Nodes (29): ACTIVE_KEY, active_profile(), benchmark(), connection_failures_explain_themselves_and_hide_the_key(), ConnReport, cost_of(), failed(), last_steps() (+21 more)

### Community 34 - "Changelog"
Cohesion: 0.22
Nodes (9): 0.1.0, 0.2.0 — Release candidate, 0.2.1 — аудит и исправления, 0.3.0 — массовые действия, темы, язык, вкладки поисков, 0.4.0 — диагностика, AI Setup Center, справка, 0.5.0 — характеристики категорий в поиске (по исследованию OLX.kz), 0.6.0 — Kaspi Shop и Kaspi Объявления, Changelog (+1 more)

### Community 35 - "Core"
Cohesion: 0.05
Nodes (41): AddSpec, ai_command(), ai_command_shows_stored_analysis_or_queues_one_for_the_asker(), ai_ready(), export_sends_a_scoped_file_and_is_rate_limited(), extra_command(), fav_button_toggles_and_answers(), favorites_roundtrip_and_other_chats_cannot_touch_them() (+33 more)

### Community 36 - "store.rs"
Cohesion: 0.18
Nodes (21): format_message(), Bot, cosmetic_edit_keeps_history_filter_edit_resets(), deleting_or_resetting_a_search_leaves_no_price_history_behind(), excluded_listings_are_ignored_by_searches_until_restored(), first_run_is_silent_then_new_by_id(), insert_listing(), is_after() (+13 more)

### Community 37 - "refs.rs"
Cohesion: 0.27
Nodes (13): build_tree(), Category, clean_path(), FACET_LIMIT, FacetItem, fx(), LEVEL2_LIMIT, loads_two_levels_then_expands_on_demand_against_mock() (+5 more)

### Community 38 - "bulk.rs"
Cohesion: 0.10
Nodes (22): build_request(), builds_a_numbered_bounded_request_without_seller_names(), compare(), COMPARE_SYSTEM, compares_through_an_openai_compatible_server_without_a_score_schema(), DESCRIPTION_CHARS, MAX_LISTINGS, MIN_LISTINGS (+14 more)

### Community 39 - "Row"
Cohesion: 0.21
Nodes (11): listing_payload(), tail_line(), json_list(), ListingFilter, map_row(), order_expr(), price_history_column_and_details(), q() (+3 more)

### Community 41 - "gui.rs"
Cohesion: 0.21
Nodes (5): apply_saved_scale(), CORE, RT, run(), scale_from_setting()

### Community 42 - "ollama_tags"
Cohesion: 0.20
Nodes (10): http_fail(), kind_fail(), message_of(), net_fail(), get_json(), ollama_tags(), openai_models(), Store (+2 more)

### Community 43 - "1. Что найдено"
Cohesion: 0.15
Nodes (13): 1.1 Каталог фильтров — `GET /api/v1/offers/metadata/filters/` [наблюдалось], 1.2 Зависимость от категории [наблюдалось], 1.3 Параметры запроса и как сервер их применяет [наблюдалось], 1.3a Фильтр состояния есть не везде [наблюдалось], 1.4 Характеристики объявления [наблюдалось], 1.5 Категории [наблюдалось], 1.6 Ограничения API [наблюдалось], 1. Что найдено (+5 more)

### Community 44 - "netinfo.rs"
Cohesion: 0.19
Nodes (5): host_of(), is_local_endpoint(), is_local_host(), is_local_ipv4(), is_local_ipv6()

### Community 45 - "002_multidomain.sql"
Cohesion: 0.13
Nodes (19): bots, idx_ph, listings, price_history, searches, targets, categories, cities (+11 more)

### Community 50 - "Features"
Cohesion: 0.15
Nodes (13): AI (optional), Behaviour, Development, Diagnostics and help, Export, Features, Interface, Listings table and bulk actions (+5 more)

### Community 51 - "Funkcje"
Cohesion: 0.15
Nodes (13): AI (opcjonalnie), Diagnostyka i pomoc, Działanie, Eksport, Funkcje, Interfejs, OLX Radar, Rozwój (+5 more)

### Community 52 - "NotifySettings"
Cohesion: 0.25
Nodes (5): Ai, ai_tooltip(), ai_block(), NotifySettings, settings_decide_what_is_sent()

### Community 53 - "super"
Cohesion: 0.13
Nodes (10): cost_level_label(), SHORTLIST_MIN, table_from_spec(), Verdict, Doubtful, Good, HighRisk, Interesting (+2 more)

### Community 55 - "errors.rs"
Cohesion: 0.39
Nodes (6): connection_failures_are_explained_without_the_url(), http_message(), net_message(), statuses_get_actionable_hints(), telegram_descriptions_are_translated_but_not_lost(), tg_description()

### Community 57 - "Возможности"
Cohesion: 0.15
Nodes (13): AI (необязательно), OLX Radar, Telegram, Быстрый старт, Возможности, Диагностика и справка, Интерфейс, Площадки, категории, фильтры (+5 more)

### Community 58 - "008_diag_ai.sql"
Cohesion: 0.60
Nodes (4): ai_usage, diag_events, idx_ai_usage_at, idx_diag_last

### Community 59 - "City"
Cohesion: 0.31
Nodes (6): city_suggestions_exact_first_and_deduped(), rank_cities(), City, parse_cities(), parses_real_city_fixture_shape(), same_named_villages_keep_distinct_ids_and_municipality()

### Community 60 - "005_ai_queue.sql"
Cohesion: 0.83
Nodes (3): ai_queue, idx_ai_queue_active, idx_ai_queue_status

### Community 65 - "robots.rs"
Cohesion: 0.36
Nodes (5): KASPI, longest_match_wins_allow_wins_ties_and_empty_files_allow_everything(), matches(), Robots, the_real_kaspi_rules_allow_category_pages_and_forbid_api_and_queries()

### Community 66 - "Sort"
Cohesion: 0.29
Nodes (6): sort_param(), Sort, Newest, PriceAsc, PriceDesc, Relevance

### Community 69 - "Тестирование OLX Radar 0.6.0"
Cohesion: 0.50
Nodes (4): Живые проверки (вручную, `--ignored`), Матрица критериев приёмки, Тестирование OLX Radar 0.6.0, Что автоматически НЕ проверено (честный список)

## Knowledge Gaps
- **44 isolated node(s):** `olx_radar`, `Cached`, `Gone`, `Score`, `Compare` (+39 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 410 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **20 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Store` connect `Store` to `setup.rs`, `Core`, `store.rs`, `scoring.rs`, `core.rs`, `bulk.rs`, `analyzer.rs`, `notify.rs`, `.new`, `export/mod.rs`, `xlsx.rs`, `NotifySettings`, `migrate`, `AiSettings`?**
  _High betweenness centrality (0.131) - this node is a cross-community bridge._
- **What connects `olx_radar`, `Cached`, `Gone` to the rest of the system?**
  _44 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Store` be split into smaller, more focused modules?**
  _Cohesion score 0.1140819964349376 - nodes in this community are weakly interconnected._
- **Why does `Core` connect `Core` to `Store`, `ListingsModel`, `store.rs`, `OlxClient`, `core.rs`, `analyzer.rs`, `attrs.rs`, `.new`, `telegram.rs`, `City`?**
  _High betweenness centrality (0.076) - this node is a cross-community bridge._
- **Should `nuxt.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.13360323886639677 - nodes in this community are weakly interconnected._
- **Why does `Backend` connect `Backend` to `gui.rs`, `.spawn_op`, `.spawn_bulk`, `.spawn_setup`, `.spawn_refs`?**
  _High betweenness centrality (0.075) - this node is a cross-community bridge._
- **Should `listings.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.12318840579710146 - nodes in this community are weakly interconnected._