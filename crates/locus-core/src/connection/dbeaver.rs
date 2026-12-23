//! Import connections from DBeaver: `data-sources*.json` in the workspace's
//! `.dbeaver` folder, with user names and passwords from `credentials-config.json`
//! next to it when DBeaver saved them there. Pure logic, no GPUI: the app picks
//! the folder, stores the passwords and adds the connections to a Space.

use crate::connection::sshcfg::{SshAuth, SshConfig};
use crate::connection::store::{DbKind, Env, SavedConnection, Tls};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The key DBeaver encrypts `credentials-config.json` with when no master
/// password is set. It is public: DBeaver's own docs show how to decrypt the file.
const CREDENTIALS_KEY: [u8; 16] = [
    0xba, 0xbb, 0x4a, 0x9f, 0x77, 0x4a, 0xb8, 0x53, 0xc9, 0x6c, 0x2d, 0x65, 0x3d, 0xfe, 0x54, 0x4a,
];

/// One connection read from DBeaver, ready to save.
#[derive(Debug)]
pub struct Imported {
    /// `id` is a fresh Locus id. `ssh.secret` holds the SSH password, if DBeaver saved it.
    pub conn: SavedConnection,
    /// The database password, if DBeaver saved it.
    pub password: Option<String>,
}

/// What reading DBeaver's folder found.
#[derive(Debug, Default)]
pub struct Found {
    pub imported: Vec<Imported>,
    /// Names of connections whose database Locus does not support.
    pub unsupported: Vec<String>,
    /// `credentials-config.json` exists but could not be read (a master password
    /// is set, or the format changed): user names and passwords are missing.
    pub credentials_unreadable: bool,
}

/// DBeaver's default workspace folder: `%APPDATA%\DBeaverData\workspace6\General\.dbeaver`.
pub fn default_dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let dir = PathBuf::from(appdata)
        .join("DBeaverData")
        .join("workspace6")
        .join("General")
        .join(".dbeaver");
    dir.join("data-sources.json").is_file().then_some(dir)
}

/// Reads every `data-sources*.json` in `dir` (DBeaver splits connections across
/// several when projects use more than one) and `credentials-config.json`.
pub fn read_dir(dir: &Path) -> std::io::Result<Found> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("data-sources") && n.ends_with(".json"))
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no data-sources.json in this folder",
        ));
    }
    let mut found = Found::default();
    let creds = match std::fs::read(dir.join("credentials-config.json")) {
        Ok(bytes) => {
            let v = decrypt_credentials(&bytes);
            found.credentials_unreadable = v.is_none();
            v
        }
        Err(_) => None,
    };
    for f in files {
        let text = std::fs::read_to_string(&f)?;
        let part = parse(&text, creds.as_ref())
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        found.imported.extend(part.imported);
        found.unsupported.extend(part.unsupported);
    }
    Ok(found)
}

/// Decrypts `credentials-config.json`: a 16-byte IV, then AES-128-CBC with PKCS#7
/// padding. `None` when it is not in that form (for example a master password is set).
pub fn decrypt_credentials(bytes: &[u8]) -> Option<Value> {
    use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
    if bytes.len() < 32 || !bytes.len().is_multiple_of(16) {
        return None;
    }
    let (iv, ct) = bytes.split_at(16);
    let mut buf = ct.to_vec();
    let plain = cbc::Decryptor::<aes::Aes128>::new_from_slices(&CREDENTIALS_KEY, iv)
        .ok()?
        .decrypt_padded::<Pkcs7>(&mut buf)
        .ok()?;
    serde_json::from_slice(plain).ok()
}

/// Parses one `data-sources.json`. `creds` is the decrypted `credentials-config.json`.
pub fn parse(text: &str, creds: Option<&Value>) -> Result<Found, serde_json::Error> {
    let root: Value = serde_json::from_str(text)?;
    let mut found = Found::default();
    let Some(conns) = root.get("connections").and_then(Value::as_object) else {
        return Ok(found);
    };
    for (dbeaver_id, c) in conns {
        let cred = creds.and_then(|v| v.get(dbeaver_id));
        match convert(c, cred) {
            Some(imported) => found.imported.push(imported),
            None => found
                .unsupported
                .push(str_of(c, "name").unwrap_or(dbeaver_id).to_string()),
        }
    }
    found.imported.sort_by(|a, b| a.conn.name.cmp(&b.conn.name));
    Ok(found)
}

