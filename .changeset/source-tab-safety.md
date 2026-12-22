---
default: patch
---

# Source tabs no longer lose code. When MySQL rejects an edited procedure, function, trigger or event, the original is created again and the message says so; if that is not possible, the original opens in its own tab, and nothing is dropped when the original cannot be read or created again. After a restart a package tab shows the part it was closed with, keeps unsaved edits of both the specification and the body, and reads the rest from the server once its connection is open. Compiling one part no longer marks unsaved edits of the other part as saved. The VALID / INVALID badge is readable, and MySQL routines created with ANSI_QUOTES are saved to their own schema.
