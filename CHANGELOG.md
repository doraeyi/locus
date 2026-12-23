# Changelog
## 0.8.0-rc.4 (2026-12-23)

### Features

- Settings > About is redesigned: the logo, version with an "up to date" or "update available" badge and the licence sit on top, a support row has a "Star on GitHub" button plus links to the repository and to report an issue, and the release notes of the newest GitHub release are shown in a scrolling card, even offline once they have been loaded once.
- Unify every button across Locus to one design system: four variants (Primary, Secondary, Ghost, Danger), two heights (28 px default and 24 px compact, square for icon-only buttons) and a single 6 px corner radius shared with inputs, selects and segmented controls. Destructive actions now reserve red fill for the confirming button inside dialogs, labels and icons are centred consistently across bars and rows, loading spinners keep button width stable, and the UI layout tests verify button geometry automatically.
- Text is a step larger, and Settings > Fonts sets the font and size of the SQL editor, the result table and the interface separately. All interface text now follows the size; before, most of it stayed the same. `!=` and `<>` are no longer drawn as one sign unless Ligatures is on. Result columns are wide enough for Chinese, Japanese and Korean text, and short column names are no longer cut.
- The sidebar and title bar are frosted glass: what is behind the window shows through, blurred. Settings > Appearance chooses the material (Mica on Windows 11, acrylic on Windows 10, or opaque) and how see-through it is. It follows "Transparency effects" in the Windows settings.
- Edit the results of a JOIN query: each column is saved to its own table by that table's primary key (columns without their table's key, and expressions, stay read-only and show a lock), and every column of a joined result gets a link button that opens its table at that row
- Fix the known issues left from the SQL Server and schema panel work. SQL Server: the Structure tab can change defaults and comments (and the type of a column that has a default), renames keep every character of the new name, `GO n` runs its batch n times, and Messages shows what `PRINT` printed and lists statements without a row count. Oracle: `ALTER … COMPILE` lists the compile errors. Reloading a source tab and switching a tab's connection ask before dropping your edits, and switching clears the old connection's result. The schema tree updates after a change in the Structure tab, "View DDL" reuses its tab, Redis no longer offers a diagram, the editor's line numbers no longer show text scrolled beneath them, and the status bar drops items instead of overlapping in a narrow window. Editing a cell no longer crashes a development build, which ran out of stack.
- Fix limits left from showing printed output. Oracle: a query, INSERT, UPDATE or DELETE run with parameters shows its `DBMS_OUTPUT` too. SQL Server: Messages and result tabs name the statement that gave each result, also when statements before it (`SET`, `PRINT`, DDL) give none, and an error names its own statement. When the script alone does not tell (`EXEC`, `IF`), the whole batch is named. A run that prints more than 1,000 lines gets a "Copy all output" button (up to 100,000 lines). `DECLARE … END;` blocks end at their own `END;`, so what follows no longer needs a `/` line, and PostgreSQL's `DECLARE … CURSOR` is a statement of its own. MCP: `run_sql` returns what the server printed. Result tabs and the Messages tab show their name only; the row count next to "Result 1" looked like a second number and is now in the tooltip.
- Oracle connections can set a program name. Some Oracle servers have a logon trigger that only admits named client programs (TOAD, SQL\*Plus, SQLNav) and reject everyone else with ORA-20100. The Oracle connection form now has an optional "Program name" field; what you type is reported to the server as `v$session.program`, so such a trigger lets the connection in. Empty keeps the default.
- Messages now also shows what PostgreSQL says with `RAISE NOTICE` (and warnings, with their detail and hint, while the statement is still running) and what Oracle prints with `DBMS_OUTPUT`, under the statement that printed it, also when that statement fails afterwards. An anonymous block (`BEGIN … END;`) is now one statement in the editor, so Oracle scripts with blocks and `/` lines run instead of failing with a syntax error. PostgreSQL: stopping a query can no longer hit the statement after it, such as a ROLLBACK.
- SQL Server: the schema panel now lists indexes, sequences, procedures, functions, triggers, types and synonyms next to tables and views, plus users, roles and server information. Procedures, functions and triggers open in a source tab and are saved back with ALTER, "New …" gives a template, and "View DDL" writes the CREATE statement of tables, views, sequences, types and synonyms. The Structure tab shows columns, indexes, foreign keys, checks and triggers, and can drop a column that has a default. Errors say which line and procedure they come from, and a line holding only `GO` separates statements in the editor.
- Structure tab: an Add column button opens a dialog (name, a type picker with each engine's common types plus PostgreSQL enums and domains, default, allow NULL, a multi-line comment on MySQL / PostgreSQL / Oracle, and position with a column list on MySQL) with a live preview of the ALTER TABLE statement, which runs through the Production gate and reloads the tab. The outdated "Read-only structure" label is gone from the status bar.
- The tab list has a button next to its title that switches where new tabs go (bottom or top). The tab filter is now a search, as that is what it does: a magnifier, Enter opens the first match, Esc closes it. The sidebar, right panel, connection list, tab search, menus, toasts and tab switches move or fade instead of jumping; Settings > General > Animations turns that off.

#### Structure tab: the Columns list is now editable. Rename columns, change type, NULL, default and comment in place, add a row, mark a column for deletion (with undo) and, on MySQL, move columns up or down. Pending changes are highlighted and applied together after a full SQL preview with warnings for data-losing changes; PostgreSQL, SQL Server and SQLite apply them in one transaction. Edits an engine cannot do (for example changing a column type on SQLite) are disabled with the reason, and closing or refreshing the tab asks before discarding unapplied changes. The Add column dialog is replaced by the "+ Add column" row.

The PostgreSQL type picker now groups common, extension and database types with source tags and displays short PostgreSQL type names.

### Fixes

- The confirming button of the delete-connection dialog no longer sticks out of the dialog in English.
- Result grid: picking a whole row now clears the active-cell frame, the last column is no longer covered by the vertical scrollbar when scrolled fully right, opening a multi-line value and leaving it no longer marks the cell modified (multi-line values are edited in a multi-line editor that keeps line breaks), and cells with a line break get a small icon (or Shift+Enter) that opens a popup with the whole value, with Copy and Edit.
- Result grid: dragging the horizontal scrollbar to its end now reaches the end of the last column, which used to stay partly hidden under the right panel
- Fix PostgreSQL connections that answered every query with "current transaction is aborted". A script with its own `BEGIN` that failed before its `COMMIT` left the broken transaction on a shared connection, which every tab and the schema panel then used. Such a script now runs on a connection of the tab and is rolled back when it fails on PostgreSQL. A script that leaves its transaction open turns the tab to Manual, with Commit and Rollback in the bar, until the transaction ends; this also makes `BEGIN`, changes and `COMMIT` run one at a time work on every engine. PostgreSQL: a SELECT that is cancelled or left at its first page no longer aborts the transaction it runs in, where Commit then discarded the changes without an error.
- PostgreSQL: triggers are listed as `trigger ON table`, so of two triggers with the same name each one opens and saves its own table's trigger instead of the first one's. Oracle: running a CREATE PACKAGE, PROCEDURE, FUNCTION, TRIGGER or TYPE that does not compile now shows its errors with line and column instead of plain success (in the editor, in scripts and over MCP), a script of several units separated by `/` lines runs unit by unit, and compiling a unit again and again no longer adds blanks in front of its name. MySQL 8: the server information loads again (it failed with "Unknown table 'GLOBAL_VARIABLES'"). MySQL and MariaDB: a script with `END$$` (the delimiter right after a word) now ends the statement there; it was sent together with the DELIMITER line and failed.
- Schema panel: refreshing keeps the rows on screen and no longer leaves "Server info" and "Users and roles" loading forever, and the tree updates by itself after CREATE, ALTER, DROP or RENAME in a query tab. "View DDL" works from a view's right-click menu on PostgreSQL and Oracle. Functions, packages, triggers, types and indexes can be selected with the mouse and keyboard and have a right-click menu (edit source, view DDL, copy name); folders have Refresh and, for stored code, "New …" with a template. Searching for a schema or connection name lets you browse what is below it. Long names and statuses stay readable, with the row's buttons always in reach.
- Clicking a connection in the sidebar no longer relabels a Redis, server activity, structure, diagram, routine or table tab with that connection while its content stays the same. Such a tab keeps its connection, and a query tab of the clicked connection comes to the front (a new one when none is open). Clicking a Redis connection opens its key browser instead of attaching it to the query tab, where Run ended in an internal error.
- Source tabs no longer lose code. When MySQL rejects an edited procedure, function, trigger or event, the original is created again and the message says so; if that is not possible, the original opens in its own tab, and nothing is dropped when the original cannot be read or created again. After a restart a package tab shows the part it was closed with, keeps unsaved edits of both the specification and the body, and reads the rest from the server once its connection is open. Compiling one part no longer marks unsaved edits of the other part as saved. The VALID / INVALID badge is readable, and MySQL routines created with ANSI_QUOTES are saved to their own schema.
- Centre the Space dots in the sidebar footer, and give the Space popover a quieter, tighter Delete button
- SQLite: a Structure tab opened from a query result no longer fails with `unknown database ""`; a table without a schema is read from `main`.
- SQL Server: applying edits made in the result grid and importing a file work again (both failed with "Incorrect syntax near the keyword 'TRANSACTION'"). A new row with no cell filled in is now inserted with its default values on PostgreSQL, SQL Server, SQLite and Oracle instead of failing with a syntax error. When a value SQL Server cannot convert ends the whole transaction, the tab now says so instead of showing it as still open.
- The tab rename field in the sidebar is now 24 px high with the 6 px radius and the tab title font size, vertically centred in its tab and as wide as the title, instead of a tiny box.
- Checkboxes, radio buttons and switches have a new, consistent look in both themes, with clearer hover, keyboard-focus and disabled states. Clicking the label still toggles them.
- Text fields now look the same everywhere: 28 px high (24 px inside table rows and tabs) with the same side padding, fill, 1 px border and 6 px radius, and multi-line boxes share that frame.

## 0.8.0-rc.3 (2026-12-23)

### Features

- Settings > About is redesigned: the logo, version with an "up to date" or "update available" badge and the licence sit on top, a support row has a "Star on GitHub" button plus links to the repository and to report an issue, and the release notes of the newest GitHub release are shown in a scrolling card, even offline once they have been loaded once.
- Unify every button across Locus to one design system: four variants (Primary, Secondary, Ghost, Danger), two heights (28 px default and 24 px compact, square for icon-only buttons) and a single 6 px corner radius shared with inputs, selects and segmented controls. Destructive actions now reserve red fill for the confirming button inside dialogs, labels and icons are centred consistently across bars and rows, loading spinners keep button width stable, and the UI layout tests verify button geometry automatically.
- Edit the results of a JOIN query: each column is saved to its own table by that table's primary key (columns without their table's key, and expressions, stay read-only and show a lock), and every column of a joined result gets a link button that opens its table at that row
- Fix the known issues left from the SQL Server and schema panel work. SQL Server: the Structure tab can change defaults and comments (and the type of a column that has a default), renames keep every character of the new name, `GO n` runs its batch n times, and Messages shows what `PRINT` printed and lists statements without a row count. Oracle: `ALTER … COMPILE` lists the compile errors. Reloading a source tab and switching a tab's connection ask before dropping your edits, and switching clears the old connection's result. The schema tree updates after a change in the Structure tab, "View DDL" reuses its tab, Redis no longer offers a diagram, the editor's line numbers no longer show text scrolled beneath them, and the status bar drops items instead of overlapping in a narrow window. Editing a cell no longer crashes a development build, which ran out of stack.
- Fix limits left from showing printed output. Oracle: a query, INSERT, UPDATE or DELETE run with parameters shows its `DBMS_OUTPUT` too. SQL Server: Messages and result tabs name the statement that gave each result, also when statements before it (`SET`, `PRINT`, DDL) give none, and an error names its own statement. When the script alone does not tell (`EXEC`, `IF`), the whole batch is named. A run that prints more than 1,000 lines gets a "Copy all output" button (up to 100,000 lines). `DECLARE … END;` blocks end at their own `END;`, so what follows no longer needs a `/` line, and PostgreSQL's `DECLARE … CURSOR` is a statement of its own. MCP: `run_sql` returns what the server printed. Result tabs and the Messages tab show their name only; the row count next to "Result 1" looked like a second number and is now in the tooltip.
- Messages now also shows what PostgreSQL says with `RAISE NOTICE` (and warnings, with their detail and hint, while the statement is still running) and what Oracle prints with `DBMS_OUTPUT`, under the statement that printed it, also when that statement fails afterwards. An anonymous block (`BEGIN … END;`) is now one statement in the editor, so Oracle scripts with blocks and `/` lines run instead of failing with a syntax error. PostgreSQL: stopping a query can no longer hit the statement after it, such as a ROLLBACK.
- SQL Server: the schema panel now lists indexes, sequences, procedures, functions, triggers, types and synonyms next to tables and views, plus users, roles and server information. Procedures, functions and triggers open in a source tab and are saved back with ALTER, "New …" gives a template, and "View DDL" writes the CREATE statement of tables, views, sequences, types and synonyms. The Structure tab shows columns, indexes, foreign keys, checks and triggers, and can drop a column that has a default. Errors say which line and procedure they come from, and a line holding only `GO` separates statements in the editor.
- Structure tab: an Add column button opens a dialog (name, a type picker with each engine's common types plus PostgreSQL enums and domains, default, allow NULL, a multi-line comment on MySQL / PostgreSQL / Oracle, and position with a column list on MySQL) with a live preview of the ALTER TABLE statement, which runs through the Production gate and reloads the tab. The outdated "Read-only structure" label is gone from the status bar.

#### Structure tab: the Columns list is now editable. Rename columns, change type, NULL, default and comment in place, add a row, mark a column for deletion (with undo) and, on MySQL, move columns up or down. Pending changes are highlighted and applied together after a full SQL preview with warnings for data-losing changes; PostgreSQL, SQL Server and SQLite apply them in one transaction. Edits an engine cannot do (for example changing a column type on SQLite) are disabled with the reason, and closing or refreshing the tab asks before discarding unapplied changes. The Add column dialog is replaced by the "+ Add column" row.

The PostgreSQL type picker now groups common, extension and database types with source tags and displays short PostgreSQL type names.

### Fixes

- Result grid: picking a whole row now clears the active-cell frame, the last column is no longer covered by the vertical scrollbar when scrolled fully right, opening a multi-line value and leaving it no longer marks the cell modified (multi-line values are edited in a multi-line editor that keeps line breaks), and cells with a line break get a small icon (or Shift+Enter) that opens a popup with the whole value, with Copy and Edit.
- Result grid: dragging the horizontal scrollbar to its end now reaches the end of the last column, which used to stay partly hidden under the right panel
- PostgreSQL: triggers are listed as `trigger ON table`, so of two triggers with the same name each one opens and saves its own table's trigger instead of the first one's. Oracle: running a CREATE PACKAGE, PROCEDURE, FUNCTION, TRIGGER or TYPE that does not compile now shows its errors with line and column instead of plain success (in the editor, in scripts and over MCP), a script of several units separated by `/` lines runs unit by unit, and compiling a unit again and again no longer adds blanks in front of its name. MySQL 8: the server information loads again (it failed with "Unknown table 'GLOBAL_VARIABLES'"). MySQL and MariaDB: a script with `END$$` (the delimiter right after a word) now ends the statement there; it was sent together with the DELIMITER line and failed.
- Schema panel: refreshing keeps the rows on screen and no longer leaves "Server info" and "Users and roles" loading forever, and the tree updates by itself after CREATE, ALTER, DROP or RENAME in a query tab. "View DDL" works from a view's right-click menu on PostgreSQL and Oracle. Functions, packages, triggers, types and indexes can be selected with the mouse and keyboard and have a right-click menu (edit source, view DDL, copy name); folders have Refresh and, for stored code, "New …" with a template. Searching for a schema or connection name lets you browse what is below it. Long names and statuses stay readable, with the row's buttons always in reach.
- Clicking a connection in the sidebar no longer relabels a Redis, server activity, structure, diagram, routine or table tab with that connection while its content stays the same. Such a tab keeps its connection, and a query tab of the clicked connection comes to the front (a new one when none is open). Clicking a Redis connection opens its key browser instead of attaching it to the query tab, where Run ended in an internal error.
- Source tabs no longer lose code. When MySQL rejects an edited procedure, function, trigger or event, the original is created again and the message says so; if that is not possible, the original opens in its own tab, and nothing is dropped when the original cannot be read or created again. After a restart a package tab shows the part it was closed with, keeps unsaved edits of both the specification and the body, and reads the rest from the server once its connection is open. Compiling one part no longer marks unsaved edits of the other part as saved. The VALID / INVALID badge is readable, and MySQL routines created with ANSI_QUOTES are saved to their own schema.
- Centre the Space dots in the sidebar footer, and give the Space popover a quieter, tighter Delete button
- SQLite: a Structure tab opened from a query result no longer fails with `unknown database ""`; a table without a schema is read from `main`.
- SQL Server: applying edits made in the result grid and importing a file work again (both failed with "Incorrect syntax near the keyword 'TRANSACTION'"). A new row with no cell filled in is now inserted with its default values on PostgreSQL, SQL Server, SQLite and Oracle instead of failing with a syntax error. When a value SQL Server cannot convert ends the whole transaction, the tab now says so instead of showing it as still open.
- The tab rename field in the sidebar is now 24 px high with the 6 px radius and the tab title font size, vertically centred in its tab and as wide as the title, instead of a tiny box.
- Checkboxes, radio buttons and switches have a new, consistent look in both themes, with clearer hover, keyboard-focus and disabled states. Clicking the label still toggles them.
- Text fields now look the same everywhere: 28 px high (24 px inside table rows and tabs) with the same side padding, fill, 1 px border and 6 px radius, and multi-line boxes share that frame.

## 0.8.0-rc.2 (2026-12-22)

### Features

- Settings > About is redesigned: the logo, version with an "up to date" or "update available" badge and the licence sit on top, a support row has a "Star on GitHub" button plus links to the repository and to report an issue, and the release notes of the newest GitHub release are shown in a scrolling card, even offline once they have been loaded once.
- Unify every button across Locus to one design system: four variants (Primary, Secondary, Ghost, Danger), two heights (28 px default and 24 px compact, square for icon-only buttons) and a single 6 px corner radius shared with inputs, selects and segmented controls. Destructive actions now reserve red fill for the confirming button inside dialogs, labels and icons are centred consistently across bars and rows, loading spinners keep button width stable, and the UI layout tests verify button geometry automatically.
- Edit the results of a JOIN query: each column is saved to its own table by that table's primary key (columns without their table's key, and expressions, stay read-only and show a lock), and every column of a joined result gets a link button that opens its table at that row
- Structure tab: an Add column button opens a dialog (name, a type picker with each engine's common types plus PostgreSQL enums and domains, default, allow NULL, a multi-line comment on MySQL / PostgreSQL / Oracle, and position with a column list on MySQL) with a live preview of the ALTER TABLE statement, which runs through the Production gate and reloads the tab. The outdated "Read-only structure" label is gone from the status bar.

#### Structure tab: the Columns list is now editable. Rename columns, change type, NULL, default and comment in place, add a row, mark a column for deletion (with undo) and, on MySQL, move columns up or down. Pending changes are highlighted and applied together after a full SQL preview with warnings for data-losing changes; PostgreSQL, SQL Server and SQLite apply them in one transaction. Edits an engine cannot do (for example changing a column type on SQLite) are disabled with the reason, and closing or refreshing the tab asks before discarding unapplied changes. The Add column dialog is replaced by the "+ Add column" row.

The PostgreSQL type picker now groups common, extension and database types with source tags and displays short PostgreSQL type names.

### Fixes

- Result grid: picking a whole row now clears the active-cell frame, the last column is no longer covered by the vertical scrollbar when scrolled fully right, opening a multi-line value and leaving it no longer marks the cell modified (multi-line values are edited in a multi-line editor that keeps line breaks), and cells with a line break get a small icon (or Shift+Enter) that opens a popup with the whole value, with Copy and Edit.
- Result grid: dragging the horizontal scrollbar to its end now reaches the end of the last column, which used to stay partly hidden under the right panel
- Centre the Space dots in the sidebar footer, and give the Space popover a quieter, tighter Delete button
- SQLite: a Structure tab opened from a query result no longer fails with `unknown database ""`; a table without a schema is read from `main`.
- The tab rename field in the sidebar is now 24 px high with the 6 px radius and the tab title font size, vertically centred in its tab and as wide as the title, instead of a tiny box.

## 0.8.0-rc.1 (2026-12-20)

### Features

- Settings > About is redesigned: the logo, version with an "up to date" or "update available" badge and the licence sit on top, a support row has a "Star on GitHub" button plus links to the repository and to report an issue, and the release notes of the newest GitHub release are shown in a scrolling card, even offline once they have been loaded once.
- Unify every button across Locus to one design system: four variants (Primary, Secondary, Ghost, Danger), two heights (28 px default and 24 px compact, square for icon-only buttons) and a single 6 px corner radius shared with inputs, selects and segmented controls. Destructive actions now reserve red fill for the confirming button inside dialogs, labels and icons are centred consistently across bars and rows, loading spinners keep button width stable, and the UI layout tests verify button geometry automatically.
- Edit the results of a JOIN query: each column is saved to its own table by that table's primary key (columns without their table's key, and expressions, stay read-only and show a lock), and every column of a joined result gets a link button that opens its table at that row
- Structure tab: an Add column button opens a dialog (name, type, default, allow NULL, plus comment on MySQL / PostgreSQL / Oracle and position on MySQL) with a live preview of the ALTER TABLE statement, which runs through the Production gate and reloads the tab. The outdated "Read-only structure" label is gone from the status bar.

