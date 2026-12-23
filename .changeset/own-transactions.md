---
default: patch
---

# Fix PostgreSQL connections that answered every query with "current transaction is aborted". A script with its own `BEGIN` that failed before its `COMMIT` left the broken transaction on a shared connection, which every tab and the schema panel then used. Such a script now runs on a connection of the tab and is rolled back when it fails on PostgreSQL. A script that leaves its transaction open turns the tab to Manual, with Commit and Rollback in the bar, until the transaction ends; this also makes `BEGIN`, changes and `COMMIT` run one at a time work on every engine. PostgreSQL: a SELECT that is cancelled or left at its first page no longer aborts the transaction it runs in, where Commit then discarded the changes without an error.
