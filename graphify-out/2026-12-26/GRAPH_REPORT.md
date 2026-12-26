# Graph Report - OLX  (2026-12-26)

## Corpus Check
- 69 files · ~108,508 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 10 file(s) not represented in the graph (top: .toml 7, (none) 2, .qml 1)

## Summary
- 1290 nodes · 2706 edges · 65 communities (46 shown, 19 thin omitted)
- Extraction: 98% EXTRACTED · 2% INFERRED · 0% AMBIGUOUS · INFERRED: 45 edges (avg confidence: 0.85)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `0861a266`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Store
- bot.rs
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
- main.rs
- images.rs
- olx_radar
- setup.rs
- OLX Radar
- Core
- store.rs
- i18n.rs
- bulk.rs
- Row
- Store
- gui.rs
- test_connection
- 1. Что найдено
- netinfo.rs
- 002_multidomain.sql
- .spawn_bulk
- compare.rs
- Search
- NotifySettings
- super
- migrate
- errors.rs
- icons/README.md
- long_messages_are_cut_below_the_telegram_limit_without_broken_markup
- 008_diag_ai.sql
- ImageSettings
- 005_ai_queue.sql
- 007_listing_meta.sql
- 006_favorites_notify.sql
- 009_filter_defs.sql

## God Nodes (most connected - your core abstractions)
1. `Store` - 84 edges
2. `Backend` - 77 edges
3. `Core` - 61 edges
4. `ListingsModel` - 37 edges
5. `Row` - 31 edges
6. `AiSettings` - 29 edges
7. `Store` - 21 edges
8. `AnalysisRequest` - 19 edges
9. `Search` - 17 edges
10. `mk()` - 17 edges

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

## Communities (65 total, 19 thin omitted)

### Community 1 - "bot.rs"
Cohesion: 0.27
Nodes (20): AddSpec, ai_command_shows_stored_analysis_or_queues_one_for_the_asker(), export_sends_a_scoped_file_and_is_rate_limited(), fav_button_toggles_and_answers(), favorites_roundtrip_and_other_chats_cannot_touch_them(), handle(), handle_text(), help() (+12 more)

### Community 2 - "listings.rs"
Cohesion: 0.08
Nodes (35): listing_payload(), Ai, ai_tone(), ai_tooltip(), cell(), cells_text_and_tooltips(), COLUMNS, cyrillic_text_search_is_case_insensitive() (+27 more)

### Community 3 - "ListingsModel"
Cohesion: 0.05
Nodes (14): card_gets_two_validated_urls_or_none_when_switched_off(), card_json(), Cell, default_columns(), default_desc(), ListingsModel, path_from_url(), sanitize_columns() (+6 more)

### Community 5 - "scoring.rs"
Cohesion: 0.18
Nodes (13): clamps_defaults_and_alias_fields(), clean_list(), extract_json_object(), list_schema(), MAX_ITEM_CHARS, MAX_ITEMS, MAX_SUMMARY_CHARS, NOW (+5 more)

### Community 6 - "core.rs"
Cohesion: 0.09
Nodes (24): ai_followups_go_to_the_searchs_chat_only_for_good_or_risky_finds(), ai_row(), bodies(), bulk_send_goes_to_the_searchs_chat_and_reports_each_failure(), calls(), DATA_DIR, disabled_event_types_are_skipped_but_remembered(), due() (+16 more)

### Community 7 - "analyzer.rs"
Cohesion: 0.14
Nodes (17): AiEvent, analyzes_stores_and_derives_verdict_from_score(), bad_answers_store_nothing_and_missing_listing_is_gone(), cache_prevents_repeat_calls_until_content_or_model_changes_or_forced(), disabled_ai_queues_nothing(), Engine, finished_jobs_are_announced_with_their_asker(), GOOD (+9 more)

