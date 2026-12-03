# Changelog
## 0.6.1 (2026-12-03)

### Fixes

- Excel import uses calamine 0.39.0, which fixes crashes and runaway memory use on crafted .xls, .xlsb and .ods files (RUSTSEC-2026-0628).
- The portable zip now keeps everything next to the program: it ships a `data` folder beside `locus.exe`, and while that folder exists Locus writes settings, connections, history, logs, the audit log and downloaded updates there instead of AppData (`LOCUS_DATA_DIR` still comes first). Create a `data` folder next to the single exe to make it portable too; the installer and Scoop are unchanged. Updating a portable copy leaves `data` untouched. If `data` cannot be written to, Locus uses AppData for that run and says so. Saved passwords stay in Windows Credential Manager on this computer and do not travel with the folder. Existing AppData data is not copied automatically; see docs/configuration.md.

## 0.6.0 (2026-12-03)

### Features

- Three Windows downloads: the installer and a new portable zip ship `sidecar.exe` next to `locus.exe` instead of embedding it, so nothing is unpacked at run time (an exe that unpacks and starts another one trips some antivirus tools); the single-file `locus-<version>-windows-x64.exe` still embeds it. "Restart and update" keeps each copy the kind it is: an installed copy runs the new setup, a zip copy replaces `locus.exe` and `sidecar.exe` from the new signed zip (all or nothing), and the single exe replaces itself. `LOCUS_SIDECAR` set to something that is not a file is now an error instead of being skipped.

### Fixes

- UI polish: the relationship diagram header no longer overlaps its title and groups its tools (scope | zoom | layout and view | export), dropping labels to icons when the window is narrow. The SQL editor's connection and database are full-size dropdowns, and the tab title leaves no empty slot when it shrinks away. The sidebar's `+` opens the new-connection form directly (right-click it to add a saved connection). Labels in the editor and diagram headers, the mode chip, the transaction controls and segmented controls now sit on one shared baseline, so CJK and Latin text no longer drift up to 2 px apart, and every control in those bars is 28 px high. Segmented controls that fill a row (the unlock duration, the connection environment, MCP access, the Git panel switch) split it into equal segments. In the Production unlock dialog the reason is optional and the connection name can be copied with one click.

## 0.5.0 (2026-12-02)

### Features

