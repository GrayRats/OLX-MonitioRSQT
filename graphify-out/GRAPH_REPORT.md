# Graph Report - OLX  (2026-12-25)

## Corpus Check
- cluster-only mode — file stats not available

## Summary
- 832 nodes · 1817 edges · 33 communities (29 shown, 4 thin omitted)
- Extraction: 99% EXTRACTED · 1% INFERRED · 0% AMBIGUOUS · INFERRED: 26 edges (avg confidence: 0.85)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `e5c08625`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Community 0
- Community 1
- Community 2
- Community 3
- Community 4
- Community 5
- Community 6
- Community 7
- Community 8
- Community 9
- Community 10
- Community 11
- Community 12
- Community 13
- Community 14
- Community 15
- Community 16
- Community 17
- Community 18
- Community 19
- Community 20
- Community 21
- Community 22
- Community 23
- Community 24
- Community 25
- Community 26
- Community 27
- Community 28
- Community 30
- Community 31

## God Nodes (most connected - your core abstractions)
1. `Store` - 63 edges
2. `Core` - 52 edges
3. `Backend` - 41 edges
4. `ListingsModel` - 35 edges
5. `Row` - 27 edges
6. `Search` - 17 edges
7. `Telegram` - 15 edges
8. `Engine` - 15 edges
9. `handle()` - 14 edges
10. `cell()` - 14 edges

## Surprising Connections (you probably didn't know these)
- `save_search_rejects_ids_from_another_marketplace()` --calls--> `mk()`  [INFERRED]
  src/core.rs → src/store.rs
- `parse_add()` --calls--> `num()`  [INFERRED]
  src/bot.rs → src/export/csv.rs
- `parse_add()` --calls--> `valid_domain()`  [INFERRED]
  src/bot.rs → src/olx/mod.rs
- `listing_message()` --calls--> `escape_html()`  [INFERRED]
  src/notify.rs → src/telegram.rs
- `openai_sends_schema_and_key_and_returns_content()` --calls--> `header()`  [INFERRED]
  src/ai/provider.rs → src/export/mod.rs

## Import Cycles
- 2-file cycle: `src/olx/mod.rs -> src/olx/refs.rs -> src/olx/mod.rs`
- 2-file cycle: `src/filters.rs -> src/store.rs -> src/filters.rs`

## Communities (33 total, 4 thin omitted)

### Community 0 - "Community 0"
Cohesion: 0.06
Nodes (36): format_message(), apply_client(), build_queries(), CategoryRef, CityRef, client_filters(), combos_dedup_and_cap(), exclude_words_ignore_case_and_diacritics_in_every_market_language() (+28 more)

### Community 1 - "Community 1"
Cohesion: 0.08
Nodes (35): AddSpec, ai_command(), ai_command_shows_stored_analysis_or_queues_one_for_the_asker(), ai_ready(), export_sends_a_scoped_file_and_is_rate_limited(), extra_command(), fav_button_toggles_and_answers(), favorites_roundtrip_and_other_chats_cannot_touch_them() (+27 more)

### Community 2 - "Community 2"
Cohesion: 0.07
Nodes (35): listing_payload(), tail_line(), Ai, ai_tone(), ai_tooltip(), cell(), cells_text_and_tooltips(), COLUMNS (+27 more)

### Community 3 - "Community 3"
Cohesion: 0.06
Nodes (14): card_gets_two_validated_urls_or_none_when_switched_off(), card_json(), Cell, default_columns(), default_desc(), ListingsModel, path_from_url(), sanitize_columns() (+6 more)

### Community 4 - "Community 4"
Cohesion: 0.06
Nodes (6): apply_saved_scale(), Backend, CORE, RT, run(), scale_from_setting()

### Community 5 - "Community 5"
Cohesion: 0.06
Nodes (28): clamps_defaults_and_alias_fields(), clean_list(), extract_json_object(), list_schema(), MAX_ITEM_CHARS, MAX_ITEMS, MAX_SUMMARY_CHARS, NOW (+20 more)

### Community 6 - "Community 6"
Cohesion: 0.07
Nodes (26): ai_followups_go_to_the_searchs_chat_only_for_good_or_risky_finds(), ai_row(), bodies(), calls(), DATA_DIR, disabled_event_types_are_skipped_but_remembered(), due(), Env (+18 more)

### Community 7 - "Community 7"
Cohesion: 0.12
Nodes (18): AiEvent, analyzes_stores_and_derives_verdict_from_score(), Arc<Mock>, bad_answers_store_nothing_and_missing_listing_is_gone(), cache_prevents_repeat_calls_until_content_or_model_changes_or_forced(), disabled_ai_queues_nothing(), Engine, finished_jobs_are_announced_with_their_asker() (+10 more)

### Community 8 - "Community 8"
Cohesion: 0.11
Nodes (25): a_server_that_ignores_offset_cannot_trap_the_client(), domains(), live_all_domains(), live_images(), live_search_filters_and_city(), Loc, MAX_PAGES, Meta (+17 more)

### Community 9 - "Community 9"
Cohesion: 0.10
Nodes (18): state_label(), ai(), ai_report(), buttons_and_callbacks_roundtrip(), clip(), drop_and_comeback_headlines(), keyboard(), listing_message() (+10 more)

### Community 10 - "Community 10"
Cohesion: 0.11
Nodes (16): analysis(), answer_target_is_remembered_and_attached_to_an_existing_job(), backoff_secs(), claim_is_fifo_and_exclusive(), failures_back_off_then_stick(), Job, JOB_COLS, MAX_ATTEMPTS (+8 more)