/// Whether `list` already has a connection to the same place (same engine, host,
/// port, user and database, through the same SSH jump host; for SQLite, the same file).
pub fn already_saved(list: &[SavedConnection], c: &SavedConnection) -> bool {
    list.iter().any(|x| {
        x.kind == c.kind
            && x.host.eq_ignore_ascii_case(&c.host)
            && x.port == c.port
            && x.user == c.user
            && x.database.as_deref().unwrap_or("") == c.database.as_deref().unwrap_or("")
            && same_tunnel(x.ssh.as_ref(), c.ssh.as_ref())
    })
}

/// `localhost:3306` behind two jump hosts is two servers: the tunnel is part of
/// the address.
fn same_tunnel(a: Option<&SshConfig>, b: Option<&SshConfig>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.host.eq_ignore_ascii_case(&b.host) && a.port == b.port && a.user == b.user
        }
        _ => false,
    }
}

fn kind_of(c: &Value) -> Option<DbKind> {
    let provider = str_of(c, "provider")?.to_ascii_lowercase();
    let driver = str_of(c, "driver").unwrap_or("").to_ascii_lowercase();
    Some(match provider.as_str() {
        "mysql" | "mariadb" => DbKind::Mysql,
        "postgresql" => DbKind::Postgres,
        "sqlite" => DbKind::Sqlite,
        "oracle" => DbKind::Oracle,
        "sqlserver" | "mssql" => DbKind::SqlServer,
        "redis" => DbKind::Redis,
        // Drivers DBeaver files under its "generic" provider.
        "generic" if driver.contains("sqlite") => DbKind::Sqlite,
        "generic" if driver.contains("mariadb") || driver.contains("mysql") => DbKind::Mysql,
        _ => return None,
    })
}

fn convert(c: &Value, cred: Option<&Value>) -> Option<Imported> {
    let kind = kind_of(c)?;
    let spec = crate::connection::engine::spec(kind);
    let cfg = c.get("configuration").unwrap_or(&Value::Null);
    let auth = cred.and_then(|v| v.get("#connection"));
    let name = str_of(c, "name").unwrap_or("").trim().to_string();

    let (mut host, mut port, mut database) = (
        str_of(cfg, "host").unwrap_or("").to_string(),
        num_of(cfg, "port"),
        str_of(cfg, "database")
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    );
    // A connection set up by URL has only `url`.
    if let Some(url) = str_of(cfg, "url") {
        let url = url.strip_prefix("jdbc:").unwrap_or(url);
        if kind == DbKind::Sqlite {
            if database.is_none() {
                database = url
                    .strip_prefix("sqlite:")
                    .filter(|p| !p.is_empty())
                    .map(str::to_string);
            }
        } else if host.is_empty()
            && let Some((u, _)) = crate::connection::store::parse_url(url)
        {
            host = u.host;
            port = Some(u.port);
            database = database.or(u.database);
        }
    }
    if kind == DbKind::Sqlite && database.is_none() {
        return None;
    }
    if spec.uses_host_port && host.is_empty() {
        host = "localhost".into();
    }
    let user = str_of(auth.unwrap_or(&Value::Null), "user")
        .or_else(|| str_of(cfg, "user"))
        .unwrap_or("")
        .to_string();
    let password = auth
        .and_then(|a| str_of(a, "password"))
        .filter(|p| !p.is_empty())
        .map(str::to_string);

    let host = if spec.uses_host_port {
        host
    } else {
        String::new()
    };
    let database = match kind {
        // Locus keeps the Redis DB index in `database`.
        DbKind::Redis => Some(database.unwrap_or_else(|| "0".into())),
        _ => database,
    };
    let name = match (name.is_empty(), kind) {
        (false, _) => name,
        (true, DbKind::Sqlite) => {
            crate::connection::store::sqlite_connection(database.as_deref().unwrap_or("")).name
        }
        (true, _) => host.clone(),
    };
    let conn = SavedConnection {
        kind,
        id: crate::connection::store::new_id(),
        name,
        tls: tls_of(cfg, &host, spec.supports_tls),
        port: if spec.uses_host_port {
            port.unwrap_or(spec.default_port)
        } else {
            0
        },
        host,
        user: if spec.has_user { user } else { String::new() },
        database,
        allow_legacy_certs: false,
        program: None,
        color: None,
        icon: None,
        env: env_of(cfg),
        read_only: kind == DbKind::Sqlite && bool_of(c, "read-only"),
        ssh: if spec.supports_ssh {
            ssh_of(cfg, cred)
        } else {
            None
        },
        mcp: None,
    };
    Some(Imported {
        conn,
        password: password.filter(|_| spec.has_password),
    })
}

