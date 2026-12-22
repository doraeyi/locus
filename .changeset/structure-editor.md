---
default: minor
---

# Structure tab: the Columns list is now editable. Rename columns, change type, NULL, default and comment in place, add a row, mark a column for deletion (with undo) and, on MySQL, move columns up or down. Pending changes are highlighted and applied together after a full SQL preview with warnings for data-losing changes; PostgreSQL, SQL Server and SQLite apply them in one transaction. Edits an engine cannot do (for example changing a column type on SQLite) are disabled with the reason, and closing or refreshing the tab asks before discarding unapplied changes. The Add column dialog is replaced by the "+ Add column" row.
The PostgreSQL type picker now groups common, extension and database types with source tags and displays short PostgreSQL type names.
