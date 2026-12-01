---
default: patch
---

# Fix Oracle autocomplete on large schemas such as E-Business Suite `APPS`: `apps.` and `fnd_user.` now work in lower case (unquoted names fold to upper case, PostgreSQL's to lower case), synonyms are suggested and their columns resolved through `ALL_SYNONYMS`, and names are fetched by the typed prefix instead of a capped, sorted list that cut off at "M". A failed catalog read is no longer remembered, so the next keystroke asks again.