### Fixes

- Result grid: picking a whole row now clears the active-cell frame, the last column is no longer covered by the vertical scrollbar when scrolled fully right, opening a multi-line value and leaving it no longer marks the cell modified (multi-line values are edited in a multi-line editor that keeps line breaks), and cells with a line break get a small icon (or Shift+Enter) that opens a popup with the whole value, with Copy and Edit.
- Result grid: dragging the horizontal scrollbar to its end now reaches the end of the last column, which used to stay partly hidden under the right panel
- Centre the Space dots in the sidebar footer, and give the Space popover a quieter, tighter Delete button
- SQLite: a Structure tab opened from a query result no longer fails with `unknown database ""`; a table without a schema is read from `main`.
- The tab rename field in the sidebar is now 24 px high with the 6 px radius and the tab title font size, vertically centred in its tab and as wide as the title, instead of a tiny box.

## 0.8.0-rc.0 (2026-12-17)

### Features

- Unify every button across Locus to one design system: four variants (Primary, Secondary, Ghost, Danger), two heights (28 px default and 24 px compact, square for icon-only buttons) and a single 6 px corner radius shared with inputs, selects and segmented controls. Destructive actions now reserve red fill for the confirming button inside dialogs, labels and icons are centred consistently across bars and rows, loading spinners keep button width stable, and the UI layout tests verify button geometry automatically.
- Edit the results of a JOIN query: each column is saved to its own table by that table's primary key (columns without their table's key, and expressions, stay read-only and show a lock), and every column of a joined result gets a link button that opens its table at that row

