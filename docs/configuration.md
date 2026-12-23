# Configuration

## Where Locus keeps its files

The data folder is chosen once at start; the first match wins:

1. `LOCUS_DATA_DIR`, when set and not empty (useful for isolated test runs). Data goes there and
   updates go to `<LOCUS_DATA_DIR>\updates`; the single exe's sidecar stays in
   `%LOCALAPPDATA%\Locus\sidecar`.
2. **Portable mode**: a folder named `data` next to `locus.exe`. Everything Locus writes goes in
   it: the files below, logs, `audit.log`, downloaded updates (`data\updates`, where a zip update
   is also unpacked until it is installed) and the single exe's unpacked sidecar
   (`data\sidecar`).
3. `%APPDATA%\Locus` (normally `%USERPROFILE%\AppData\Roaming\Locus`) for the files below, and
   `%LOCALAPPDATA%\Locus` for downloaded updates and the single exe's unpacked sidecar.

Which downloads are portable:

- The portable zip ships with the `data` folder (it holds a `README.txt`), so it is portable
  out of the box. Updating it replaces `locus.exe` and `sidecar.exe` only; `data` is left as it
  is.
- The installer and Scoop never have a `data` folder and always use AppData.
- The single exe uses AppData by default. Create an empty `data` folder next to it to make it
  portable. Delete or rename the folder to go back to AppData.

The `data` folder must be writable. If Locus cannot create a file in it (for example, the zip was
unpacked under `C:\Program Files`), it uses AppData for that run and shows a notice naming the
folder, and the log says the same. It falls back rather than refusing to start so you can still
work, and it says so every start so data is never split between two places without you knowing.
Move the folder somewhere writable to use portable mode.

**Passwords** are never written to these files. They are kept in Windows Credential Manager on
the computer where they were saved, in portable mode too, so a portable folder copied to another
computer keeps its connections but asks for their passwords again.

**Moving to a portable copy**: Locus never copies existing data by itself. Quit Locus, copy the
contents of `%APPDATA%\Locus` into the `data` folder, and start the portable copy. Copy the other
way to go back. Passwords already saved on this computer are found again because they are keyed
by connection, not by folder. For the same reason, removing a connection that exists in both copies removes its saved password for both.

| File | Contents |
|---|---|
| `settings.json` | User preferences described below. |
| `keymap.json` | Optional keyboard bindings. |
| `connections.json` | Saved connection metadata; passwords are in Windows Credential Manager. |
| `history.json` | Recent query history, not result rows. |
| `spaces.json` | Spaces, tabs, split layout, and diagram state. |
| `saved-queries.json`, `snippets.json` | Saved SQL and snippets. |
| `colfilters.json` | Saved result-grid filters and column order. |
| `known_hosts` | SSH host keys explicitly trusted by the user. |
| `audit.log` | Production unlocks, blocked writes, and confirmed writes. |
| `locus.log`, `locus.old.log`, `crash.log` | Current log, rotated log, and panic backtraces; see [Logging](logging.md). |
| `update.json` | Last update-check result and dismissed version. |
| `*.bad-<timestamp>.json` | Preserved copies of JSON files that could not be read; Locus will not overwrite a file that failed to load during the current run. |

## `settings.json`

Fields are optional unless noted. Missing values use the effective defaults below. Unknown fields
are ignored, so older settings files remain usable. The `"log"` field uses the same directives as
[`LOCUS_LOG`](logging.md).

