---
default: minor
---

# Import connections from DBeaver: "Import connections from DBeaver…" in the command palette reads DBeaver's `data-sources.json` (every `data-sources*.json` of the workspace) and adds its MySQL / MariaDB, PostgreSQL, SQLite, Oracle, SQL Server and Redis connections to the current Space, with host, port, database, SSH tunnel and environment (DBeaver's Production type becomes a Production connection, so it is locked). User names and passwords DBeaver saved come along into Windows Credential Manager when DBeaver keeps them without a master password. Connections already in Locus are skipped, and the ones Locus cannot open are listed. DBeaver's default folder is found by itself; otherwise Locus asks for the folder.