### Community 11 - "Community 11"
Cohesion: 0.13
Nodes (17): domain_error(), EMBEDDED, embedded_profiles_are_consistent(), FilterSupport, init(), new_domain_without_code_changes_and_second_level_tld(), olx_by_is_unavailable_even_if_a_profile_is_supplied(), PLACEHOLDERS (+9 more)

### Community 12 - "Community 12"
Cohesion: 0.15
Nodes (20): city_suggestions_exact_first_and_deduped(), rank_cities(), valid_domain(), build_tree(), Category, City, clean_path(), FACET_LIMIT (+12 more)

### Community 13 - "Community 13"
Cohesion: 0.17
Nodes (14): a_refused_album_falls_back_to_single_photos_and_total_failure_is_reported(), api_error_does_not_leak_token(), bot_id_from_token(), callback_presses_and_messages_are_parsed(), keyboard_document_and_toast_requests(), Me, photos_go_out_by_url_as_photo_or_album(), retries_after_429_and_ok() (+6 more)

### Community 14 - "Community 14"
Cohesion: 0.17
Nodes (18): an_unusable_url_degrades_to_a_plain_title_instead_of_failing_the_export(), empty_selection_still_produces_a_valid_workbook(), export_to_file(), exports_do_not_drop_rows_the_view_would_truncate(), EXTRA_COLUMNS, files_are_written_to_disk(), fixture(), Format (+10 more)

### Community 15 - "Community 15"
Cohesion: 0.14
Nodes (13): headless_runs_without_a_display_keeps_files_private_and_stops_cleanly(), running(), spawn(), stop(), v01_database_is_migrated_by_the_real_binary_without_data_loss_and_restarts_are_idempotent(), wait_until(), BRANDS, first_literal() (+5 more)

### Community 16 - "Community 16"
Cohesion: 0.21
Nodes (13): build(), chat(), http(), live_openai_compatible(), Ollama, ollama_generate_roundtrip(), openai_errors_are_reported_without_secrets(), openai_falls_back_when_structured_output_is_rejected() (+5 more)

### Community 17 - "Community 17"
Cohesion: 0.19
Nodes (9): calls_the_tool_with_listing_prompt_and_schema(), connected(), McpProvider, req(), result_text(), split_command(), tool_errors_and_empty_results_are_errors(), unconfigured_or_missing_server_is_a_clean_error() (+1 more)

### Community 18 - "Community 18"
Cohesion: 0.18
Nodes (10): clip(), Fmts, head(), MAX_CELL_CHARS, MAX_LINKS, MAX_URL, put_val(), text_len() (+2 more)

### Community 19 - "Community 19"
Cohesion: 0.14
Nodes (10): cost_level_ru(), SHORTLIST_MIN, table_from_spec(), Verdict, Doubtful, Good, HighRisk, Interesting (+2 more)

### Community 20 - "Community 20"
Cohesion: 0.25
Nodes (12): attr(), check_path(), every_embedded_icon_is_valid_unique_and_kebab_case(), every_svg_file_on_disk_is_registered(), get(), Icon, json(), icons! (+4 more)

### Community 21 - "Community 21"
Cohesion: 0.18
Nodes (3): Args, MockServer, methods()

### Community 22 - "Community 22"
Cohesion: 0.25
Nodes (4): AnalysisRequest, build_request(), AiProvider, OpenAiCompatible

### Community 23 - "Community 23"
Cohesion: 0.22
Nodes (5): content_hash(), MAX_DESCRIPTION_CHARS, payload_strips_html_and_hash_ignores_price(), SETTINGS_KEY, SYSTEM_PROMPT

### Community 24 - "Community 24"
Cohesion: 0.38
Nodes (8): cell(), cols(), guard(), num(), only_selected_columns_in_the_given_order(), row(), utf8_bom_quoting_delimiter_and_numbers(), write()

### Community 25 - "Community 25"
Cohesion: 0.33
Nodes (7): text_or_empty(), Val, Date, Empty, Num, Text, value()

### Community 26 - "Community 26"
Cohesion: 0.25
Nodes (8): Mode, All, Filtered, Rated, Selected, WithAi, WithoutAi, mode_label()

### Community 28 - "Community 28"
Cohesion: 0.47
Nodes (3): build_core(), data_dir(), main()

### Community 30 - "Community 30"
Cohesion: 0.50
Nodes (4): all_columns(), header(), label(), resolve_columns()

## Knowledge Gaps
- **29 isolated node(s):** `Document`, `Keyboard`, `Text`, `Toast`, `None` (+24 more)
  These have ≤1 connection - possible missing edges. (Counts symbols only; 198 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **4 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Store` connect `Community 0` to `Community 1`, `Community 5`, `Community 6`, `Community 7`, `Community 9`, `Community 14`, `Community 18`, `Community 23`, `Community 27`?**
  _High betweenness centrality (0.199) - this node is a cross-community bridge._
- **What connects `Document`, `Keyboard`, `Text` to the rest of the system?**
  _29 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Community 0` be split into smaller, more focused modules?**
  _Cohesion score 0.06200411401704378 - nodes in this community are weakly interconnected._
- **Why does `Core` connect `Community 1` to `Community 0`, `Community 3`, `Community 6`, `Community 7`, `Community 8`, `Community 12`, `Community 13`, `Community 28`?**
  _High betweenness centrality (0.144) - this node is a cross-community bridge._
- **Should `Community 1` be split into smaller, more focused modules?**
  _Cohesion score 0.0807909604519774 - nodes in this community are weakly interconnected._
- **Should `Community 2` be split into smaller, more focused modules?**
  _Cohesion score 0.07012987012987013 - nodes in this community are weakly interconnected._
- **Should `Community 3` be split into smaller, more focused modules?**
  _Cohesion score 0.055904961565338925 - nodes in this community are weakly interconnected._