### Fixes

- Result grid: picking a whole row now clears the active-cell frame, the last column is no longer covered by the vertical scrollbar when scrolled fully right, opening a multi-line value and leaving it no longer marks the cell modified (multi-line values are edited in a multi-line editor that keeps line breaks), and cells with a line break get a small icon (or Shift+Enter) that opens a popup with the whole value, with Copy and Edit.
- Result grid: dragging the horizontal scrollbar to its end now reaches the end of the last column, which used to stay partly hidden under the right panel
- The tab rename field in the sidebar is now 24 px high with the 6 px radius and the tab title font size, vertically centred in its tab and as wide as the title, instead of a tiny box.

## 0.7.0 (2026-12-11)

### Features

- The UPDATE / DELETE confirm dialog shows how many rows match before you run it
- Pick whole rows in the results grid: a row-number column on the left selects a row on click, a run with Shift+click or a drag, and adds or removes one with Ctrl+click. Rows stay picked across pages and filters, and the picked rows can be copied (Ctrl+C), deleted with Delete or from the right-click menu, and restored the same way. The bar above an edited grid now counts edited, deleted and added rows separately, and Apply says how many changes it will run.
- Import connections from DBeaver: "Import connections from DBeaver…" in the command palette reads DBeaver's `data-sources.json` (every `data-sources*.json` of the workspace) and adds its MySQL / MariaDB, PostgreSQL, SQLite, Oracle, SQL Server and Redis connections to the current Space, with host, port, database, SSH tunnel and environment (DBeaver's Production type becomes a Production connection, so it is locked). User names and passwords DBeaver saved come along into Windows Credential Manager when DBeaver keeps them without a master password. Connections already in Locus are skipped, and the ones Locus cannot open are listed. DBeaver's default folder is found by itself; otherwise Locus asks for the folder.
- Choose where new tabs open: Settings > General has a new "New tab position" option, Bottom (the default) or Top. With Top, a new tab is added above the existing ones; pinned tabs stay above it, and restoring tabs, closing a tab and dragging tabs work as before.
- Compare the structure of two schemas, on the same connection or two different ones: right-click a schema in the Schema panel and choose "Set as comparison base", then right-click another and choose "Compare structure with …". The report lists the tables only one side has and, for tables both have, the added and removed columns and the columns whose type, NULL or primary key differ. It can be copied as text. Only catalog reads are run, so it is safe on Production.
- Open a table as a full-height table view: double-click a table in the Schema panel (a single click expands it). The view has a WHERE box, sorts by clicking a column header (sent to the database as ORDER BY), and its SQL button opens the full query in a normal query tab. Settings gains Spaces and Connections pages, with .env import and exporting connections without passwords. Query results get more of the height by default and the editor keeps the height you drag it to. Opening Settings no longer jumps to another Space, and sorting query results compares numbers by value.

