# Progrés — GUI/UX, localització i accions massives (WCP)

Desament de `9f5936e`. Aquest commit guarda una sessió de treball en curs
(arbre verificat amb `cargo check`, els nous mòduls encara **no** units a
`lib.rs` per no trencar la build).

## Fet i funcionant

- `migrations/007_status_hidden.sql` — columnes `listings.status`
  (`none|watch|passed|sold`) i `listings.hidden` (soft-delete).
- `src/i18n.rs` — infraestructura de localització en Rust: 4 idiomes
  (`ru` per defecte, `en`, `uk`, `pl`), commutació en temps d'execució
  (`set_lang`/`lang`), `t()`/`t_fmt()` amb fallback net a l'entrada buida → rus.
  **ru/en plens; uk/pl buits a propòsit** (vegeu nota de revisió més avall).
- `src/bulk.rs` — accions massives: `Report` (fets/falls + resum localitzat),
  `split_keys`, `set_favorite`, `set_status`, `delete` (soft), `message_for`
  (missatge Telegram compacte per anunci).

## En curs (pendent per completar)

1. **store.rs**: afegir `007` a la llista de migracions; camps `status`/`hidden`
   a `Row`; mètodes `set_status`, `set_hidden`, `listing_row(domain, id)`.
2. **listings.rs**: `Row.status`/`hidden`, `hidden=0` al filtr per defecte,
   `state_label`/veredicte via `i18n::t`, columna `status` a la taula.
3. **verdict.rs**: `Verdict::label()` via i18n. ⚠️ Les etiquetes actuals de
   `label_ru` estan barrejades castellà-rús (`"Очень выгодное"`,
   `"interesante"`) — defecte preexistent del codi commitejat; substituir.
4. **gui_table.rs**: columna de selecció múltiple (clau `sel` per fila),
   slots bulk (`toggle_select`, `select_all`, `bulk_*`), `open_search(id)`.
5. **gui.rs**: slot `set_language` (desa `ui.lang`), missatges via `i18n`,
   enviament Telegram massiu (task a `crate::gui::rt()`).
6. **lib.rs**: `pub mod bulk; pub mod i18n;` (quan store tingui els mètodes).
7. **Main.qml** (la part grossa):
   - 4 temes (Gruvbox Light/Sepia, Discord Dark, White-Blue-Green, OLED) +
     selector a Settings, paletes via `Palette.*` associades.
   - Pestanyes per cerca (model `ListingsModel` per pestaña, sentinel `id=0`),
     obrir/ tancar/ comutar, persistència `ui.tabs`.
   - Barra d'accions massives: exportar selecció, favorite/no-favorite,
     estat, eliminar (soft), copiar/enllaçar, AI, Telegram.
   - Selector d'idioma (RU/EN/UK/POL) a Settings, `T()` + diccionari QML
     (~230 claus), substitució `qsTr(` → `T(`.
8. **Docs**: README (temes, idioma, pestanyes, bulk) + CHANGELOG 0.3.0.

## Notes

- **uk/pl**: les cel·les de traducció uc/pl queden bues (fallback a rus) perquè
  la generació d'aquesta sessió no era prou fiable per a uc/pl. El diccionari
  està estructurat per omplir-los fàcilment (`MESSAGES` a `i18n.rs` + `tr4` a
  `Main.qml`). Cal una passada de revisió nativa.
- La build passa perquè `bulk`/`i18n` encara no estan declarats a `lib.rs`.