### Community 8 - "olx/mod.rs"
Cohesion: 0.07
Nodes (47): city_suggestions_exact_first_and_deduped(), rank_cities(), a_server_that_ignores_offset_cannot_trap_the_client(), attributes_travel_as_the_api_expects_and_plain_searches_are_unchanged(), domains(), live_all_domains(), live_filter_catalog_and_attribute_search(), live_images() (+39 more)

### Community 9 - "notify.rs"
Cohesion: 0.14
Nodes (10): state_label(), ai_report(), buttons_and_callbacks_roundtrip(), clip(), keyboard(), long_replies_are_split_on_line_boundaries(), MAX_MESSAGE, SETTINGS_KEY (+2 more)

### Community 10 - "queue.rs"
Cohesion: 0.11
Nodes (16): analysis(), answer_target_is_remembered_and_attached_to_an_existing_job(), backoff_secs(), claim_is_fifo_and_exclusive(), failures_back_off_then_stick(), Job, JOB_COLS, MAX_ATTEMPTS (+8 more)

### Community 11 - "profile.rs"
Cohesion: 0.12
Nodes (17): domain_error(), EMBEDDED, embedded_profiles_are_consistent(), FilterSupport, init(), new_domain_without_code_changes_and_second_level_tld(), olx_by_is_unavailable_even_if_a_profile_is_supplied(), PLACEHOLDERS (+9 more)

### Community 12 - ".new"
Cohesion: 0.17
Nodes (8): attributes_are_offered_validated_cached_and_saved_with_the_search(), first_run_silent_second_run_notifies_and_failed_send_retries(), kz_catalog_body(), kz_tree(), refresh_secrets(), save_search_rejects_ids_from_another_marketplace(), SearchInput, valid_domain()

### Community 13 - "telegram.rs"
Cohesion: 0.17
Nodes (14): a_refused_album_falls_back_to_single_photos_and_total_failure_is_reported(), api_error_does_not_leak_token(), api_failures_are_classified_with_a_masked_endpoint_and_the_real_reason(), callback_presses_and_messages_are_parsed(), keyboard_document_and_toast_requests(), Me, photos_go_out_by_url_as_photo_or_album(), retries_after_429_and_ok() (+6 more)

### Community 14 - "export/mod.rs"
Cohesion: 0.14
Nodes (22): all_columns(), an_unusable_url_degrades_to_a_plain_title_instead_of_failing_the_export(), empty_selection_still_produces_a_valid_workbook(), export_to_file(), exports_do_not_drop_rows_the_view_would_truncate(), EXTRA_COLUMNS, files_are_written_to_disk(), fixture() (+14 more)

### Community 15 - "i18n_coverage.rs"
Cohesion: 0.09
Nodes (20): headless_runs_without_a_display_keeps_files_private_and_stops_cleanly(), running(), spawn(), stop(), v01_database_is_migrated_by_the_real_binary_without_data_loss_and_restarts_are_idempotent(), wait_until(), asset_strings(), cyrillic_literals() (+12 more)

### Community 16 - "provider.rs"
Cohesion: 0.20
Nodes (14): build(), chat(), http(), live_openai_compatible(), Ollama, ollama_generate_roundtrip(), openai_errors_are_reported_without_secrets(), openai_falls_back_when_structured_output_is_rejected() (+6 more)

### Community 17 - "mcp.rs"
Cohesion: 0.10
Nodes (18): a_model_server_given_as_mcp_is_named_as_such(), Args, call_kind(), calls_the_tool_with_listing_prompt_and_schema(), connected(), endpoint_label(), is_openai_server(), mcp_fail() (+10 more)

### Community 18 - "xlsx.rs"
Cohesion: 0.17
Nodes (11): clip(), Fmts, head(), MAX_CELL_CHARS, MAX_LINKS, MAX_URL, put_val(), text_len() (+3 more)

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
Cohesion: 0.21
Nodes (5): Arc<Mock>, AnalysisRequest, AiProvider, Completion, OpenAiCompatible

