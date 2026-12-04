---
default: patch
---

# Results from a SQLite connection opened read-only are read-only too: the grid no longer offers cell editing or "Add row" only for the write to be refused when the changes are applied. The lock next to the row filter says why ("The connection is read-only."), and following a foreign key still works.
