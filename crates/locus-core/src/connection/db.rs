//! The db-core types the app may use. Add a name here rather than depending on db-core.

pub use db_core::structure::{
    StructCheck, StructColumn, StructForeignKey, StructIndex, TableStructure,
};
pub use db_core::{
    Batch, BatchBuilder, Canceller, Cell, ColumnMeta, ColumnOrigin, ConnectOptions, DbError,
    Driver, ErrorKind, Outcome, Param, QueryControl, QueryEvent, QueryHandle, QueryOptions,
    ResultSet,
};
// Re-exported for driver stubs in app tests.
pub use db_core::{
    Catalog, CatalogFuture, ColumnInfo, DbObjectKind, ForeignKey, InfoItem, ObjectEntry,
    ObjectKind, ObjectPage, Principal, SchemaColumns, SchemaObject, read_schema_columns,
};
pub use db_core::{channel, finished};
