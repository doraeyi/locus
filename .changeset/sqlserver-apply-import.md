---
default: patch
---

# SQL Server: applying edits made in the result grid and importing a file work again (both failed with "Incorrect syntax near the keyword 'TRANSACTION'"). A new row with no cell filled in is now inserted with its default values on PostgreSQL, SQL Server, SQLite and Oracle instead of failing with a syntax error. When a value SQL Server cannot convert ends the whole transaction, the tab now says so instead of showing it as still open.