#### Open a table or a relationship diagram in its own window, or open another window with Ctrl+Shift+N

Right-click a table in the schema tree for "Open in new window" or "Show relations diagram in new window", or use the new button in the header of a table view or diagram. The pop-out window shows only that table or diagram (sort, filter, refresh, pan and zoom work as usual). A tab's right-click menu also has "Move to new window". Each window has its own Spaces, tabs and connection list; history, saved queries and settings are shared.

### Fixes

- Cleaner empty state and New connection dialog: the empty state now has a "New connection" button and a real paste-URL field. The New connection dialog uses one background throughout, puts the environment explanation on one line (production shows its read-only/unlock rule in red), aligns host/port and user/password on one grid, keeps the custom colour on the same row as the colour swatches, and uses the same corner radius for every input and button.
- Connections show their database's logo (MySQL, MariaDB, PostgreSQL, SQLite, Redis) instead of a two-letter badge in the sidebar, the header, History, the command palette and the Production confirm dialog; Oracle and SQL Server keep their text badge. The icon picker on the connection dialog's Appearance page is larger (40 px cells, 20 px icons) and offers the engine logos as icons too.
- Right-click a column header in the results grid to copy its name: the menu offers Copy column name and Copy all column names.
- Selected, deleted and new rows in the result grid keep their color while the pointer is over them
- Add Japanese (日本語) as an interface language and a Japanese README. Locus picks it automatically on a Japanese Windows, or choose it in Settings › General.
- Right-click and dropdown menus are larger and easier to read: 28 px rows, 13 px labels (submenu rows too), 16 px icons in a muted column, shortcuts in a 12 px monospace column on the right, rounder panels with thin separators, and menus at least 224 px wide. Delete-type rows turn red when highlighted, the keyboard highlight shows a ring, Home / End jump to the first / last row, and Left closes an open submenu. A menu shows a scrollbar only when it does not fit in the window. Long labels are cut off with an ellipsis instead of running out of the menu.
- One tab right-click menu and one look for every menu: a tab now has the same menu wherever you right-click it (the tab list, the icon rail, a pinned tile, a split group's rows and a pane's header): Close (Ctrl+W), Close others, Close to the right, Close all, Pin / Unpin, Rename, Split, Remove from split, Move to Space and Copy name. Pinned tabs stay open when you close the others. Every other menu (grid cells and headers, schema tree, Redis, Space switcher, ER diagram) uses the same row layout: icon column, label, shortcut on the right, red for destructive rows.
- PostgreSQL functions and procedures with named arguments open their source and show their DDL again
- Results from a SQLite connection opened read-only are read-only too: the grid no longer offers cell editing or "Add row" only for the write to be refused when the changes are applied. The lock next to the row filter says why ("The connection is read-only."), and following a foreign key still works.
- Drag .sql files from Explorer onto the Locus window to open each one in its own editor tab, named after the file and with SQL highlighting. The drop works anywhere on the window, not only on the main card.
- Editing a connection now reaches query tabs in manual transaction mode: the next run opens a session with the new settings instead of the one pinned before the edit (which could still point at the old SQLite file or host). A transaction that is still open keeps its session until Commit or Rollback.
- Editing a connection while Apply is still sending grid edits in manual transaction mode no longer leaves the old session pinned: the transaction that Apply began keeps its session until Commit or Rollback, and the next run after that connects with the new settings.
- Long SQLite paths no longer push the caret, encoding and row limit off the status bar

