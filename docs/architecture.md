# Workspace architecture

## Crate layers

The workspace is layered from low-level foundations to application UI:

`locus-paths`, `locus-log` -> `locus-settings` -> `db-core` -> `db-*` ->
`locus-core` -> `er-diagram`, `locus-git`, `locus-mcp` -> `app`

- Lower layers never depend on higher layers.
- GPUI code belongs in `app` and other UI crates that already own GPUI; it does not
  belong below `app`.
- `app` should use database features through `locus-core` and its feature modules.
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
| `util/` | `fmt`, `hexfmt`, `copyfmt`, `tabfit`, `colors`, `palette_scope`, `keymap` |
| `grid/` | `rowfilter`, `colfilter`, `colfilter_store`, `selstats`, `rowcap`, `viewer`, `fknav` |
| `connection/` | `store`, `creds`, `sshcfg`, `tunnel`, `driver`, `pool`, `guard`, `audit`, `activity` |
| `query/` | `params`, `vars`, `split`, `plan`, `runview`, `status`, `apply`, `txn`, `joinsug`, `sqlrefs`, `rename` |
| `data_io/` | `export`, `export_stream`, `export_xlsx`, `export_tests`, `import/` |
| `workspace/` | `history`, `saved`, `snippet`, `spaces`, `groups`, `space_theme`, `model` |
| `redis/` | `redis`, `redis_edit` |
| `update/` | `update`, `update_install` |
| root | `lib.rs`, `config_adapter`, `locale_keys`, `datafile_tests` |

A folder may depend on folders to its left. The right-hand folders are peers:
they may use lower-left folders, but do not depend on one another. The unit test
`dependency_order_test::locus_core_folders_are_in_one_way_order` rejects violations.

Shared types used by multiple modules in the same folder belong in a small model
module rather than in a peer module. For example, workspace split layout types live
in `workspace/model.rs`.
