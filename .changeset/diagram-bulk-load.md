---
default: patch
---

# The relationship diagram of a table opens on large schemas (Oracle EBS has thousands of tables): the columns of the whole schema are read in a few statements instead of one request per table, the result is kept for the session (the Reload button and the Schema panel's refresh clear it), only the tables around the chosen one are drawn, and a load that does not finish within a minute stops with a message instead of an endless spinner.
