// SPDX-License-Identifier: AGPL-3.0-only
//! SQLite registration store.
//!
//! The row key is SHA-256 of the endpoint id, and the delete token is stored only as its
//! SHA-256, so a copy of the database cannot be used to push to or delete a registration.

use rusqlite::{params, Connection, OptionalExtension};
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApnsEnv {
    Production,
    Sandbox,
}

impl ApnsEnv {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "production" => Some(Self::Production),
            "sandbox" => Some(Self::Sandbox),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Production => "production",
            Self::Sandbox => "sandbox",
        }
    }
}

/// Which push service a registration goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    /// Apple Push Notification service, in one of its two environments.
    Apns(ApnsEnv),
    /// Firebase Cloud Messaging HTTP v1, through the gateway operator's Firebase project.
    Fcm,
}

impl Provider {
    /// The `(provider, env)` column values. FCM has no environment.
    pub fn columns(self) -> (&'static str, &'static str) {
        match self {
            Provider::Apns(env) => ("apns", env.as_str()),
            Provider::Fcm => ("fcm", ""),
        }
    }

    fn from_columns(provider: &str, env: &str) -> Self {
        match provider {
            "fcm" => Provider::Fcm,
            _ => Provider::Apns(ApnsEnv::parse(env).unwrap_or(ApnsEnv::Production)),
        }
    }

    /// Short name for logs and `/health`.
    pub fn name(self) -> &'static str {
        match self {
            Provider::Apns(_) => "apns",
            Provider::Fcm => "fcm",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Registration {
    pub provider: Provider,
    /// The APNs device token (hex) or the FCM registration token.
    pub token: String,
    /// The APNs topic (bundle id) or, for FCM, the Android package name (`app_id`).
    pub topic: String,
    pub created: i64,
    pub last_push: Option<i64>,
}

pub type Hash = [u8; 32];

pub struct Store {
    conn: Mutex<Connection>,
}

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA secure_delete = ON;
CREATE TABLE IF NOT EXISTS registrations (
    id          BLOB PRIMARY KEY,   -- sha256(endpoint id)
    delete_hash BLOB NOT NULL,      -- sha256(delete token)
    token       TEXT NOT NULL,      -- APNs device token (hex) or FCM registration token
    topic       TEXT NOT NULL,      -- APNs topic, or the FCM app id (Android package name)
    env         TEXT NOT NULL,      -- production | sandbox (APNs); empty for FCM
    created     INTEGER NOT NULL,   -- unix seconds
    last_push   INTEGER,            -- unix seconds
    provider    TEXT NOT NULL DEFAULT 'apns'  -- apns | fcm
) WITHOUT ROWID;
";

/// A database made before FCM (apns-gateway) has no `provider` column; every row is APNs.
const ADD_PROVIDER: &str =
    "ALTER TABLE registrations ADD COLUMN provider TEXT NOT NULL DEFAULT 'apns'";

impl Store {
    pub fn open(path: &str) -> rusqlite::Result<Self> {
        let conn = if path == ":memory:" {
            Connection::open_in_memory()?
        } else {
            Connection::open(path)?
        };
        conn.execute_batch(SCHEMA)?;
        if conn
            .prepare("SELECT provider FROM registrations LIMIT 0")
            .is_err()
        {
            conn.execute_batch(ADD_PROVIDER)?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn insert(
        &self,
        id: &Hash,
        delete_hash: &Hash,
        provider: Provider,
        token: &str,
        topic: &str,
        now: i64,
    ) -> rusqlite::Result<()> {
        let (provider, env) = provider.columns();
        self.conn().execute(
            "INSERT INTO registrations
                 (id, delete_hash, token, topic, env, created, last_push, provider)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7)",
            params![&id[..], &delete_hash[..], token, topic, env, now, provider],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &Hash) -> rusqlite::Result<Option<Registration>> {
        self.conn()
            .query_row(
                "SELECT token, topic, env, created, last_push, provider
                 FROM registrations WHERE id = ?1",
                params![&id[..]],
                |r| {
                    let env: String = r.get(2)?;
                    let provider: String = r.get(5)?;
                    Ok(Registration {
                        provider: Provider::from_columns(&provider, &env),
                        token: r.get(0)?,
                        topic: r.get(1)?,
                        created: r.get(3)?,
                        last_push: r.get(4)?,
                    })
                },
            )
            .optional()
    }

    pub fn delete_hash(&self, id: &Hash) -> rusqlite::Result<Option<Vec<u8>>> {
        self.conn()
            .query_row(
                "SELECT delete_hash FROM registrations WHERE id = ?1",
                params![&id[..]],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn touch(&self, id: &Hash, now: i64) -> rusqlite::Result<()> {
        self.conn().execute(
            "UPDATE registrations SET last_push = ?2 WHERE id = ?1",
            params![&id[..], now],
        )?;
        Ok(())
    }

    /// Returns true if a row was deleted.
    pub fn delete(&self, id: &Hash) -> rusqlite::Result<bool> {
        let n = self
            .conn()
            .execute("DELETE FROM registrations WHERE id = ?1", params![&id[..]])?;
        Ok(n > 0)
    }

    /// Delete registrations with no push (or registration) since `cutoff`. Returns the count.
    pub fn purge_idle(&self, cutoff: i64) -> rusqlite::Result<usize> {
        self.conn().execute(
            "DELETE FROM registrations WHERE COALESCE(last_push, created) < ?1",
            params![cutoff],
        )
    }

    pub fn healthy(&self) -> bool {
        self.conn()
            .query_row("SELECT 1", [], |r| r.get::<_, i64>(0))
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pre_fcm_database_gains_the_provider_column_and_reads_as_apns() {
        let path = std::env::temp_dir().join(format!("push-gw-migrate-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE registrations (id BLOB PRIMARY KEY, delete_hash BLOB NOT NULL,
                 token TEXT NOT NULL, topic TEXT NOT NULL, env TEXT NOT NULL,
                 created INTEGER NOT NULL, last_push INTEGER) WITHOUT ROWID;
             INSERT INTO registrations VALUES (x'1111111111111111111111111111111111111111111111111111111111111111', x'02', 'aa', 'chat.vernam.signal',
                 'sandbox', 5, NULL);",
        )
        .unwrap();
        drop(old);

        let store = Store::open(path.to_str().unwrap()).unwrap();
        let old_row = store.get(&[0x11; 32]).unwrap().unwrap();
        assert_eq!(old_row.provider, Provider::Apns(ApnsEnv::Sandbox));
        assert_eq!(old_row.token, "aa");

        store
            .insert(
                &[7; 32],
                &[8; 32],
                Provider::Fcm,
                "tok",
                "chat.vernam.android",
                9,
            )
            .unwrap();
        let fcm = store.get(&[7; 32]).unwrap().unwrap();
        assert_eq!(fcm.provider, Provider::Fcm);
        assert_eq!(fcm.topic, "chat.vernam.android");
        drop(store);
        // Opening again does not try to add the column twice.
        Store::open(path.to_str().unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
    }
}