- Git panel: the folder bound to a Space is its work tree. The right rail has a Git panel (Ctrl+Shift+G) with the branch switcher (list, create, switch), ahead / behind, Fetch, Pull, Push (cancellable, git's own messages shown), staged and unstaged changes with stage, unstage and confirmed discard, a commit box (Ctrl+Enter, amend, "commit all" when nothing is staged, hooks respected) and paged history with per-file history. A click opens a read-only diff tab (unified or side by side, SQL colours). Tabs of changed files show M / A / U / C, the status bar shows `branch · N changes`, and committing warns about passwords in connection URLs, `password=` lines, private keys and `.env` files. It runs your installed git, so your credentials and hooks apply; Settings › Git sets the executable, pull mode, auto-fetch and the credential scan.
- Built-in MCP server (Settings › MCP, off by default): Claude Code, Cursor and other MCP clients can list connections, read schemas, explain and run SQL over `http://127.0.0.1:7781/mcp` with a bearer token. Each connection has MCP access Off / Read-only / Read-write (Production defaults to read-only); a Production write asks in Locus first, MCP runs show in the status bar and in History with an MCP badge, and every statement is audited.

### Fixes

- The relationship diagram of a table opens on large schemas (Oracle EBS has thousands of tables): the columns of the whole schema are read in a few statements instead of one request per table, the result is kept for the session (the Reload button and the Schema panel's refresh clear it), only the tables around the chosen one are drawn, and a load that does not finish within a minute stops with a message instead of an endless spinner.
- `locus.log` records connections, SSH tunnels, queries, transactions, MCP requests, Git commands and updates, so it is worth attaching to a bug report. It never holds query data, parameter values or passwords, and a script logs one line per run. Set the level per area with `LOCUS_LOG` or `"log"` in `settings.json`.
- Fix Oracle autocomplete on large schemas such as E-Business Suite `APPS`: `apps.` and `fnd_user.` now work in lower case (unquoted names fold to upper case, PostgreSQL's to lower case), synonyms are suggested and their columns resolved through `ALL_SYNONYMS`, and names are fetched by the typed prefix instead of a capped, sorted list that cut off at "M". A failed catalog read is no longer remembered, so the next keystroke asks again.
- SQL Server: a comment after a `[bracketed]` name no longer breaks the row count or the column view. An empty `LOCUS_THEME` no longer overrides the theme picked in Settings or pinned to a Space.

## 0.4.0 (2026-12-01)

### Features

- SQL Server: a new switch on the TLS page accepts server certificates with a negative serial number (off by default). Test connection now reads the version with `SELECT @@VERSION` instead of `SELECT VERSION()`, which SQL Server rejected. (#70)
- Schema panel: click a table or view to select it (Up / Down move the selection) and press F2, or use "Rename…" in its right-click menu or the palette, to rename it in place. Enter renames, Esc cancels. The statement is built per engine (MySQL / MariaDB RENAME TABLE, PostgreSQL ALTER TABLE / ALTER VIEW, Oracle and SQLite ALTER TABLE, SQL Server sp_rename; views where the engine can do it in one statement) and goes through the Production guard and the audit log. A database error is shown in a toast and the field keeps what you typed; open Structure tabs follow the new name.

### Fixes

#### Fix RUSTSEC-2026-0620 by updating curve25519-dalek to 5.1.0

Updates the transitive `curve25519-dalek` dependency from 5.0.0 to 5.1.0 to clear the cargo-deny advisory for the AVX-512 scalar multiplication bug.

## 0.3.2 (2026-11-28)

### Fixes

- Redis panel: hash, list, sorted-set and set cells can be edited in place (double-click or F2, Enter saves, Esc cancels; a hash field name, a zset score or member too, renames run in one MULTI). The string editor has Save and Revert buttons, a "Modified" marker and Ctrl+S, and keeps the TTL. The key list can be resized by dragging its edge (the width is remembered), long key names show in full in a tooltip, and the slow log lists the newest entry first.

## 0.3.1 (2026-11-27)

### Fixes

#### Relationship diagram: long column names no longer overlap their type

When a column's name and type do not both fit the card, the name is cut with an ellipsis (never below half the row) and then the type, instead of painting over each other. The SVG and PNG export does the same.

## 0.3.0 (2026-11-27)

### Features

- Relationship diagrams show a detail panel for the selected table (columns, keys, defaults, indexes, row count; open data, structure, `SELECT *` into the editor, copy name). The JOIN path button finds the shortest chain of foreign keys between the Shift+clicked tables and inserts the `SELECT … JOIN …`, with a chooser when several are as short. Columns like `customer_id` that match a table but have no foreign key are drawn as dashed "inferred" relations (can be turned off), foreign keys without an index get a warning and a footer count, card headers can be tinted by schema or name prefix with a legend, and the Export menu saves the diagram (or the selection) as PNG or SVG in the current theme.
- Relationship diagrams draw foreign keys as curved lines with crow's-foot ends (optional, mandatory, one-to-one). Lines are curved by default; the header View menu switches between curved and smooth (rounded orthogonal) lines per diagram, next to the card detail; lines entering the same table get their own vertical. Hovering a table highlights its relations and neighbours and dims the rest; hovering a line highlights its key columns and shows `orders.customer_id → customers.id` with the constraint name. A minimap (bottom right, can be turned off) pans the view, Ctrl+F finds a table and flies to it, cards can show all columns, keys only or headers only (also per card with the chevron), and Auto arrange produces fewer crossings.
- Parameters follow DBeaver: Settings › Queries has switches for `:name`, `@name`, `$name` and `?` (and a master switch); on MySQL, SQL Server, PostgreSQL and Oracle an `@name` that the script itself sets, an operator or a SQL*Plus `@file` is left alone. New client-side variables: `@set name = value`, `@unset`, `@echo` and `${name}` text substitution (the Production guard and audit see the substituted statement), an undefined `${name}` asks in the Run dialog, "Show variables" in the palette lists, edits and deletes them, and `${` completes variable names. See docs/parameters.md.

### Fixes

- Space menu shows each Space's own icon (in its colour) with the check mark in a fixed column on the right; snippets now have tab stops: after accepting one the first stop is selected, Tab / Shift+Tab move between stops, `$0` is the last caret position and Esc leaves snippet mode.

## 0.2.1 (2026-11-26)

### Fixes

- Result grid: cell text is vertically centred in its row, and the in-place cell editor fills exactly the cell and keeps the text where it was (no jump when editing starts).
- The Space icon chooser has bigger icons (18 px in 36 px cells, 17 icons) with a clear selection ring and a name tooltip. The schema tree uses icons that match what each node is: server, schema, table, view, index, sequence, function, procedure, trigger, type and extension.

#### Query header and table structure layout

The query header keeps the connection and database readable in a narrow window: the tab title gives way first, the unsaved marker is a dot with a tooltip, and the header text is larger. The table structure tables now line up with the section tabs above them and sit in a framed box.

#### PostgreSQL procedure and function source

Opening the source or parameters of a PostgreSQL procedure or function whose arguments have names or modes (`IN p_id integer`) no longer fails with `syntax error at or near "IN"`.

## 0.2.0 (2026-11-25)

### Features

- Releases now include an installer, `locus-<version>-windows-x64-setup.exe`: per-user install with a Start menu entry and an uninstaller, next to the portable exe.
- Result tabs of a multi-statement run are named after the table a SELECT reads (schema dropped, duplicates numbered, full statement in the tooltip). The result grid gets an off-white body in the light theme and optional subtle zebra striping (Settings → Appearance).
- Redesigned Space colour picker: one to three colours on a soft hue / saturation pad (two or three tint the window as a gradient), nine preset swatches, an intensity slider, and a per-Space light / dark / follow-the-app choice. Spaces saved before keep their colour.
- SQL Server connections, through the built-in sidecar on Microsoft's go-mssqldb: scripts with `GO` batches, streamed result sets, bound parameters, transactions, and a schema browser with tables, views, columns, primary and foreign keys. Cancel and timeout stop only the running statement on the server and keep the connection and an open transaction; when the server ends the transaction itself (`XACT_ABORT ON`, deadlock) the tab says so. Object kinds, DDL, routines, the structure editor and the activity view are not there yet for SQL Server.
- Settings › About has a "Receive test versions (beta)" switch: on, release candidates are offered as well; off, only stable releases. It is on by default in a test version and off in a stable one. On/off settings are now switches, and the About entry in Settings has a new icon.
- Locus now checks GitHub for a new release about once a day and shows it in the status bar; Settings › About has the details, a "Check now" button and an off switch.
- Locus can update itself: a new version is downloaded in the background, its minisign signature checked, and installed when you pick "Restart and update" (installer copies run the new setup silently, portable copies swap the exe). Scoop copies are still updated with `scoop update`.

### Fixes

- SQL editor autocomplete: Tab accepts the highlighted suggestion (Tab still indents when no popup is open), and accepting replaces the word being typed (including the rest of the identifier and the quotes of a quoted name) instead of inserting the whole item after it.
- Release downloads now come with minisign signatures (`*.minisig`); the public key is `minisign.pub` in the repository.
- The Oracle helper (sidecar) now reports its protocol and build first; Locus refuses one from another build before it connects, and skips an outdated `sidecar.exe` next to `locus.exe` in favour of the built-in copy.
- Clicks and drags on the Space popover no longer reach what is under it (the sidebar edge, tabs).
- The "+n" result overflow button now matches the tab height and size, and its menu uses the normal row size with the row count right-aligned.

## 0.1.2 (2026-11-24)

### Fixes

- completion after JOIN, single kill confirm, Structure tab section, cancelled import cleanup (#31)
- Completion now opens right after the space that follows `JOIN`, `FROM`, `UPDATE`, `INTO` or `ON`, listing tables (or columns after `ON`) before keywords. (#11)
- Cancelling an import into a new table now drops the table it created when it is still empty. (#14)
- Killing a query from the activity page on a Production connection asks for confirmation once instead of twice. (#12)
- Reopening a Structure tab returns to the section last used for that table. (#13)

## 0.1.1 (2026-11-23)

### Fixes

- Fix the `dev` feature build

#### Column header filter and order menu

Each result column header has a dropdown with Order by ASC / DESC, filters from the selected cell, a typed value or the clipboard (=, <>, >, <, LIKE, ILIKE), IS NULL / IS NOT NULL, and a raw WHERE clause. Filters re-run the query on the server, show as removable chips above the grid, and can be saved per query.
