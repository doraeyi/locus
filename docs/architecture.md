# Workspace architecture

## Crate layers

`locus-paths`, `locus-log` -> `locus-settings` -> `db-core` -> `db-*` ->
`locus-core` -> `er-diagram`, `locus-git`, `locus-mcp` -> `app`

`locus-ui` -> `er-diagram`, `app`

- Lower layers never depend on higher layers.
- GPUI code belongs in `app` and other UI crates that already own GPUI; it does not
  belong below `app`.
- Shared controls, design tokens and glyphs belong in `locus-ui`. It must not depend
  on `locus-core`, `db-*`, `locus-settings` or `app`: anything that knows about
  databases stays in `app` and builds on it, and `app` passes in settings and text.
- `app` should use database features through `locus-core` and its feature modules.
- `app` must not list `db-*` crates as direct dependencies; its dependency-order
  test rejects direct `db-core` / `db-redis` dependencies. Database types and
  helpers belong behind explicit re-exports in `locus-core` folders.
- New database engines belong in a `db-*` crate beside `db-core`.
- New settings belong in `locus-settings`, not in `locus-core`.
- Feature logic belongs in the appropriate `locus-core` folder first, with GPUI
  presentation kept in `app`.

## locus-core folders

The dependency order is:

`util` -> `grid` -> `connection` -> `query` ->
`redis` / `data_io` / `workspace` / `update`

| Folder | Modules |
|---|---|
| `util/` | `fmt`, `hexfmt`, `copyfmt`, `tabfit`, `palette_scope`, `keymap` |
| `grid/` | `rowfilter`, `colfilter`, `colfilter_store`, `selstats`, `rowcap`, `viewer`, `fknav` |
| `connection/` | `store`, `engine`, `creds`, `sshcfg`, `tunnel`, `driver`, `pool`, `guard`, `audit`, `activity`, `dbeaver`, `schema_diff` |
| `query/` | `params`, `vars`, `split`, `plan`, `runview`, `status`, `apply`, `txn`, `joinsug`, `sqlrefs`, `rename` |
| `data_io/` | `export`, `export_stream`, `export_xlsx`, `export_tests`, `import/` |
| `workspace/` | `history`, `saved`, `snippet`, `spaces`, `groups`, `space_theme`, `model` |
| `redis/` | `redis`, `redis_edit` |
| `update/` | `update`, `update_install` |
| root | `lib.rs`, `config_adapter`, `locale_keys`, `datafile_tests` |

Folders may depend on those to their left; the right-hand folders are peers and
must not depend on one another. `dependency_order_test::locus_core_folders_are_in_one_way_order`
checks this.

## Adding a database engine

`DbKind` remains the persisted connection key: its serde spelling is part of the
`connections.json` format. Engine facts live in
`crates/locus-core/src/connection/engine.rs`; connection construction is
dispatched through the registry in
`crates/locus-core/src/connection/driver.rs`. The public `DriverHandle` stores
an `Arc<dyn db_core::Driver>`, so query, session, quoting, and capabilities do
not require callers to match concrete drivers. Use `DbKind` and `EngineSpec`
fields for engine identity and static behavior; do not add mirror enums whose
variants duplicate database kinds.

For an in-process SQL engine such as DuckDB:

1. Add `crates/db-duckdb` to the workspace and its pinned path dependency to `[workspace.dependencies]`.
2. Implement `db_core::Driver` in `crates/db-duckdb`; override supported capabilities such as `ident_fold`, `set_read_only` and `session`.
3. Add `db-duckdb` to `crates/locus-core/Cargo.toml`.
4. Add its persisted `DbKind` spelling in `crates/locus-core/src/connection/store.rs`; do not change existing spellings.
5. Add an `EngineSpec` in `crates/locus-core/src/connection/engine.rs` for its label, fields, SQL capabilities, quoting, `url_schemes` and `tls_url_scheme`.
6. Add its connector and `CONNECTORS` entry in `crates/locus-core/src/connection/driver.rs`; the generic path handles SSH, logging and read-only setup.
7. Add translations to `crates/app/locales/en.yml`, `zh-CN.yml`, `zh-TW.yml` and `ja.yml` for any new labels or notices.

The form's engine picker, default port, connection-field visibility, and
ordinary database-field label are read from `EngineSpec`; only genuinely
engine-specific UI (such as SQLite's file picker) belongs in
`crates/app/src/connections/form.rs`. Add engine-specific URL parsing,
transaction, completion, routines, or MCP integration only when that feature
requires behavior beyond the descriptor and driver capability methods.

Shared types used by multiple modules in the same folder belong in a small model
module rather than in a peer module. For example, workspace split layout types live
in `workspace/model.rs`.

## App source file guideline

App source files should stay around 800 lines or less. Split along existing
seams such as state/model, render, actions/operations, helpers, or per-view /
per-section modules. Follow `x.rs` + `x/{...}.rs` patterns used by
`query/tab.rs` and `query/tab/{edit,paging,render,run,colview}.rs`; keep
`#[cfg(test)]` tests beside the code they test.
