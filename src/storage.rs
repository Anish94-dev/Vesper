use crate::config::now_unix;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub type DbResult<T> = Result<T, String>;

/// Older rows are dropped so the database file stays small.
const HISTORY_LIMIT: i64 = 10_000;
const DOWNLOAD_LIMIT: i64 = 1_000;

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visited_at: i64,
}

#[derive(Clone, Debug)]
pub struct Bookmark {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub created_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadStatus {
    InProgress,
    Done,
    Failed,
    Canceled,
}

impl DownloadStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InProgress => "in_progress",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }

    pub fn from_str(value: &str) -> Self {
        match value {
            "done" => Self::Done,
            "failed" => Self::Failed,
            "canceled" => Self::Canceled,
            _ => Self::InProgress,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::InProgress => "Downloading",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Canceled => "Canceled",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DownloadRecord {
    pub id: i64,
    pub url: String,
    pub filename: String,
    pub path: String,
    pub status: DownloadStatus,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: &Path, ephemeral: bool) -> DbResult<Self> {
        let conn = Connection::open(path).map_err(db_err)?;
        conn.busy_timeout(std::time::Duration::from_secs(3)).map_err(db_err)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                visited_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_history_visited ON history(visited_at DESC);
             CREATE TABLE IF NOT EXISTS bookmarks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS downloads (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL,
                filename TEXT NOT NULL,
                path TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                finished_at INTEGER
             );",
        )
        .map_err(db_err)?;
        if ephemeral {
            // Temporary tables shadow the shared history and downloads tables,
            // so a private window never reads or writes normal browsing data.
            conn.execute_batch(
                "CREATE TEMP TABLE history (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    url TEXT NOT NULL,
                    title TEXT NOT NULL,
                    visited_at INTEGER NOT NULL
                 );
                 CREATE TEMP TABLE downloads (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    url TEXT NOT NULL,
                    filename TEXT NOT NULL,
                    path TEXT NOT NULL,
                    status TEXT NOT NULL,
                    created_at INTEGER NOT NULL,
                    finished_at INTEGER
                 );",
            )
            .map_err(db_err)?;
        }
        Ok(Self { conn })
    }

    // ---------- History ----------

    pub fn add_history(&self, url: &str, title: &str) -> DbResult<i64> {
        // In a private window this inserts into the TEMP table created in `open`,
        // so it stays in memory for this process only.
        let ts = now_unix();
        self.conn
            .execute(
                "INSERT INTO history (url, title, visited_at) VALUES (?1, ?2, ?3)",
                params![url, title, ts],
            )
            .map_err(db_err)?;
        let id = self.conn.last_insert_rowid();
        // Prune now and then instead of on every visit.
        if id % 250 == 0 {
            let _ = self.conn.execute(
                "DELETE FROM history WHERE id NOT IN
                 (SELECT id FROM history ORDER BY visited_at DESC, id DESC LIMIT ?1)",
                params![HISTORY_LIMIT],
            );
        }
        Ok(id)
    }

    pub fn update_history_title(&self, id: i64, title: &str) -> DbResult<()> {
        if id == 0 || title.trim().is_empty() {
            return Ok(());
        }
        self.conn
            .execute("UPDATE history SET title = ?1 WHERE id = ?2", params![title, id])
            .map_err(db_err)?;
        Ok(())
    }

    pub fn delete_history(&self, id: i64) -> DbResult<()> {
        self.conn
            .execute("DELETE FROM history WHERE id = ?1", params![id])
            .map_err(db_err)?;
        Ok(())
    }

    pub fn clear_history(&self) -> DbResult<()> {
        self.conn.execute("DELETE FROM history", []).map_err(db_err)?;
        Ok(())
    }

    pub fn history(&self, query: &str, limit: usize) -> DbResult<Vec<HistoryEntry>> {
        let query = query.trim();
        let mut out = Vec::new();
        if query.is_empty() {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, url, title, visited_at FROM history
                     ORDER BY visited_at DESC, id DESC LIMIT ?1",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![limit as i64], |row| {
                    Ok(HistoryEntry {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        title: row.get(2)?,
                        visited_at: row.get(3)?,
                    })
                })
                .map_err(db_err)?;
            for row in rows {
                out.push(row.map_err(db_err)?);
            }
        } else {
            let pattern = format!("%{}%", escape_like(query));
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, url, title, visited_at FROM history
                     WHERE title LIKE ?1 ESCAPE '\\' OR url LIKE ?1 ESCAPE '\\'
                     ORDER BY visited_at DESC, id DESC LIMIT ?2",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![pattern, limit as i64], |row| {
                    Ok(HistoryEntry {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        title: row.get(2)?,
                        visited_at: row.get(3)?,
                    })
                })
                .map_err(db_err)?;
            for row in rows {
                out.push(row.map_err(db_err)?);
            }
        }
        Ok(out)
    }

    // ---------- Bookmarks ----------

    pub fn bookmarks(&self) -> DbResult<Vec<Bookmark>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, url, title, created_at FROM bookmarks ORDER BY created_at DESC, id DESC")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Bookmark {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    title: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    pub fn bookmark_for(&self, url: &str) -> DbResult<Option<Bookmark>> {
        self.conn
            .query_row(
                "SELECT id, url, title, created_at FROM bookmarks WHERE url = ?1",
                params![url],
                |row| {
                    Ok(Bookmark {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        title: row.get(2)?,
                        created_at: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }

    pub fn toggle_bookmark(&self, url: &str, title: &str) -> DbResult<bool> {
        if let Some(existing) = self.bookmark_for(url)? {
            self.conn
                .execute("DELETE FROM bookmarks WHERE id = ?1", params![existing.id])
                .map_err(db_err)?;
            return Ok(false);
        }
        let title = if title.trim().is_empty() {
            crate::config::default_title(url)
        } else {
            title.trim().to_string()
        };
        self.conn
            .execute(
                "INSERT INTO bookmarks (url, title, created_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(url) DO UPDATE SET title = excluded.title",
                params![url, title, now_unix()],
            )
            .map_err(db_err)?;
        Ok(true)
    }

    pub fn remove_bookmark(&self, url: &str) -> DbResult<()> {
        self.conn
            .execute("DELETE FROM bookmarks WHERE url = ?1", params![url])
            .map_err(db_err)?;
        Ok(())
    }

    pub fn rename_bookmark(&self, id: i64, title: &str) -> DbResult<()> {
        let title = title.trim();
        if title.is_empty() {
            return Ok(());
        }
        self.conn
            .execute("UPDATE bookmarks SET title = ?1 WHERE id = ?2", params![title, id])
            .map_err(db_err)?;
        Ok(())
    }

    // ---------- Downloads ----------

    pub fn add_download(&self, url: &str, path: &Path) -> DbResult<DownloadRecord> {
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "download".to_string());
        let ts = now_unix();
        self.conn
            .execute(
                "INSERT INTO downloads (url, filename, path, status, created_at)
                 VALUES (?1, ?2, ?3, 'in_progress', ?4)",
                params![url, filename, path.to_string_lossy(), ts],
            )
            .map_err(db_err)?;
        Ok(DownloadRecord {
            id: self.conn.last_insert_rowid(),
            url: url.to_string(),
            filename,
            path: path.to_string_lossy().to_string(),
            status: DownloadStatus::InProgress,
            created_at: ts,
            finished_at: None,
        })
    }

    pub fn finish_download(&self, url: &str, success: bool) -> DbResult<()> {
        let id: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM downloads WHERE url = ?1 AND status = 'in_progress'
                 ORDER BY id DESC LIMIT 1",
                params![url],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_err)?;
        let Some(id) = id else { return Ok(()) };
        self.conn
            .execute(
                "UPDATE downloads SET status = ?1, finished_at = ?2 WHERE id = ?3",
                params![
                    if success { "done" } else { "failed" },
                    now_unix(),
                    id
                ],
            )
            .map_err(db_err)?;
        let _ = self.conn.execute(
            "DELETE FROM downloads WHERE id NOT IN
             (SELECT id FROM downloads ORDER BY id DESC LIMIT ?1)",
            params![DOWNLOAD_LIMIT],
        );
        Ok(())
    }

    pub fn downloads(&self) -> DbResult<Vec<DownloadRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, url, filename, path, status, created_at, finished_at
                 FROM downloads ORDER BY id DESC LIMIT 500",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(DownloadRecord {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    filename: row.get(2)?,
                    path: row.get(3)?,
                    status: DownloadStatus::from_str(&row.get::<_, String>(4)?),
                    created_at: row.get(5)?,
                    finished_at: row.get(6)?,
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    pub fn delete_download(&self, id: i64) -> DbResult<()> {
        self.conn
            .execute("DELETE FROM downloads WHERE id = ?1", params![id])
            .map_err(db_err)?;
        Ok(())
    }

    pub fn clear_downloads(&self) -> DbResult<()> {
        self.conn.execute("DELETE FROM downloads", []).map_err(db_err)?;
        Ok(())
    }

    /// Fold the write-ahead log back into the main file so it does not stay large on disk.
    pub fn checkpoint(&self) -> DbResult<()> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .map_err(db_err)
    }
}

