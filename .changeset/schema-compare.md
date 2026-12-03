---
default: minor
---

# Compare the structure of two schemas, on the same connection or two different ones: right-click a schema in the Schema panel and choose "Set as comparison base", then right-click another and choose "Compare structure with …". The report lists the tables only one side has and, for tables both have, the added and removed columns and the columns whose type, NULL or primary key differ. It can be copied as text. Only catalog reads are run, so it is safe on Production.