| Field | Type | Default | Meaning |
|---|---|---|---|
| `language` | string | OS language (`en`, `zh-TW`, `zh-CN`, or `ja`) | Interface language. |
| `theme` | string | system | `light`, `dark`, or `system`. |
| `row_limit` | integer | `100000` | Row limit for new tabs; `0` means unlimited. |
| `font_size` | number | `14` px | Interface font size, 12 to 16. |
| `ui_font` | string | automatic | Interface font family. |
| `editor_font` | string | automatic | Font family of the SQL editor and of SQL shown elsewhere. |
| `editor_font_size` | number | `font_size` | SQL editor font size, 10 to 32. |
| `editor_ligatures` | boolean | `false` | Draw signs such as `!=` and `<>` as one when the editor font can. |
| `grid_font` | string | the interface font | Font family of query results and Redis key values. |
| `grid_font_size` | number | `font_size` - 1 | Font size of query results and Redis key values, 10 to 24. |
| `max_rows` | integer | `1000000` | Maximum rows retained per query; `0` means unlimited. |
| `page_idle_minutes` | integer | `10` | How long a paused, paged query keeps its server cursor. |
| `reduce_motion` | boolean | `false` | Turns UI transitions off. |
| `new_tab_position` | string | `bottom` | Where a newly opened tab goes in the tab list: `bottom` (after the others) or `top` (before them, below pinned tabs). |
| `no_count` | boolean | `false` | Do not count rows of a paused query in the background. |
| `no_auto_plan` | boolean | `false` | Do not produce a query plan automatically after a `SELECT`. |
| `material` | string | `mica` on Windows 11 22H2, else `blur` | Window material: `opaque`, `mica`, `blur`, or `mica_alt`. One that the system cannot show falls back to the default; opaque while Windows has "Transparency effects" off. |
| `translucency` | number | `0` | Additional transparency: `0`, `0.1`, `0.2`, or `0.3`. Old values are migrated to the nearest choice. |
| `space_tint` | number | `1` | Space-colour strength, clamped to `0` through `2`. |
| `confirm_nonprod_writes` | boolean | `true` | Ask before writes on non-Production connections. |
| `format_uppercase` | boolean | `true` | Upper-case SQL keywords when formatting. |
| `format_indent` | integer | `4` | SQL indentation width; `2` or `4`. |
| `prod_manual_tx` | boolean | `true` | Open Production query tabs in Manual transaction mode. |
| `tx_idle_minutes` | integer | `10` | Warn when a Manual transaction is idle; `0` disables the warning. |
| `grid_stripes` | boolean | `true` | Alternate the tone of odd and even result rows. |
| `update_check` | boolean | `true` | Check GitHub for a new release after start. |
| `update_download` | boolean | `true` | Download a found release in the background for the next restart. |
| `update_beta` | boolean | Stable build: `false`; prerelease build: `true` | Whether release candidates are offered. |
| `param_enabled` | boolean | `true` | Enable query parameter prompts. |
| `param_colon` | boolean | `true` | Treat `:name` as a parameter. |
| `param_at` | boolean | `false` | Treat `@name` as a parameter where it is not native to the engine. |
| `param_dollar` | boolean | `false` | Treat `$name` as a parameter where it is not native to the engine. |
| `param_anon` | boolean | `true` | Treat anonymous `?` as a parameter. |
| `mcp_enabled` | boolean | `false` | Enable the built-in MCP server on `127.0.0.1`. |
| `mcp_port` | integer | `7781` | MCP server port. |
| `git` | object | defaults below | Git panel settings. |
| `log` | object of strings | unset | Per-scope log level overrides; see [Logging](logging.md). |

The optional `git` object has these fields:

| Field | Type | Default | Meaning |
|---|---|---|---|
| `git.path` | string | `git` from `PATH` | Git executable path; empty also uses `PATH`. |
| `git.pull` | string | `ff-only` | Pull strategy: `ff-only`, `rebase`, or `merge`. |
| `git.auto_fetch_minutes` | integer | `0` (off) | Interval between background fetches. |
| `git.secret_scan` | boolean | `true` | Warn before committing text that looks like a credential. |

## Product environment variables

These are declared in `locus_settings::env`; `LOCUS_DATA_DIR`, `LOCUS_LOG`, and `RUST_LOG` are
listed for discoverability but are read by their owning lower-level crates.

| Variable | Type / default | Builds | Meaning |
|---|---|---|---|
| `LOCUS_LANG` | string; unset | All | Overrides the interface language. A present empty string is an explicit value and resolves to English. |
| `LOCUS_THEME` | string; unset | All | Pins theme to `light` or `dark`; empty is unset, and other values follow system appearance. |
| `LOCUS_GLASS` | string; unset | All | `debug` paints the glass surfaces (sidebar, title bar) magenta. |
| `LOCUS_SIDECAR` | path; unset | All | Sidecar executable path, used instead of automatic discovery. A value that is not a file is an error (no fall back). |
| `LOCUS_SYNTAX_LIMIT` | unsigned integer; `1048576` | All | Maximum SQL buffer size parsed for syntax highlighting, in bytes. |
| `LOCUS_KEYLOG` | path; unset | `dev` feature | Appends key events to the specified file. |
| `LOCUS_DEMO_ENV` | string; unset | `dev` feature | Assigns the environment label to the demo's second connection. |
| `LOCUS_UNLOCK_SECS` | unsigned integer; `900` | `dev` feature | Shortens the 15-minute Production unlock; values are capped at 900 seconds and non-positive/invalid values use 900. |
| `LOCUS_MCP_TOKEN` | string; unset | `dev` feature | Supplies a non-persisted MCP token for local development. |
| `BENCH_DSN` | DSN string; unset | `dev` bench scenes | Database connection for UI benchmark scenes; also used by integration tests. |
| `BENCH_TRACE` | presence flag; unset | `dev` bench scenes | Prints stream-run timing. |
| `BENCH_DUMP` | path; unset | `dev` bench scenes | Writes frame-time samples to the path. |
| `BENCH_WARMUP` | unsigned integer; `120` | `dev` bench scenes | Warm-up frame count. |
| `BENCH_FRAMES` | unsigned integer; `900` | `dev` bench scenes | Measured frame count. |
| `SCOOP` | path; unset | All | Optional Scoop root used to detect package-managed installation. |
| `SCOOP_GLOBAL` | path; unset | All | Optional global Scoop root used for the same detection. |
| `GODEBUG` | string; unset | All | Passed through to the sidecar process when set. |
| `LOCUS_DATA_DIR` | path; `<exe>\data` if present, else `%APPDATA%\Locus` | All | Relocates user data, ahead of portable mode; an empty value is unset; read by `locus-paths`. |
| `LOCUS_LOG` | filter string; Locus `info`, dependencies `warn` | All | Log filter; read by `locus-log`. |
| `RUST_LOG` | filter string; fallback only | All | Fallback log filter when `LOCUS_LOG` is unset; read by `locus-log`. |

