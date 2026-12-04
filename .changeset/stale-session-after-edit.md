---
default: patch
---

# Editing a connection now reaches query tabs in manual transaction mode: the next run opens a session with the new settings instead of the one pinned before the edit (which could still point at the old SQLite file or host). A transaction that is still open keeps its session until Commit or Rollback.
