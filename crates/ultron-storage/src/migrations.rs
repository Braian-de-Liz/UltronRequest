//! Migrações versionadas, aplicadas em transação e protegidas por checksum.

use rusqlite::Connection;

use crate::StoreError;

#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

/// Migrações do Ultron, em ordem. Nunca altere uma migração já publicada:
/// crie uma nova. O checksum detecta alterações.
pub static MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "init",
        sql: include_str!("../../../resources/migrations/0001_init.sql"),
    },
    Migration {
        version: 2,
        name: "messages_agent_sessions",
        sql: include_str!("../../../resources/migrations/0002_messages_agent_sessions.sql"),
    },
];

/// SHA-256 do SQL da migração, em hexadecimal.
pub fn checksum(sql: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(sql.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Aplica as migrações pendentes e retorna quantas foram aplicadas.
///
/// Antes de aplicar qualquer coisa, confere se cada migração já aplicada
/// ainda existe na lista e tem o mesmo checksum. Cada migração roda em sua
/// própria transação, junto com o registro em `schema_migrations`.
pub fn migrate(conn: &mut Connection, migrations: &[Migration]) -> Result<usize, StoreError> {
    validate_list(migrations)?;

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version    INTEGER PRIMARY KEY NOT NULL,
            name       TEXT NOT NULL,
            checksum   TEXT NOT NULL,
            applied_at TEXT NOT NULL
        ) STRICT;",
    )?;

    let applied: Vec<(u32, String)> = {
        let mut stmt =
            conn.prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?
    };

    for (version, stored) in &applied {
        let known = migrations
            .iter()
            .find(|m| m.version == *version)
            .ok_or(StoreError::UnknownMigration { version: *version })?;
        if checksum(known.sql) != *stored {
            return Err(StoreError::MigrationChecksumMismatch { version: *version });
        }
    }

    let mut count = 0;
    for migration in migrations.iter().skip(applied.len()) {
        let tx = conn.transaction()?;
        tx.execute_batch(migration.sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, checksum, applied_at)
             VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            rusqlite::params![migration.version, migration.name, checksum(migration.sql)],
        )?;
        tx.commit()?;
        tracing::info!(
            version = migration.version,
            name = migration.name,
            "migração aplicada"
        );
        count += 1;
    }
    Ok(count)
}

fn validate_list(migrations: &[Migration]) -> Result<(), StoreError> {
    for (index, migration) in migrations.iter().enumerate() {
        let expected = index as u32 + 1;
        if migration.version != expected {
            return Err(StoreError::InvalidMigrationList(format!(
                "esperada versão {expected}, encontrada {}",
                migration.version
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: Migration = Migration {
        version: 1,
        name: "a",
        sql: "CREATE TABLE a (id INTEGER PRIMARY KEY);",
    };
    const V2: Migration = Migration {
        version: 2,
        name: "b",
        sql: "CREATE TABLE b (id INTEGER PRIMARY KEY);",
    };
    const V3: Migration = Migration {
        version: 3,
        name: "c",
        sql: "ALTER TABLE a ADD COLUMN note TEXT;",
    };

    fn conn() -> Connection {
        Connection::open_in_memory().unwrap()
    }

    fn applied_versions(conn: &Connection) -> Vec<u32> {
        let mut stmt = conn
            .prepare("SELECT version FROM schema_migrations ORDER BY version")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn schema(conn: &Connection) -> Vec<(String, String)> {
        let mut stmt = conn
            .prepare(
                "SELECT name, sql FROM sqlite_master
                 WHERE sql IS NOT NULL AND name <> 'schema_migrations'
                 ORDER BY name",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn checksum_is_sha256_hex() {
        assert_eq!(
            checksum(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn applies_all_migrations_on_empty_database() {
        let mut c = conn();
        assert_eq!(migrate(&mut c, &[V1, V2, V3]).unwrap(), 3);
        assert_eq!(applied_versions(&c), vec![1, 2, 3]);
    }

    #[test]
    fn migrating_twice_is_idempotent() {
        let mut c = conn();
        migrate(&mut c, &[V1, V2]).unwrap();
        assert_eq!(migrate(&mut c, &[V1, V2]).unwrap(), 0);
        assert_eq!(applied_versions(&c), vec![1, 2]);
    }

    #[test]
    fn upgrading_from_each_previous_version_matches_fresh_schema() {
        let all = [V1, V2, V3];
        let mut fresh = conn();
        migrate(&mut fresh, &all).unwrap();
        let expected = schema(&fresh);

        for applied in 0..all.len() {
            let mut c = conn();
            migrate(&mut c, &all[..applied]).unwrap();
            assert_eq!(migrate(&mut c, &all).unwrap(), all.len() - applied);
            assert_eq!(schema(&c), expected, "partindo da versão {applied}");
        }
    }

    #[test]
    fn tampered_migration_fails_with_checksum_mismatch() {
        let mut c = conn();
        migrate(&mut c, &[V1]).unwrap();
        let tampered = Migration {
            sql: "CREATE TABLE a (id INTEGER PRIMARY KEY, x TEXT);",
            ..V1
        };
        let err = migrate(&mut c, &[tampered, V2]).unwrap_err();
        assert!(matches!(
            err,
            StoreError::MigrationChecksumMismatch { version: 1 }
        ));
        // Nada depois da migração adulterada foi aplicado.
        assert_eq!(applied_versions(&c), vec![1]);
    }

    #[test]
    fn database_newer_than_code_is_rejected() {
        let mut c = conn();
        migrate(&mut c, &[V1, V2]).unwrap();
        let err = migrate(&mut c, &[V1]).unwrap_err();
        assert!(matches!(err, StoreError::UnknownMigration { version: 2 }));
    }

    #[test]
    fn failing_migration_leaves_no_partial_changes() {
        let broken = Migration {
            version: 2,
            name: "broken",
            sql: "CREATE TABLE half (id INTEGER); THIS IS NOT SQL;",
        };
        let mut c = conn();
        assert!(migrate(&mut c, &[V1, broken]).is_err());
        assert_eq!(applied_versions(&c), vec![1]);
        let half: i64 = c
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'half'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(half, 0);
    }

    #[test]
    fn migration_list_must_be_sequential_from_one() {
        let mut c = conn();
        assert!(matches!(
            migrate(&mut c, &[V2]),
            Err(StoreError::InvalidMigrationList(_))
        ));
        assert!(matches!(
            migrate(&mut c, &[V1, V3]),
            Err(StoreError::InvalidMigrationList(_))
        ));
    }

    #[test]
    fn shipped_migrations_apply_cleanly() {
        let mut c = conn();
        assert_eq!(migrate(&mut c, MIGRATIONS).unwrap(), MIGRATIONS.len());
    }
}
