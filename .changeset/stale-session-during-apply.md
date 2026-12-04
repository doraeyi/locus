---
default: patch
---

# Editing a connection while Apply is still sending grid edits in manual transaction mode no longer leaves the old session pinned: the transaction that Apply began keeps its session until Commit or Rollback, and the next run after that connects with the new settings.
