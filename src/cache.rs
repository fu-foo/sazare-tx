use anyhow::Result;
use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Cache {
    conn: Arc<Mutex<Connection>>,
}

pub struct Entry {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub created_at: u64,
    pub ttl: u64,
}

impl Entry {
    pub fn is_fresh(&self, now: u64) -> bool {
        now < self.created_at + self.ttl
    }
}

impl Cache {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS cache (
                key TEXT PRIMARY KEY,
                status INTEGER NOT NULL,
                content_type TEXT NOT NULL,
                body BLOB NOT NULL,
                created_at INTEGER NOT NULL,
                ttl INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_cache_created ON cache(created_at);

            CREATE TABLE IF NOT EXISTS stats (
                kind TEXT PRIMARY KEY,
                count INTEGER NOT NULL DEFAULT 0
            );
            "#,
        )?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn get(&self, key: &str) -> Result<Option<Entry>> {
        let conn = self.conn.lock().unwrap();
        let row = conn
            .query_row(
                "SELECT status, content_type, body, created_at, ttl FROM cache WHERE key = ?1",
                params![key],
                |row| {
                    Ok(Entry {
                        status: row.get::<_, i64>(0)? as u16,
                        content_type: row.get(1)?,
                        body: row.get(2)?,
                        created_at: row.get::<_, i64>(3)? as u64,
                        ttl: row.get::<_, i64>(4)? as u64,
                    })
                },
            )
            .ok();
        Ok(row)
    }

    pub fn put(
        &self,
        key: &str,
        status: u16,
        content_type: &str,
        body: &[u8],
        ttl: u64,
    ) -> Result<()> {
        let now = now_secs();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO cache (key, status, content_type, body, created_at, ttl)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(key) DO UPDATE SET
                status = excluded.status,
                content_type = excluded.content_type,
                body = excluded.body,
                created_at = excluded.created_at,
                ttl = excluded.ttl
            "#,
            params![
                key,
                status as i64,
                content_type,
                body,
                now as i64,
                ttl as i64
            ],
        )?;
        Ok(())
    }

    pub fn bump(&self, kind: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            r#"
            INSERT INTO stats(kind, count) VALUES(?1, 1)
            ON CONFLICT(kind) DO UPDATE SET count = count + 1
            "#,
            params![kind],
        );
    }

    pub fn stats(&self) -> Vec<(String, i64)> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare("SELECT kind, count FROM stats ORDER BY kind") {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .ok();
        match rows {
            Some(rows) => rows.filter_map(|r| r.ok()).collect(),
            None => vec![],
        }
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
