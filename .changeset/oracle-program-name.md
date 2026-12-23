---
default: minor
---

# Oracle connections can set a program name. Some Oracle servers have a logon trigger that only admits named client programs (TOAD, SQL\*Plus, SQLNav) and reject everyone else with ORA-20100. The Oracle connection form now has an optional "Program name" field; what you type is reported to the server as `v$session.program`, so such a trigger lets the connection in. Empty keeps the default.