## 0.7.0-rc.5 (2026-12-11)

### Features

- The UPDATE / DELETE confirm dialog shows how many rows match before you run it
- Pick whole rows in the results grid: a row-number column on the left selects a row on click, a run with Shift+click or a drag, and adds or removes one with Ctrl+click. Rows stay picked across pages and filters, and the picked rows can be copied (Ctrl+C), deleted with Delete or from the right-click menu, and restored the same way. The bar above an edited grid now counts edited, deleted and added rows separately, and Apply says how many changes it will run.
- Import connections from DBeaver: "Import connections from DBeaver…" in the command palette reads DBeaver's `data-sources.json` (every `data-sources*.json` of the workspace) and adds its MySQL / MariaDB, PostgreSQL, SQLite, Oracle, SQL Server and Redis connections to the current Space, with host, port, database, SSH tunnel and environment (DBeaver's Production type becomes a Production connection, so it is locked). User names and passwords DBeaver saved come along into Windows Credential Manager when DBeaver keeps them without a master password. Connections already in Locus are skipped, and the ones Locus cannot open are listed. DBeaver's default folder is found by itself; otherwise Locus asks for the folder.
- Choose where new tabs open: Settings > General has a new "New tab position" option, Bottom (the default) or Top. With Top, a new tab is added above the existing ones; pinned tabs stay above it, and restoring tabs, closing a tab and dragging tabs work as before.
- Compare the structure of two schemas, on the same connection or two different ones: right-click a schema in the Schema panel and choose "Set as comparison base", then right-click another and choose "Compare structure with …". The report lists the tables only one side has and, for tables both have, the added and removed columns and the columns whose type, NULL or primary key differ. It can be copied as text. Only catalog reads are run, so it is safe on Production.
- Open a table as a full-height table view: double-click a table in the Schema panel (a single click expands it). The view has a WHERE box, sorts by clicking a column header (sent to the database as ORDER BY), and its SQL button opens the full query in a normal query tab. Settings gains Spaces and Connections pages, with .env import and exporting connections without passwords. Query results get more of the height by default and the editor keeps the height you drag it to. Opening Settings no longer jumps to another Space, and sorting query results compares numbers by value.

