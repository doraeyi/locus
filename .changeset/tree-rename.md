---
default: minor
---

# Schema panel: click a table or view to select it (Up / Down move the selection) and press F2, or use "Rename…" in its right-click menu or the palette, to rename it in place. Enter renames, Esc cancels. The statement is built per engine (MySQL / MariaDB RENAME TABLE, PostgreSQL ALTER TABLE / ALTER VIEW, Oracle and SQLite ALTER TABLE, SQL Server sp_rename; views where the engine can do it in one statement) and goes through the Production guard and the audit log. A database error is shown in a toast and the field keeps what you typed; open Structure tabs follow the new name.
