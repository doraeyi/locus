---
default: minor
---

# Messages now also shows what PostgreSQL says with `RAISE NOTICE` (and warnings, with their detail and hint, while the statement is still running) and what Oracle prints with `DBMS_OUTPUT`, under the statement that printed it, also when that statement fails afterwards. An anonymous block (`BEGIN … END;`) is now one statement in the editor, so Oracle scripts with blocks and `/` lines run instead of failing with a syntax error. PostgreSQL: stopping a query can no longer hit the statement after it, such as a ROLLBACK.
