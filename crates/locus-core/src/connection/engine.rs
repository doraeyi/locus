//! Static facts and capabilities for each supported database engine.

use super::store::DbKind;
use db_core::classify::{Classified, StatementKind};
use db_core::complete::Fold;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuoteStyle {
    Backtick,
    Bracket,
    DoubleQuote,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatabaseField {
    Service,
    PostgresDatabase,
    Database,
    FilePath,
    RedisIndex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionEngine {
    Mysql,
    Postgres,
    Sqlite,
    Oracle,
    SqlServer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlDialect {
    Mysql,
    Postgres,
    Oracle,
    Sqlite,
    SqlServer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActivityEngine {
    Mysql,
    Postgres,
    Oracle,
    Redis,
}

#[derive(Clone, Copy, Debug)]
pub struct EngineSpec {
    pub kind: DbKind,
    pub id: &'static str,
    pub label: &'static str,
    pub version_label: &'static str,
    pub badge_letter: &'static str,
    pub badge_hue: f32,
    pub badge_label: &'static str,
    pub mariadb_badge_label: Option<&'static str>,
    pub theme_color_index: usize,
    pub mariadb_theme_color_index: Option<usize>,
    pub database_field: DatabaseField,
    pub database_is_default_schema: bool,
    pub default_port: u16,
    pub url_schemes: &'static [&'static str],
    pub tls_url_scheme: Option<&'static str>,
    pub uses_host_port: bool,
    pub uses_file_path: bool,
    pub has_user: bool,
    pub requires_user: bool,
    pub has_password: bool,
    pub supports_ssh: bool,
    pub supports_tls: bool,
    pub enables_tls_on_selection: bool,
    pub supports_legacy_certificates: bool,
    pub tls_note_key: Option<&'static str>,
    pub through_sidecar: bool,
    pub identifier_fold: Fold,
    pub quote_style: QuoteStyle,
    pub sql_dialect: Option<SqlDialect>,
    pub statement_dialect: db_core::sql::SqlDialect,
    pub copy_dialect: crate::util::copyfmt::Dialect,
    pub routine_dialect: Option<db_core::dictionary::Dialect>,
    pub activity_engine: Option<ActivityEngine>,
    pub mcp_read_only_transaction: Option<(&'static str, &'static str)>,
    pub supports_transactions: bool,
    pub supports_manual_transactions: bool,
    pub transaction_engine: Option<TransactionEngine>,
    pub supports_routines: bool,
    pub supports_explain: bool,
    pub version_query: &'static str,
    pub supports_mcp: bool,
    pub is_sql: bool,
    implicit_commit: fn(&Classified) -> bool,
}

impl EngineSpec {
    pub fn implicitly_commits(&self, statement: &Classified) -> bool {
        (self.implicit_commit)(statement)
    }

    pub fn quote_identifier(&self, name: &str) -> String {
        match self.quote_style {
            QuoteStyle::Backtick => format!("`{}`", name.replace('`', "``")),
            QuoteStyle::Bracket => format!("[{}]", name.replace(']', "]]")),
            QuoteStyle::DoubleQuote | QuoteStyle::None => {
                format!("\"{}\"", name.replace('"', "\"\""))
            }
        }
    }
}

const fn never_commits(_: &Classified) -> bool {
    false
}

fn mysql_implicit_commit(statement: &Classified) -> bool {
    matches!(statement.kind, StatementKind::Ddl | StatementKind::Grant)
        || matches!(
            statement.keyword.as_str(),
            "LOCK" | "UNLOCK" | "ANALYZE" | "OPTIMIZE" | "REPAIR" | "FLUSH"
        )
}

fn oracle_implicit_commit(statement: &Classified) -> bool {
    matches!(statement.kind, StatementKind::Ddl | StatementKind::Grant)
}

const SPECS: [EngineSpec; 6] = [
    EngineSpec {
        kind: DbKind::Mysql,
        id: "mysql",
        label: "MySQL / MariaDB",
        version_label: "MySQL",
        badge_letter: "M",
        badge_hue: 0.55,
        badge_label: "My",
        mariadb_badge_label: Some("Ma"),
        theme_color_index: 1,
        mariadb_theme_color_index: Some(0),
        database_field: DatabaseField::Database,
        database_is_default_schema: true,
        default_port: 3306,
        url_schemes: &["mysql", "mariadb"],
        tls_url_scheme: None,
        uses_host_port: true,
        uses_file_path: false,
        has_user: true,
        requires_user: true,
        has_password: true,
        supports_ssh: true,
        supports_tls: true,
        enables_tls_on_selection: true,
        supports_legacy_certificates: false,
        tls_note_key: None,
        through_sidecar: false,
        identifier_fold: Fold::Keep,
        quote_style: QuoteStyle::Backtick,
        sql_dialect: Some(SqlDialect::Mysql),
        statement_dialect: db_core::sql::SqlDialect::Mysql,
        copy_dialect: crate::util::copyfmt::Dialect::Mysql,
        routine_dialect: Some(db_core::dictionary::Dialect::Mysql),
        activity_engine: Some(ActivityEngine::Mysql),
        mcp_read_only_transaction: Some(("START TRANSACTION READ ONLY", "ROLLBACK")),
        supports_transactions: true,
        supports_manual_transactions: true,
        transaction_engine: Some(TransactionEngine::Mysql),
        supports_routines: true,
        supports_explain: true,
        version_query: "SELECT VERSION()",
        supports_mcp: true,
        is_sql: true,
        implicit_commit: mysql_implicit_commit,
    },
    EngineSpec {
        kind: DbKind::Postgres,
        id: "postgres",
        label: "PostgreSQL",
        version_label: "PostgreSQL",
        badge_letter: "P",
        badge_hue: 0.62,
        badge_label: "Pg",
        mariadb_badge_label: None,
        theme_color_index: 2,
        mariadb_theme_color_index: None,
        database_field: DatabaseField::PostgresDatabase,
        database_is_default_schema: false,
        default_port: 5432,
        url_schemes: &["postgres", "postgresql"],
        tls_url_scheme: None,
        uses_host_port: true,
        uses_file_path: false,
        has_user: true,
        requires_user: true,
        has_password: true,
        supports_ssh: true,
        supports_tls: true,
        enables_tls_on_selection: true,
        supports_legacy_certificates: false,
        tls_note_key: None,
        through_sidecar: false,
        identifier_fold: Fold::Lower,
        quote_style: QuoteStyle::DoubleQuote,
        sql_dialect: Some(SqlDialect::Postgres),
        statement_dialect: db_core::sql::SqlDialect::Postgres,
        copy_dialect: crate::util::copyfmt::Dialect::Postgres,
        routine_dialect: Some(db_core::dictionary::Dialect::Postgres),
        activity_engine: Some(ActivityEngine::Postgres),
        mcp_read_only_transaction: Some(("BEGIN READ ONLY", "ROLLBACK")),
        supports_transactions: true,
        supports_manual_transactions: true,
        transaction_engine: Some(TransactionEngine::Postgres),
        supports_routines: true,
        supports_explain: true,
        version_query: "SELECT VERSION()",
        supports_mcp: true,
        is_sql: true,
        implicit_commit: never_commits,
    },
    EngineSpec {
        kind: DbKind::Oracle,
        id: "oracle",
        label: "Oracle",
        version_label: "Oracle",
        badge_letter: "O",
        badge_hue: 0.02,
        badge_label: "Or",
        mariadb_badge_label: None,
        theme_color_index: 3,
        mariadb_theme_color_index: None,
        database_field: DatabaseField::Service,
        database_is_default_schema: false,
        default_port: 1521,
        url_schemes: &["oracle"],
        tls_url_scheme: None,
        uses_host_port: true,
        uses_file_path: false,
        has_user: true,
        requires_user: true,
        has_password: true,
        supports_ssh: true,
        supports_tls: true,
        enables_tls_on_selection: false,
        supports_legacy_certificates: false,
        tls_note_key: Some("conn.tls_oracle_note"),
        through_sidecar: true,
        identifier_fold: Fold::Upper,
        quote_style: QuoteStyle::DoubleQuote,
        sql_dialect: Some(SqlDialect::Oracle),
        statement_dialect: db_core::sql::SqlDialect::Oracle,
        copy_dialect: crate::util::copyfmt::Dialect::Oracle,
        routine_dialect: Some(db_core::dictionary::Dialect::Oracle),
        activity_engine: Some(ActivityEngine::Oracle),
        mcp_read_only_transaction: Some(("SET TRANSACTION READ ONLY", "ROLLBACK")),
        supports_transactions: true,
        supports_manual_transactions: true,
        transaction_engine: Some(TransactionEngine::Oracle),
        supports_routines: true,
        supports_explain: false,
        version_query: "SELECT VERSION FROM PRODUCT_COMPONENT_VERSION WHERE ROWNUM = 1",
        supports_mcp: true,
        is_sql: true,
        implicit_commit: oracle_implicit_commit,
    },
    EngineSpec {
        kind: DbKind::SqlServer,
        id: "sqlserver",
        label: "SQL Server",
        version_label: "SQL Server",
        badge_letter: "S",
        badge_hue: 0.0,
        badge_label: "Ms",
        mariadb_badge_label: None,
        theme_color_index: 5,
        mariadb_theme_color_index: None,
        database_field: DatabaseField::Database,
        database_is_default_schema: false,
        default_port: 1433,
        url_schemes: &["sqlserver", "mssql"],
        tls_url_scheme: None,
        uses_host_port: true,
        uses_file_path: false,
        has_user: true,
        requires_user: true,
        has_password: true,
        supports_ssh: true,
        supports_tls: true,
        enables_tls_on_selection: true,
        supports_legacy_certificates: true,
        tls_note_key: None,
        through_sidecar: true,
        identifier_fold: Fold::Keep,
        quote_style: QuoteStyle::Bracket,
        sql_dialect: Some(SqlDialect::SqlServer),
        statement_dialect: db_core::sql::SqlDialect::Sqlite,
        copy_dialect: crate::util::copyfmt::Dialect::SqlServer,
        routine_dialect: None,
        activity_engine: None,
        mcp_read_only_transaction: None,
        supports_transactions: true,
        supports_manual_transactions: true,
        transaction_engine: Some(TransactionEngine::SqlServer),
        supports_routines: false,
        supports_explain: false,
        version_query: "SELECT @@VERSION",
        supports_mcp: true,
        is_sql: true,
        implicit_commit: never_commits,
    },
    EngineSpec {
        kind: DbKind::Sqlite,
        id: "sqlite",
        label: "SQLite",
        version_label: "SQLite",
        badge_letter: "S",
        badge_hue: 0.58,
        badge_label: "Sq",
        mariadb_badge_label: None,
        theme_color_index: 4,
        mariadb_theme_color_index: None,
        database_field: DatabaseField::FilePath,
        database_is_default_schema: false,
        default_port: 0,
        url_schemes: &[],
        tls_url_scheme: None,
        uses_host_port: false,
        uses_file_path: true,
        has_user: false,
        requires_user: false,
        has_password: false,
        supports_ssh: false,
        supports_tls: false,
        enables_tls_on_selection: false,
        supports_legacy_certificates: false,
        tls_note_key: None,
        through_sidecar: false,
        identifier_fold: Fold::Keep,
        quote_style: QuoteStyle::DoubleQuote,
        sql_dialect: Some(SqlDialect::Sqlite),
        statement_dialect: db_core::sql::SqlDialect::Sqlite,
        copy_dialect: crate::util::copyfmt::Dialect::Sqlite,
        routine_dialect: None,
        activity_engine: None,
        mcp_read_only_transaction: None,
        supports_transactions: true,
        supports_manual_transactions: true,
        transaction_engine: Some(TransactionEngine::Sqlite),
        supports_routines: false,
        supports_explain: true,
        version_query: "SELECT sqlite_version()",
        supports_mcp: true,
        is_sql: true,
        implicit_commit: never_commits,
    },
    EngineSpec {
        kind: DbKind::Redis,
        id: "redis",
        label: "Redis",
        version_label: "Redis",
        badge_letter: "R",
        badge_hue: 0.0,
        badge_label: "Re",
        mariadb_badge_label: None,
        theme_color_index: 6,
        mariadb_theme_color_index: None,
        database_field: DatabaseField::RedisIndex,
        database_is_default_schema: false,
        default_port: 6379,
        url_schemes: &["redis", "rediss"],
        tls_url_scheme: Some("rediss"),
        uses_host_port: true,
        uses_file_path: false,
        has_user: true,
        requires_user: false,
        has_password: true,
        supports_ssh: true,
        supports_tls: true,
        enables_tls_on_selection: false,
        supports_legacy_certificates: false,
        tls_note_key: None,
        through_sidecar: false,
        identifier_fold: Fold::Keep,
        quote_style: QuoteStyle::None,
        sql_dialect: None,
        statement_dialect: db_core::sql::SqlDialect::Mysql,
        copy_dialect: crate::util::copyfmt::Dialect::Mysql,
        routine_dialect: None,
        activity_engine: Some(ActivityEngine::Redis),
        mcp_read_only_transaction: None,
        supports_transactions: false,
        supports_manual_transactions: false,
        transaction_engine: None,
        supports_routines: false,
        supports_explain: false,
        version_query: "",
        supports_mcp: false,
        is_sql: false,
        implicit_commit: never_commits,
    },
];

pub fn spec(kind: DbKind) -> &'static EngineSpec {
    SPECS
        .iter()
        .find(|spec| spec.kind == kind)
        .expect("every DbKind has an engine descriptor")
}

pub fn specs() -> &'static [EngineSpec] {
    &SPECS
}

pub fn transaction_spec(engine: TransactionEngine) -> &'static EngineSpec {
    SPECS
        .iter()
        .find(|spec| spec.transaction_engine == Some(engine))
        .expect("every transaction engine has an engine descriptor")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_table_covers_every_engine_and_preserves_connection_facts() {
        for kind in [
            DbKind::Mysql,
            DbKind::Postgres,
            DbKind::Oracle,
            DbKind::Sqlite,
            DbKind::SqlServer,
            DbKind::Redis,
        ]
        .into_iter()
        {
            assert_eq!(spec(kind).kind, kind);
        }
        assert_eq!(spec(DbKind::Sqlite).default_port, 0);
        assert!(!spec(DbKind::Sqlite).uses_host_port);
        assert!(spec(DbKind::Sqlite).uses_file_path);
        assert!(!spec(DbKind::Redis).is_sql);
        assert_eq!(spec(DbKind::Mysql).quote_identifier("a`b"), "`a``b`");
        assert_eq!(spec(DbKind::SqlServer).quote_identifier("a]b"), "[a]]b]");
    }
}