#### Open a table or a relationship diagram in its own window, or open another window with Ctrl+Shift+N

Right-click a table in the schema tree for "Open in new window" or "Show relations diagram in new window", or use the new button in the header of a table view or diagram. The pop-out window shows only that table or diagram (sort, filter, refresh, pan and zoom work as usual). A tab's right-click menu also has "Move to new window". Each window has its own Spaces, tabs and connection list; history, saved queries and settings are shared.

### Fixes

- Cleaner empty state and New connection dialog: the empty state now has a "New connection" button and a real paste-URL field. The New connection dialog uses one background throughout, puts the environment explanation on one line (production shows its read-only/unlock rule in red), aligns host/port and user/password on one grid, keeps the custom colour on the same row as the colour swatches, and uses the same corner radius for every input and button.
- Connections show their database's logo (MySQL, MariaDB, PostgreSQL, SQLite, Redis) instead of a two-letter badge in the sidebar, the header, History, the command palette and the Production confirm dialog; Oracle and SQL Server keep their text badge. The icon picker on the connection dialog's Appearance page is larger (40 px cells, 20 px icons) and offers the engine logos as icons too.
- Right-click a column header in the results grid to copy its name: the menu offers Copy column name and Copy all column names.
- Selected, deleted and new rows in the result grid keep their color while the pointer is over them
- Add Japanese (日本語) as an interface language and a Japanese README. Locus picks it automatically on a Japanese Windows, or choose it in Settings › General.
- Right-click and dropdown menus are larger and easier to read: 28 px rows, 13 px labels (submenu rows too), 16 px icons in a muted column, shortcuts in a 12 px monospace column on the right, rounder panels with thin separators, and menus at least 224 px wide. Delete-type rows turn red when highlighted, the keyboard highlight shows a ring, Home / End jump to the first / last row, and Left closes an open submenu. A menu shows a scrollbar only when it does not fit in the window. Long labels are cut off with an ellipsis instead of running out of the menu.
- One tab right-click menu and one look for every menu: a tab now has the same menu wherever you right-click it (the tab list, the icon rail, a pinned tile, a split group's rows and a pane's header): Close (Ctrl+W), Close others, Close to the right, Close all, Pin / Unpin, Rename, Split, Remove from split, Move to Space and Copy name. Pinned tabs stay open when you close the others. Every other menu (grid cells and headers, schema tree, Redis, Space switcher, ER diagram) uses the same row layout: icon column, label, shortcut on the right, red for destructive rows.
- PostgreSQL functions and procedures with named arguments open their source and show their DDL again
- Results from a SQLite connection opened read-only are read-only too: the grid no longer offers cell editing or "Add row" only for the write to be refused when the changes are applied. The lock next to the row filter says why ("The connection is read-only."), and following a foreign key still works.
- Drag .sql files from Explorer onto the Locus window to open each one in its own editor tab, named after the file and with SQL highlighting. The drop works anywhere on the window, not only on the main card.
- Editing a connection now reaches query tabs in manual transaction mode: the next run opens a session with the new settings instead of the one pinned before the edit (which could still point at the old SQLite file or host). A transaction that is still open keeps its session until Commit or Rollback.
- Editing a connection while Apply is still sending grid edits in manual transaction mode no longer leaves the old session pinned: the transaction that Apply began keeps its session until Commit or Rollback, and the next run after that connects with the new settings.
- Long SQLite paths no longer push the caret, encoding and row limit off the status bar

