# Logging

## Files and rotation

- Log file: `%APPDATA%\Locus\locus.log` (or `<LOCUS_DATA_DIR>\locus.log` when `LOCUS_DATA_DIR` is set).
- Previous log: `%APPDATA%\Locus\locus.old.log`.
- Panic crash log: `%APPDATA%\Locus\crash.log` (every panic also logs an error and flushes `locus.log`).

When `locus.log` reaches 1 MiB (at startup or while running), it is closed, renamed to `locus.old.log` (replacing any earlier copy), and reopened empty.

## Filtering with `LOCUS_LOG`

`LOCUS_LOG` (falling back to `RUST_LOG`) is a comma-separated list of directives:

| Directive | Meaning |
|---|---|
| `debug` / `trace` / `info` / `warn` / `error` / `off` (`none`) | Default level for all Locus crates (`app`, `er_diagram`, `locus_*`, `db_*`) |
| `locus=debug` | Same as bare `debug` |
| `*=warn` | Default level for third-party crates |
| `name=level` | Level for a crate or module/scope prefix (`.` and `::` are equivalent) |
| `name` | Shortcut for `name=trace` |

Without `LOCUS_LOG`, Locus crates default to `info` and third-party crates default to `warn` (`usvg` and `simplecss` default to `error`). The longest matching path prefix wins.

Examples:

```powershell
$env:LOCUS_LOG = "debug"
$env:LOCUS_LOG = "info,locus_mcp=debug,db_mysql.catalog=trace,*=warn"
```

## Per-scope levels in `settings.json`

Add a `"log"` object to `%APPDATA%\Locus\settings.json`. Keys follow the same rules as `LOCUS_LOG` (`"*"`, `"locus"`, or a crate/scope path) and override `LOCUS_LOG`:

```json
{
  "log": {
    "locus_mcp": "debug",
    "db_mysql.catalog": "trace",
    "*": "warn"
  }
}
```

## Logging in new code (`locus-log`)

Plain `log::info!`, `log::warn!`, etc. route through `locus-log` automatically. For subsystem scopes and timing, use `locus_log::scoped!` and `locus_log::time!`:

```rust
use std::time::Duration;

const LOG: locus_log::Logger = locus_log::scoped!("pool");

locus_log::info!(LOG => "connected to {name}");
let _t = locus_log::time!(LOG => "load catalog").warn_if_gt(Duration::from_secs(2));
```

## What must never be logged

Never log passwords, SSH passphrases or private keys, DSNs or URLs containing credentials, or query parameter values.
