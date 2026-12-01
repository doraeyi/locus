---
default: minor
---

SQL Server: a new switch on the TLS page accepts server certificates with a negative serial number (off by default). Test connection now reads the version with `SELECT @@VERSION` instead of `SELECT VERSION()`, which SQL Server rejected. (#70)
