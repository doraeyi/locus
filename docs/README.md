# Locus docs

Database client (`locus.exe`): Rust + GPUI Fast UI, in-process MySQL / MariaDB / PostgreSQL /
SQLite / Redis drivers, a Go sidecar for Oracle and SQL Server. This is a map of the source code.

## Repository layout

| Path | What it is |
|---|---|
| `crates/app` | The `locus` binary: GPUI views only, one module per feature (table below). `locales/` (every user-visible string), `assets/` (icon, resource file, `db/` database engine logos), `build.rs` |
| `crates/locus-core` | Everything without GPUI: connection and workspace state, driver dispatch and pool, Production guard / audit, grid filter / copy / export, plan model, palette matching. `cargo test -p locus-core` runs without a window |
| `crates/db-core` | Driver interface (query / stream / cancel / catalog), columnar results, SQL classifier and formatter |
| `crates/db-mysql`, `crates/db-postgres`, `crates/db-sqlite`, `crates/db-sidecar-client` | Drivers: MySQL / MariaDB, PostgreSQL, SQLite (bundled, file path), the Go sidecar client |
| `crates/db-redis` | Redis driver (redis-rs, tokio): raw commands as reply trees, paged SCAN / HSCAN / LRANGE / SSCAN / ZRANGE / XRANGE readers. Not a `db_core::Driver` |
| `crates/er-diagram` | Relationship-diagram view (GPUI) and its model |
| `crates/ui` | `locus-ui`: the UI library (table below), used by `app` and `er-diagram`. Knows nothing about databases; `assets/lucide/` holds the glyphs |
| `crates/paths` | Platform paths for user data, updates, sidecars and SSH known hosts |
| `crates/log` | Shared logging filters, sinks, scopes and timing helpers |
| `crates/settings` | Settings model, product environment variables and data-file helpers |
| `sidecar/` | Go sidecar (`PROTOCOL.md`) |
| `docs/` | This file, `extensions.md`, `ui-inspect.md` (layout tests) |

## crates/app/src

| Module | Files | What it does |
|---|---|---|
| `main.rs` | | Entry point, language choice, tokio runtime (2 workers), window, bench-mode wiring |
| `shell/` | `mod.rs` | `Locus` and `Space` state, construction / restore, root `Render` (title bar, sidebar, main card). Re-exports its imports so feature modules extend `Locus` with `use crate::shell::*;` |
| | `windows.rs` | More than one window: the registry, state shared by all windows (history, saved queries, MCP, updates), New window / Move tab to new window, pop-out viewer windows (one table view or diagram, no sidebar), which window writes `spaces.json` |
| | `layout.rs`, `dnd.rs`, `tabs.rs`, `tab_list.rs` | Split layout and panes, tab drag and drop, tab operations, tab rows |
| | `titlebar.rs`, `header.rs`, `sidebar.rs`, `statusbar.rs`, `rail.rs` | Title bar, card header, sidebar, status bar, right rail |
| | `space_ops.rs`, `space_popover.rs`, `persist.rs` | Spaces (switch / create / delete / rename, popover), `spaces.json` save |
| | `pages.rs`, `welcome.rs`, `files.rs`, `shortcuts.rs` | Page tabs (History / Settings), welcome card, .sql files and the Space folder, keystrokes and actions |
| | `glass.rs` | The window material (Mica / acrylic): what this Windows version can show, and the window frame that acrylic needs on Windows 10 |
| | `style.rs`, `motion.rs`, `theme.rs`, `icons.rs` | Window gradient and shared look helpers, motion of the side areas, the database side of the tokens (engine chips, tab kinds, environment and connection colours) and of the icons (engine logos, object icons, the mark) |
| `panels/` | `mod.rs` | Right-panel registry (`PANELS`): the slot for side panels, see `docs/extensions.md` |
| `saved/` | `mod.rs`, `page.rs`, `ops.rs` | Saved queries and snippets: shared store entity, the Saved tab, saving the editor text, palette `*` entries |
| `palette/` | `mod.rs` | Command palette (`ACTIONS`, scopes, fuzzy match from `locus_core::util::palette_scope`) |
| `connections/` | `form.rs`, `list.rs`, `meta.rs`, `objects.rs`, `objects/`, `tree_hooks.rs`, `ops.rs` | Connection dialog, sidebar connection rows, server version / round trip, database-object tree (loading and refresh in `nodes.rs`, menus, CREATE templates), refresh after DDL, Space connection operations |
| `query/` | `tab.rs`, `editor.rs`, `completion.rs`, `run.rs`, `params.rs`, `export.rs`, `tools.rs`, `status.rs` | Query tab entity, SQL editor with the large-file limit, autocomplete, run / cancel, query parameters, export dialog and jobs, Format / Find / Explain, status bar entity |
| `results/` | `grid.rs`, `ui.rs` | Result grid (sort, copy, staged edits, value viewer), result tabs, filter bar, pager, plan view |
| `diagram/` | `tab.rs`, `ops.rs`, `ui.rs` | Diagram tab state, opening / JOIN insertion / DDL tabs, diagram card header and footer |
| `history/` | `mod.rs`, `page.rs` | Shared history store entity, the History tab |
| `settings/` | `page.rs`, `apply.rs` | The Settings tab, applying saved settings and the language switch |
| `import/` | `mod.rs` | Import wizard dialog (file, columns, options, run) |
| `activity/` | `mod.rs`, `ops.rs` | Server activity page tab: sessions (auto-refresh, kill), variables, status |
| `redis/` | `mod.rs`, `browser.rs`, `key.rs`, `console.rs`, `info.rs`, `ops.rs` | Redis page tabs: key browser, key tab per type, console, server info; Production lock through `Ctx::locked` |
| `routines/` | `mod.rs`, `ops.rs`, `parts.rs`, `mysql_save.rs` | Source tabs of stored code: read source, Compile / Save through the Production gate, compile errors; Spec / Body with their unsaved edits and restore; MySQL DROP + CREATE that puts the original back |
| `structure/` | `mod.rs`, `ui.rs` | Structure tabs: read-only columns, indexes, foreign keys, triggers, checks, DDL of a table |
| `prod/` | `mod.rs` | Production protection UI: unlock state, the gate every SQL-sending path goes through, dialogs, chip and bar |
| `dev/` | `bench.rs` | Bench mode for the local regression harness (`locus.exe <scene> [fixtures-dir]`) |