## 0.7.0-rc.4 (2026-12-10)

### Features

- The UPDATE / DELETE confirm dialog shows how many rows match before you run it
- Pick whole rows in the results grid: a row-number column on the left selects a row on click, a run with Shift+click or a drag, and adds or removes one with Ctrl+click. Rows stay picked across pages and filters, and the picked rows can be copied (Ctrl+C), deleted with Delete or from the right-click menu, and restored the same way. The bar above an edited grid now counts edited, deleted and added rows separately, and Apply says how many changes it will run.
- Import connections from DBeaver: "Import connections from DBeaver…" in the command palette reads DBeaver's `data-sources.json` (every `data-sources*.json` of the workspace) and adds its MySQL / MariaDB, PostgreSQL, SQLite, Oracle, SQL Server and Redis connections to the current Space, with host, port, database, SSH tunnel and environment (DBeaver's Production type becomes a Production connection, so it is locked). User names and passwords DBeaver saved come along into Windows Credential Manager when DBeaver keeps them without a master password. Connections already in Locus are skipped, and the ones Locus cannot open are listed. DBeaver's default folder is found by itself; otherwise Locus asks for the folder.
- Choose where new tabs open: Settings > General has a new "New tab position" option, Bottom (the default) or Top. With Top, a new tab is added above the existing ones; pinned tabs stay above it, and restoring tabs, closing a tab and dragging tabs work as before.
- Compare the structure of two schemas, on the same connection or two different ones: right-click a schema in the Schema panel and choose "Set as comparison base", then right-click another and choose "Compare structure with …". The report lists the tables only one side has and, for tables both have, the added and removed columns and the columns whose type, NULL or primary key differ. It can be copied as text. Only catalog reads are run, so it is safe on Production.
- Open a table as a full-height table view: double-click a table in the Schema panel (a single click expands it). The view has a WHERE box, sorts by clicking a column header (sent to the database as ORDER BY), and its SQL button opens the full query in a normal query tab. Settings gains Spaces and Connections pages, with .env import and exporting connections without passwords. Query results get more of the height by default and the editor keeps the height you drag it to. Opening Settings no longer jumps to another Space, and sorting query results compares numbers by value.

### Fixes