Environment values are read using the declared helpers; string helpers treat an empty value as
unset. `LOCUS_LANG` and `LOCUS_DEMO_ENV` preserve their explicit-empty behavior. `LOCUS_THEME` and
`LOCUS_DATA_DIR` treat empty values as unset.

## Build-time variables

Build scripts read these directly; they are not runtime settings:

| Variable | Meaning |
|---|---|
| `CI` | Disables the automatic local sidecar build when present. |
| `LOCUS_SIDECAR_BUILD` | Set to `0` to disable the local sidecar build. |
| `OUT_DIR` | Cargo-provided output directory for the embedded sidecar (`embed-sidecar` feature only). |
| `CARGO_PKG_VERSION` | Cargo-provided package version used by the build. |

## Test and demo variables

These are consumed by tests or the standalone `er-demo` binary, not by normal product
configuration. Integration tests generally skip when their server settings are absent.

| Variables | Use |
|---|---|
| `BENCH_DSN` | MariaDB DSN for integration and benchmark tests. |
| `LOCUS_TEST_SLACK` | Multiplier for test timing limits; default `1`. |
| `LOCUS_STUDENT_TSV` | Optional student fixture TSV; otherwise tests generate fixtures. |
| `LOCUS_BIG_SQL` | Optional SQL fixture for the database-core parser timing test. |
| `DGM_SCHEMA` | MySQL schema used by the schema-column test; default `dgm_big`. |
| `PG_TEST_HOST`, `PG_TEST_PORT`, `PG_TEST_USER`, `PG_TEST_DB`, `PG_TEST_TLS`, `PG_TEST_PASSWORD` | PostgreSQL live tests; host/port/user default to `127.0.0.1`/`5434`/`blog`, database tries `blog` then `postgres`, and password uses Windows Credential Manager entry `Locus/test/postgres` unless overridden. |
| `MSSQL_TEST_HOST`, `MSSQL_TEST_PORT`, `MSSQL_TEST_USER`, `MSSQL_TEST_PASSWORD`, `MSSQL_TEST_DATABASE`, `MSSQL_TEST_TLS` | SQL Server live tests; host/user/password required, port defaults to `1433`, and TLS defaults to `require-unverified`. |
| `ORACLE_TEST_HOST`, `ORACLE_TEST_PORT`, `ORACLE_TEST_SERVICE`, `ORACLE_TEST_USER`, `ORACLE_TEST_PASSWORD`, `ORACLE_TEST_TLS`, `ORACLE_TEST_OWNER`, `ORACLE_TEST_WRITE` | Oracle live tests; connection values required, TLS defaults to disabled, owner defaults to the user. `ORACLE_TEST_WRITE=1` allows the tests that create and drop `WB_TEST_*` objects. |
| `REDIS_URL` | Redis test server URL. |
| `SIDECAR_EXE`, `SIDECAR_OLD_EXE` | Sidecar executable overrides for process/protocol tests. |
| `ER_EXPORT_DIR` | Export folder for `er-demo`; defaults to the system temp folder. Files are `er-demo-export.svg` or `er-demo-export.png`. |
| `ER_NO_QUIT` | Any value prevents benchmark scenes from quitting automatically when sampling finishes. |
| `ER_FOCUS`, `ER_SEARCH` | Table name to focus, or text to open in the diagram search, in show mode. |
| `ER_SELECT` | Comma-separated table names to select in show mode. |
| `ER_GROUPS`, `ER_JOIN` | Any value enables group colouring or runs a join-path demo in show mode. |
| `ER_EXPORT` | `svg` or `png` exports the selected diagram in show mode. |
| `ER_THEME` | `dark` selects dark mode; otherwise the demo uses light mode. |
| `ER_ROWS` | Any value shows generated row counts in non-show scenes; show mode always displays them. |
| `ER_EDGE` | `smooth` or `bezier` selects the diagram edge style. |
| `ER_DENSITY` | `keys` or `header` selects diagram label density. |
| `ER_MINIMAP` | `0` disables the minimap. |
| `ER_SCOPE` | `centre` or `list` limits diagram scope; otherwise all tables are shown. |
| `ER_DEPTH` | `2` shows two relationship hops, `all` shows all hops; default is one hop. |
| `BENCH_VIEW` | `zoom` starts a benchmark scene zoomed in; default is fit-to-view. |
| `BENCH_WARMUP`, `BENCH_FRAMES` | Warm-up and measured frame counts for `er-demo` benchmarks; defaults are `120` and `900`. |

## Adding configuration

Add persisted preferences to `Settings` with serde defaults and a doc comment for type, default and behavior.
Declare runtime variables in `locus_settings::env` with their type, default, doc and `dev_only` status; use the typed helper and list them here.
Document build, test, demo, path and logging variables in the table for their owning code.