## crates/ui/src

`app` reaches this crate as `crate::ui`, and `scale`, `bartext`, `theme` and `icons` through `shell` as well.

| File | What it does |
|---|---|
| `theme.rs`, `colors.rs`, `scale.rs` | Design tokens and how they are applied to the kit's theme, the palette with its contrast tests, spacing / size / type scale |
| `icons.rs`, `bartext.rs` | App glyphs and their asset source, labels on one shared baseline |
| `motion.rs` | The transitions everything uses (`progress`, `glide`, `eased`, `appear`); off with "reduce motion" |
| `btn.rs`, `input.rs`, `toggle.rs`, `seg.rs` | Buttons, text fields and text areas (`field`, `search`, `bare`, `area`), checkbox / radio / switch (drawn on `gpui_kit::base`), segmented control |
| `toast.rs`, `tooltip.rs`, `spinner.rs`, `kbd.rs` | Toasts, menu-aware tooltips, spinner, keyboard hint |
| `menu/` | `popup_menu.rs`, `menu_item.rs`, `context_menu.rs`, `dropdown_menu.rs`: popup / right-click / dropdown menus adapted from gpui-component (Apache-2.0); `rows.rs`: the row helpers every menu builds its rows with |

The `test-support` feature keeps what `app`'s UI tests read (painted buttons, label nudges).

## crates/locus-core/src

| File | What it does |
|---|---|
| `connection/store.rs`, `connection/creds.rs` | `connections.json` (no password), Windows Credential Manager |
| `workspace/spaces.rs`, `workspace/history.rs`, `workspace/saved.rs` | `spaces.json`, history entries and `history.json`, saved queries and snippets |
| `redis/redis.rs` | Redis config from a saved connection, command classification (read / write / dangerous), console line splitter, key namespace tree, reply and value formatting, tab specs |
| `connection/driver.rs`, `connection/pool.rs` | Driver dispatch per connection kind, shared lazy connections |
| `connection/guard.rs`, `connection/audit.rs` | Production guard decisions, `audit.log` |
| `query/apply.rs` | Apply staged grid edits in one transaction |
| `data_io/import/` | Import wizard logic: streamed CSV / sheet reading, encoding sniffing, conversion, type inference, per-engine INSERT / CREATE SQL, the batched run |
| `grid/rowfilter.rs`, `util/copyfmt.rs`, `data_io/export*.rs`, `util/fmt.rs` | Result filter language, copy formats, export writers (CSV / TSV / JSON / JSON Lines / xlsx / SQL / Markdown / HTML), server streaming export, number / duration formatting |
| `grid/selstats.rs`, `grid/fknav.rs` | Selection statistics (exact decimals), foreign-key lookup SQL |
| `query/plan.rs` | EXPLAIN plan model per engine |
| `connection/activity.rs` | Server activity: SQL per engine, session rows, filter / sort, kill statements |
| `query/params.rs`, `workspace/saved.rs`, `query/joinsug.rs` | Query placeholders and binding, saved-query / snippet files, FK JOIN suggestions |
| `util/palette_scope.rs`, `query/sqlrefs.rs`, `query/status.rs` | Palette scopes and fuzzy match, table references of a statement, run phase and error titles |

Settings, environment-variable declarations and shared data-file helpers live in
`crates/settings`; platform data paths live in `crates/paths`, and logging in `crates/log`.