- Cleaner empty state and New connection dialog: the empty state now has a "New connection" button and a real paste-URL field. The New connection dialog uses one background throughout, puts the environment explanation on one line (production shows its read-only/unlock rule in red), aligns host/port and user/password on one grid, keeps the custom colour on the same row as the colour swatches, and uses the same corner radius for every input and button.
- Connections show their database's logo (MySQL, MariaDB, PostgreSQL, SQLite, Redis) instead of a two-letter badge in the sidebar, the header, History, the command palette and the Production confirm dialog; Oracle and SQL Server keep their text badge. The icon picker on the connection dialog's Appearance page is larger (40 px cells, 20 px icons) and offers the engine logos as icons too.
- Right-click a column header in the results grid to copy its name: the menu offers Copy column name and Copy all column names.
- Selected, deleted and new rows in the result grid keep their color while the pointer is over them
- Add Japanese (日本語) as an interface language and a Japanese README. Locus picks it automatically on a Japanese Windows, or choose it in Settings › General.
- Right-click and dropdown menus are larger and easier to read: 28 px rows, 13 px labels (submenu rows too), 16 px icons in a muted column, shortcuts in a 12 px monospace column on the right, rounder panels with thin separators, and menus at least 224 px wide. Delete-type rows turn red when highlighted, the keyboard highlight shows a ring, Home / End jump to the first / last row, and Left closes an open submenu. A menu shows a scrollbar only when it does not fit in the window. Long labels are cut off with an ellipsis instead of running out of the menu.
- One tab right-click menu and one look for every menu: a tab now has the same menu wherever you right-click it (the tab list, the icon rail, a pinned tile, a split group's rows and a pane's header): Close (Ctrl+W), Close others, Close to the right, Close all, Pin / Unpin, Rename, Split, Remove from split, Move to Space and Copy name. Pinned tabs stay open when you close the others. Every other menu (grid cells and headers, schema tree, Redis, Space switcher, ER diagram) uses the same row layout: icon column, label, shortcut on the right, red for destructive rows.
- Results from a SQLite connection opened read-only are read-only too: the grid no longer offers cell editing or "Add row" only for the write to be refused when the changes are applied. The lock next to the row filter says why ("The connection is read-only."), and following a foreign key still works.
- Editing a connection now reaches query tabs in manual transaction mode: the next run opens a session with the new settings instead of the one pinned before the edit (which could still point at the old SQLite file or host). A transaction that is still open keeps its session until Commit or Rollback.
- Editing a connection while Apply is still sending grid edits in manual transaction mode no longer leaves the old session pinned: the transaction that Apply began keeps its session until Commit or Rollback, and the next run after that connects with the new settings.
- Long SQLite paths no longer push the caret, encoding and row limit off the status bar

## 0.7.0-rc.3 (2026-12-09)

### Features

- The UPDATE / DELETE confirm dialog shows how many rows match before you run it
- Pick whole rows in the results grid: a row-number column on the left selects a row on click, a run with Shift+click or a drag, and adds or removes one with Ctrl+click. Rows stay picked across pages and filters, and the picked rows can be copied (Ctrl+C), deleted with Delete or from the right-click menu, and restored the same way. The bar above an edited grid now counts edited, deleted and added rows separately, and Apply says how many changes it will run.
- Import connections from DBeaver: "Import connections from DBeaver…" in the command palette reads DBeaver's `data-sources.json` (every `data-sources*.json` of the workspace) and adds its MySQL / MariaDB, PostgreSQL, SQLite, Oracle, SQL Server and Redis connections to the current Space, with host, port, database, SSH tunnel and environment (DBeaver's Production type becomes a Production connection, so it is locked). User names and passwords DBeaver saved come along into Windows Credential Manager when DBeaver keeps them without a master password. Connections already in Locus are skipped, and the ones Locus cannot open are listed. DBeaver's default folder is found by itself; otherwise Locus asks for the folder.
- Compare the structure of two schemas, on the same connection or two different ones: right-click a schema in the Schema panel and choose "Set as comparison base", then right-click another and choose "Compare structure with …". The report lists the tables only one side has and, for tables both have, the added and removed columns and the columns whose type, NULL or primary key differ. It can be copied as text. Only catalog reads are run, so it is safe on Production.
- Open a table as a full-height table view: double-click a table in the Schema panel (a single click expands it). The view has a WHERE box, sorts by clicking a column header (sent to the database as ORDER BY), and its SQL button opens the full query in a normal query tab. Settings gains Spaces and Connections pages, with .env import and exporting connections without passwords. Query results get more of the height by default and the editor keeps the height you drag it to. Opening Settings no longer jumps to another Space, and sorting query results compares numbers by value.

### Fixes

- Add Japanese (日本語) as an interface language and a Japanese README. Locus picks it automatically on a Japanese Windows, or choose it in Settings › General.
- One tab right-click menu and one look for every menu: a tab now has the same menu wherever you right-click it (the tab list, the icon rail, a pinned tile, a split group's rows and a pane's header): Close (Ctrl+W), Close others, Close to the right, Close all, Pin / Unpin, Rename, Split, Remove from split, Move to Space and Copy name. Pinned tabs stay open when you close the others. Every other menu (grid cells and headers, schema tree, Redis, Space switcher, ER diagram) uses the same row layout: icon column, label, shortcut on the right, red for destructive rows.
- Results from a SQLite connection opened read-only are read-only too: the grid no longer offers cell editing or "Add row" only for the write to be refused when the changes are applied. The lock next to the row filter says why ("The connection is read-only."), and following a foreign key still works.
- Editing a connection now reaches query tabs in manual transaction mode: the next run opens a session with the new settings instead of the one pinned before the edit (which could still point at the old SQLite file or host). A transaction that is still open keeps its session until Commit or Rollback.
- Editing a connection while Apply is still sending grid edits in manual transaction mode no longer leaves the old session pinned: the transaction that Apply began keeps its session until Commit or Rollback, and the next run after that connects with the new settings.
- Long SQLite paths no longer push the caret, encoding and row limit off the status bar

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
