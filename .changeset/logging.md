---
default: patch
---

# `locus.log` records connections, SSH tunnels, queries, transactions, MCP requests, Git commands and updates, so it is worth attaching to a bug report. It never holds query data, parameter values or passwords, and a script logs one line per run. Set the level per area with `LOCUS_LOG` or `"log"` in `settings.json`.