/// DBeaver's connection type: `dev`, `test` and `prod` are built in.
fn env_of(cfg: &Value) -> Env {
    match str_of(cfg, "type").map(str::to_ascii_lowercase).as_deref() {
        Some("prod") => Env::Prod,
        Some("test") => Env::Staging,
        _ => Env::Dev,
    }
}

/// An SSL handler turned on in DBeaver keeps TLS required. Without one, TLS stays
/// required unless the driver settings turn it off (`useSSL=false`,
/// `sslmode=disable`) or the server is on this machine.
fn tls_of(cfg: &Value, host: &str, supported: bool) -> Tls {
    if !supported {
        return Tls::Disabled;
    }
    let handlers = cfg.get("handlers").and_then(Value::as_object);
    let ssl_on = handlers.is_some_and(|h| {
        h.iter()
            .any(|(k, v)| k.contains("ssl") && bool_of(v, "enabled"))
    });
    if ssl_on {
        return Tls::Required;
    }
    let props = [cfg.get("properties"), cfg.get("provider-properties")];
    let off = props.into_iter().flatten().any(|p| {
        str_of(p, "useSSL").is_some_and(|v| v.eq_ignore_ascii_case("false"))
            || str_of(p, "sslmode").is_some_and(|v| v.eq_ignore_ascii_case("disable"))
    });
    let local = matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    );
    if off || local {
        Tls::Disabled
    } else {
        Tls::Required
    }
}