fn db_err(error: rusqlite::Error) -> String {
    format!("Database error: {error}")
}

fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_and_bookmarks_round_trip() {
        let db = Database::open(Path::new(":memory:"), false).unwrap();
        let id = db.add_history("https://example.com/", "example.com").unwrap();
        db.update_history_title(id, "Example Domain").unwrap();
        let rows = db.history("example", 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Example Domain");
        assert!(db.history("no_match", 10).unwrap().is_empty());

        assert!(db.toggle_bookmark("https://example.com/", "Example").unwrap());
        assert!(db.bookmark_for("https://example.com/").unwrap().is_some());
        assert!(!db.toggle_bookmark("https://example.com/", "Example").unwrap());
        assert!(db.bookmark_for("https://example.com/").unwrap().is_none());
    }

    #[test]
    fn private_history_stays_in_memory() {
        let path = std::env::temp_dir().join(format!(
            "vesper-test-{}-{}.sqlite3",
            std::process::id(),
            now_unix()
        ));
        let _ = std::fs::remove_file(&path);
        {
            let normal = Database::open(&path, false).unwrap();
            normal.add_history("https://normal.example/", "Normal").unwrap();
            let private = Database::open(&path, true).unwrap();
            private.add_history("https://private.example/", "Private").unwrap();
            let rows = private.history("", 10).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].url, "https://private.example/");
            // The normal connection never sees the private row.
            assert_eq!(normal.history("", 10).unwrap().len(), 1);
            // Once the private connection closes, its rows are gone.
            drop(private);
            let again = Database::open(&path, true).unwrap();
            assert!(again.history("", 10).unwrap().is_empty());
            let normal_rows = normal.history("", 10).unwrap();
            assert_eq!(normal_rows.len(), 1);
            assert_eq!(normal_rows[0].url, "https://normal.example/");
        }
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn downloads_round_trip() {
        let db = Database::open(Path::new(":memory:"), false).unwrap();
        db.add_download("https://example.com/file.zip", Path::new("C:/Downloads/file.zip")).unwrap();
        db.finish_download("https://example.com/file.zip", true).unwrap();
        let rows = db.downloads().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, DownloadStatus::Done);
        assert_eq!(rows[0].filename, "file.zip");
    }
}
