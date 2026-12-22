---
default: patch
---

# PostgreSQL: triggers are listed as `trigger ON table`, so of two triggers with the same name each one opens and saves its own table's trigger instead of the first one's. Oracle: running a CREATE PACKAGE, PROCEDURE, FUNCTION, TRIGGER or TYPE that does not compile now shows its errors with line and column instead of plain success (in the editor, in scripts and over MCP), a script of several units separated by `/` lines runs unit by unit, and compiling a unit again and again no longer adds blanks in front of its name. MySQL 8: the server information loads again (it failed with "Unknown table 'GLOBAL_VARIABLES'"). MySQL and MariaDB: a script with `END$$` (the delimiter right after a word) now ends the statement there; it was sent together with the DELIMITER line and failed.