fn ssh_of(cfg: &Value, cred: Option<&Value>) -> Option<SshConfig> {
    let h = cfg.get("handlers")?.get("ssh_tunnel")?;
    if !bool_of(h, "enabled") {
        return None;
    }
    let p = h.get("properties").unwrap_or(&Value::Null);
    let host = str_of(p, "host").filter(|s| !s.is_empty())?.to_string();
    let saved = cred.and_then(|v| v.get("network/ssh_tunnel"));
    let auth = match str_of(p, "authType")
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        Some("PUBLIC_KEY") => SshAuth::Key,
        Some("AGENT") => SshAuth::Agent,
        _ => SshAuth::Password,
    };
    Some(SshConfig {
        host,
        port: num_of(p, "port").unwrap_or(22),
        user: saved
            .and_then(|s| str_of(s, "user"))
            .or_else(|| str_of(p, "user"))
            .unwrap_or("")
            .to_string(),
        auth,
        key_path: (auth == SshAuth::Key)
            .then(|| str_of(p, "keyPath").map(str::to_string))
            .flatten(),
        secret: saved
            .and_then(|s| str_of(s, "password"))
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    })
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// DBeaver writes ports as strings; older files as numbers.
fn num_of(v: &Value, key: &str) -> Option<u16> {
    match v.get(key)? {
        Value::Number(n) => n.as_u64().and_then(|n| u16::try_from(n).ok()),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn bool_of(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCES: &str = r#"{
      "folders": {},
      "connections": {
        "mysql8-1": {
          "provider": "mysql", "driver": "mysql8", "name": "Shop (prod)",
          "configuration": {
            "host": "db.example.com", "port": "3307", "database": "shop",
            "type": "prod", "auth-model": "native",
            "handlers": {
              "ssh_tunnel": {
                "type": "TUNNEL", "enabled": true, "save-password": true,
                "properties": { "host": "jump.example.com", "port": 2222, "authType": "PUBLIC_KEY", "keyPath": "C:\\keys\\id_ed25519" }
              }
            }
          }
        },
        "postgres-jdbc-2": {
          "provider": "postgresql", "driver": "postgres-jdbc", "name": "Local PG",
          "configuration": {
            "host": "localhost", "port": "5432", "database": "app", "user": "dev",
            "type": "dev", "provider-properties": {}
          }
        },
        "postgres-jdbc-3": {
          "provider": "postgresql", "driver": "postgres-jdbc", "name": "By URL",
          "configuration": { "url": "jdbc:postgresql://pg.internal:6543/reports", "type": "test" }
        },
        "sqlite-4": {
          "provider": "sqlite", "driver": "sqlite_jdbc", "name": "",
          "read-only": true,
          "configuration": { "url": "jdbc:sqlite:C:\\data\\local.db" }
        },
        "clickhouse-5": {
          "provider": "clickhouse", "driver": "clickhouse", "name": "Warehouse",
          "configuration": { "host": "ch", "port": "8123" }
        },
        "mysql8-6": {
          "provider": "mysql", "driver": "mysql8", "name": "Plain MySQL",
          "configuration": { "host": "10.0.0.5", "properties": { "useSSL": "false" } }
        }
      }
    }"#;

    fn creds() -> Value {
        serde_json::json!({
            "mysql8-1": {
                "#connection": { "user": "shop_ro", "password": "s3cret" },
                "network/ssh_tunnel": { "user": "deploy", "password": "" }
            },
            "postgres-jdbc-2": { "#connection": { "user": "dev", "password": "" } }
        })
    }

    fn by_name<'a>(f: &'a Found, name: &str) -> &'a Imported {
        f.imported.iter().find(|i| i.conn.name == name).unwrap()
    }

    #[::core::prelude::v1::test]
    fn reads_connections() {
        let f = parse(SOURCES, Some(&creds())).unwrap();
        assert_eq!(f.imported.len(), 5);
        assert_eq!(f.unsupported, vec!["Warehouse".to_string()]);

        let shop = by_name(&f, "Shop (prod)");
        assert_eq!(shop.conn.kind, DbKind::Mysql);
        assert_eq!(
            (shop.conn.host.as_str(), shop.conn.port),
            ("db.example.com", 3307)
        );
        assert_eq!(shop.conn.user, "shop_ro");
        assert_eq!(shop.conn.database.as_deref(), Some("shop"));
        assert_eq!(shop.conn.env, Env::Prod);
        assert_eq!(shop.conn.tls, Tls::Required);
        assert_eq!(shop.password.as_deref(), Some("s3cret"));
        let ssh = shop.conn.ssh.as_ref().unwrap();
        assert_eq!((ssh.host.as_str(), ssh.port), ("jump.example.com", 2222));
        assert_eq!(ssh.user, "deploy");
        assert_eq!(ssh.auth, SshAuth::Key);
        assert_eq!(ssh.key_path.as_deref(), Some("C:\\keys\\id_ed25519"));
        assert_eq!(ssh.secret, None);

        let pg = by_name(&f, "Local PG");
        assert_eq!(pg.conn.kind, DbKind::Postgres);
        assert_eq!(pg.conn.user, "dev");
        assert_eq!(pg.conn.tls, Tls::Disabled, "a local server needs no TLS");
        assert_eq!(pg.password, None, "an empty saved password is no password");
        assert_eq!(pg.conn.env, Env::Dev);
        assert!(pg.conn.ssh.is_none());

        let url = by_name(&f, "By URL");
        assert_eq!(
            (url.conn.host.as_str(), url.conn.port),
            ("pg.internal", 6543)
        );
        assert_eq!(url.conn.database.as_deref(), Some("reports"));
        assert_eq!(url.conn.env, Env::Staging);

        let lite = by_name(&f, "local.db");
        assert_eq!(lite.conn.kind, DbKind::Sqlite);
        assert_eq!(lite.conn.database.as_deref(), Some("C:\\data\\local.db"));
        assert!(lite.conn.read_only);
        assert!(lite.conn.host.is_empty() && lite.conn.port == 0);

        let plain = by_name(&f, "Plain MySQL");
        assert_eq!(plain.conn.port, 3306, "the engine's default port");
        assert_eq!(plain.conn.tls, Tls::Disabled, "useSSL=false");
    }

    #[::core::prelude::v1::test]
    fn ids_are_new_and_distinct() {
        let f = parse(SOURCES, None).unwrap();
        let mut ids: Vec<_> = f.imported.iter().map(|i| i.conn.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), f.imported.len());
        assert!(ids.iter().all(|id| !id.contains('-')));
    }

    #[::core::prelude::v1::test]
    fn without_credentials_nothing_secret_is_read() {
        let f = parse(SOURCES, None).unwrap();
        let shop = by_name(&f, "Shop (prod)");
        assert_eq!(shop.conn.user, "");
        assert_eq!(shop.password, None);
        assert_eq!(
            by_name(&f, "Local PG").conn.user,
            "dev",
            "user from data-sources.json"
        );
    }

    #[::core::prelude::v1::test]
    fn decrypts_credentials_file() {
        use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
        let plain = serde_json::to_vec(&creds()).unwrap();
        let iv = [7u8; 16];
        let mut buf = vec![0u8; plain.len() + 16];
        let ct = cbc::Encryptor::<aes::Aes128>::new_from_slices(&CREDENTIALS_KEY, &iv)
            .unwrap()
            .encrypt_padded_b2b::<Pkcs7>(&plain, &mut buf)
            .unwrap()
            .to_vec();
        let file = [iv.as_slice(), &ct].concat();
        assert_eq!(decrypt_credentials(&file), Some(creds()));
        // A master password (another key) or a damaged file: not readable.
        assert_eq!(decrypt_credentials(&file[..file.len() - 1]), None);
        assert_eq!(decrypt_credentials(b"{}"), None);
    }

    #[::core::prelude::v1::test]
    fn finds_connections_already_saved() {
        let f = parse(SOURCES, Some(&creds())).unwrap();
        let shop = &by_name(&f, "Shop (prod)").conn;
        let mut same = shop.clone();
        same.id = "other".into();
        same.name = "renamed in Locus".into();
        same.host = "DB.EXAMPLE.COM".into();
        assert!(already_saved(&[same.clone()], shop));
        same.database = Some("other_db".into());
        assert!(!already_saved(&[same], shop));
    }

    #[::core::prelude::v1::test]
    fn the_ssh_tunnel_is_part_of_the_address() {
        let f = parse(SOURCES, Some(&creds())).unwrap();
        let shop = &by_name(&f, "Shop (prod)").conn;
        let mut other = shop.clone();
        other.id = "other".into();
        other.ssh.as_mut().unwrap().host = "JUMP.example.com".into();
        assert!(already_saved(&[other.clone()], shop), "host case aside");

        // Same database address behind another jump host: another server.
        other.ssh.as_mut().unwrap().host = "jump2.example.com".into();
        assert!(!already_saved(&[other.clone()], shop));
        // One through a tunnel, one direct: not the same either.
        other.ssh = None;
        assert!(!already_saved(&[other], shop));
    }

    #[::core::prelude::v1::test]
    fn empty_or_odd_files() {
        assert!(parse("{}", None).unwrap().imported.is_empty());
        assert!(
            parse(r#"{"connections": {"x": {"provider": "mysql"}}}"#, None)
                .unwrap()
                .imported
                .iter()
                .all(|i| i.conn.host == "localhost" && i.conn.name == "localhost")
        );
        assert!(parse("not json", None).is_err());
    }

    #[::core::prelude::v1::test]
    fn reads_a_folder() {
        let dir = std::env::temp_dir().join(format!("locus-dbeaver-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("data-sources.json"), SOURCES).unwrap();
        std::fs::write(
            dir.join("data-sources-2.json"),
            r#"{"connections": {"redis-1": {"provider": "redis", "name": "Cache",
                "configuration": {"host": "cache", "port": "6380"}}}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("credentials-config.json"), b"not encrypted").unwrap();
        let f = read_dir(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(f.imported.len(), 6);
        assert!(f.credentials_unreadable);
        let cache = by_name(&f, "Cache");
        assert_eq!(cache.conn.kind, DbKind::Redis);
        assert_eq!(cache.conn.database.as_deref(), Some("0"));
        assert_eq!(cache.conn.port, 6380);
    }
}