### Community 23 - "AiSettings"
Cohesion: 0.10
Nodes (15): AiSettings, answer_language(), build_request(), build_request_for(), content_hash(), Kind, Compare, Score (+7 more)

### Community 24 - "csv.rs"
Cohesion: 0.38
Nodes (8): cell(), cols(), guard(), num(), only_selected_columns_in_the_given_order(), row(), utf8_bom_quoting_delimiter_and_numbers(), write()

### Community 25 - "Val"
Cohesion: 0.29
Nodes (8): text_or_empty(), Val, Date, Empty, Num, Text, value(), cost_level_label()

### Community 26 - "Mode"
Cohesion: 0.25
Nodes (8): Mode, All, Filtered, Rated, Selected, WithAi, WithoutAi, mode_label()

### Community 27 - "attrs.rs"
Cohesion: 0.05
Nodes (30): apply_client(), build_queries(), CategoryRef, CityRef, client_filters(), combos_dedup_and_cap(), exclude_words_ignore_case_and_diacritics_in_every_market_language(), Filters (+22 more)

### Community 28 - "main.rs"
Cohesion: 0.47
Nodes (3): build_core(), data_dir(), main()

### Community 30 - "images.rs"
Cohesion: 0.18
Nodes (7): clean_url(), for_card(), is_public_host(), MAX_IMAGES, MAX_URL_CHARS, pick(), SETTINGS_KEY

### Community 33 - "setup.rs"
Cohesion: 0.12
Nodes (26): ACTIVE_KEY, active_profile(), benchmark(), connection_failures_explain_themselves_and_hide_the_key(), cost_of(), model_test_reports_a_bad_answer_format(), model_test_validates_the_answer_and_records_usage_and_cost(), ModelReport (+18 more)

### Community 34 - "OLX Radar"
Cohesion: 0.07
Nodes (26): 0.1.0, 0.2.0 — Release candidate, 0.2.1 — аудит и исправления, 0.3.0 — массовые действия, темы, язык, вкладки поисков, 0.4.0 — диагностика, AI Setup Center, справка, 0.5.0 — характеристики категорий в поиске (по исследованию OLX.kz), Changelog, Не выпущено (+18 more)

### Community 36 - "store.rs"
Cohesion: 0.22
Nodes (18): Listing, Bot, cosmetic_edit_keeps_history_filter_edit_resets(), deleting_or_resetting_a_search_leaves_no_price_history_behind(), excluded_listings_are_ignored_by_searches_until_restored(), first_run_is_silent_then_new_by_id(), insert_listing(), is_after() (+10 more)

### Community 37 - "i18n.rs"
Cohesion: 0.10
Nodes (13): CURRENT, EN, fill(), lang(), LANGUAGES, PL, set_lang(), tr() (+5 more)

### Community 38 - "bulk.rs"
Cohesion: 0.21
Nodes (12): each(), exclude(), favorites_status_and_exclusion_are_global_and_partial_errors_are_reported(), keys(), parse_key(), Report, rows(), set_favorite() (+4 more)

### Community 39 - "Row"
Cohesion: 0.18
Nodes (16): ai_command(), ai_ready(), extra_command(), handle_callback(), keyboard_for(), not_found(), Out, Document (+8 more)

### Community 41 - "gui.rs"
Cohesion: 0.21
Nodes (5): apply_saved_scale(), CORE, RT, run(), scale_from_setting()

### Community 42 - "test_connection"
Cohesion: 0.28
Nodes (13): http_fail(), kind_fail(), message_of(), net_fail(), ConnReport, failed(), get_json(), last_steps() (+5 more)

### Community 43 - "1. Что найдено"
Cohesion: 0.15
Nodes (12): 1.1 Каталог фильтров — `GET /api/v1/offers/metadata/filters/` [наблюдалось], 1.2 Зависимость от категории [наблюдалось], 1.3 Параметры запроса и как сервер их применяет [наблюдалось], 1.4 Характеристики объявления [наблюдалось], 1.5 Категории [наблюдалось], 1.6 Ограничения API [наблюдалось], 1. Что найдено, 2. Каталог (kz) (+4 more)

