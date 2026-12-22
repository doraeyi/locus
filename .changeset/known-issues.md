---
default: minor
---

# Fix the known issues left from the SQL Server and schema panel work. SQL Server: the Structure tab can change defaults and comments (and the type of a column that has a default), renames keep every character of the new name, `GO n` runs its batch n times, and Messages shows what `PRINT` printed and lists statements without a row count. Oracle: `ALTER … COMPILE` lists the compile errors. Reloading a source tab and switching a tab's connection ask before dropping your edits, and switching clears the old connection's result. The schema tree updates after a change in the Structure tab, "View DDL" reuses its tab, Redis no longer offers a diagram, the editor's line numbers no longer show text scrolled beneath them, and the status bar drops items instead of overlapping in a narrow window. Editing a cell no longer crashes a development build, which ran out of stack.
