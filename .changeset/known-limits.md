---
default: minor
---

# Fix limits left from showing printed output. Oracle: a query, INSERT, UPDATE or DELETE run with parameters shows its `DBMS_OUTPUT` too. SQL Server: Messages and result tabs name the statement that gave each result, also when statements before it (`SET`, `PRINT`, DDL) give none, and an error names its own statement. When the script alone does not tell (`EXEC`, `IF`), the whole batch is named. A run that prints more than 1,000 lines gets a "Copy all output" button (up to 100,000 lines). `DECLARE … END;` blocks end at their own `END;`, so what follows no longer needs a `/` line, and PostgreSQL's `DECLARE … CURSOR` is a statement of its own. MCP: `run_sql` returns what the server printed. Result tabs and the Messages tab show their name only; the row count next to "Result 1" looked like a second number and is now in the tooltip.