### Community 44 - "netinfo.rs"
Cohesion: 0.19
Nodes (5): host_of(), is_local_endpoint(), is_local_host(), is_local_ipv4(), is_local_ipv6()

### Community 45 - "002_multidomain.sql"
Cohesion: 0.13
Nodes (19): bots, idx_ph, listings, price_history, searches, targets, categories, cities (+11 more)

### Community 50 - "compare.rs"
Cohesion: 0.19
Nodes (10): build_request(), builds_a_numbered_bounded_request_without_seller_names(), compare(), COMPARE_SYSTEM, compares_through_an_openai_compatible_server_without_a_score_schema(), DESCRIPTION_CHARS, MAX_LISTINGS, MIN_LISTINGS (+2 more)

### Community 51 - "Search"
Cohesion: 0.43
Nodes (5): format_message(), listing_message(), Pending, row_search(), Search

### Community 53 - "super"
Cohesion: 0.14
Nodes (9): SHORTLIST_MIN, table_from_spec(), Verdict, Doubtful, Good, HighRisk, Interesting, Neutral (+1 more)

### Community 55 - "errors.rs"
Cohesion: 0.39
Nodes (6): connection_failures_are_explained_without_the_url(), http_message(), net_message(), statuses_get_actionable_hints(), telegram_descriptions_are_translated_but_not_lost(), tg_description()

### Community 57 - "long_messages_are_cut_below_the_telegram_limit_without_broken_markup"
Cohesion: 0.53
Nodes (6): ai(), drop_and_comeback_headlines(), long_messages_are_cut_below_the_telegram_limit_without_broken_markup(), new_listing_message_is_complete_and_html_safe(), pend(), search()

### Community 58 - "008_diag_ai.sql"
Cohesion: 0.60
Nodes (4): ai_usage, diag_events, idx_ai_usage_at, idx_diag_last

### Community 60 - "005_ai_queue.sql"
Cohesion: 0.83
Nodes (3): ai_queue, idx_ai_queue_active, idx_ai_queue_status

## Knowledge Gaps
- **40 isolated node(s):** `olx_radar`, `Cached`, `Gone`, `Score`, `Compare` (+35 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 360 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **19 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Store` connect `Store` to `setup.rs`, `Core`, `store.rs`, `bulk.rs`, `analyzer.rs`, `core.rs`, `notify.rs`, `.new`, `export/mod.rs`, `compare.rs`, `xlsx.rs`, `NotifySettings`, `migrate`, `AiSettings`, `ImageSettings`, `images.rs`?**
  _High betweenness centrality (0.154) - this node is a cross-community bridge._
- **What connects `olx_radar`, `Cached`, `Gone` to the rest of the system?**
  _40 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Store` be split into smaller, more focused modules?**
  _Cohesion score 0.10510510510510511 - nodes in this community are weakly interconnected._
- **Why does `Backend` connect `Backend` to `gui.rs`, `.spawn_op`, `.spawn_bulk`, `.spawn_setup`, `.spawn_refs`?**
  _High betweenness centrality (0.082) - this node is a cross-community bridge._
- **Should `listings.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.07624113475177305 - nodes in this community are weakly interconnected._
- **Why does `Core` connect `Core` to `Store`, `bot.rs`, `ListingsModel`, `core.rs`, `analyzer.rs`, `Row`, `olx/mod.rs`, `.new`, `telegram.rs`, `Search`, `attrs.rs`, `main.rs`?**
  _High betweenness centrality (0.079) - this node is a cross-community bridge._
- **Should `ListingsModel` be split into smaller, more focused modules?**
  _Cohesion score 0.053246753246753244 - nodes in this community are weakly interconnected._