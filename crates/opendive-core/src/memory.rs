//! Local SQLite memory. Embeddings are supplied by the caller and never sent
//! to a provider. Use one embedding model per database.
use rusqlite::{ffi, params, Connection, OptionalExtension};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error("invalid embedding")]
    InvalidVector,
}
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, PartialEq)]
pub struct Entry {
    pub id: i64,
    pub text: String,
}
fn entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(0)?,
        text: row.get(1)?,
    })
}

fn vector(values: &[f32]) -> Result<Vec<u8>> {
    if values.is_empty() || values.len() > 8192 || !values.iter().all(|v| v.is_finite()) {
        return Err(Error::InvalidVector);
    }
    Ok(values.iter().flat_map(|v| v.to_ne_bytes()).collect())
}

fn enable_vectors(db: &Connection) -> Result<()> {
    type Init = unsafe extern "C" fn(
        *mut ffi::sqlite3,
        *mut *mut std::ffi::c_char,
        *const ffi::sqlite3_api_routines,
    ) -> i32;
    // SAFETY: sqlite-vec exposes an untyped symbol. This is sqlite3_vec_init's
    // C signature. SQLITE_CORE links SQLite directly, so pApi is unused.
    // The fresh connection is exclusively held here. Free any SQLite error.
    unsafe {
        let init: Init = std::mem::transmute(sqlite_vec::sqlite3_vec_init as *const ());
        let mut error = std::ptr::null_mut();
        let rc = init(db.handle(), &mut error, std::ptr::null());
        ffi::sqlite3_free(error.cast());
        if rc != ffi::SQLITE_OK {
            return Err(rusqlite::Error::SqliteFailure(ffi::Error::new(rc), None).into());
        }
    }
    Ok(())
}

pub struct Memory(Connection);

impl Memory {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }
    fn init(db: Connection) -> Result<Self> {
        enable_vectors(&db)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS memories(
            id INTEGER PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL, embedding BLOB);
            CREATE VIRTUAL TABLE IF NOT EXISTS recall USING fts5(body);
            CREATE TRIGGER IF NOT EXISTS remember AFTER INSERT ON memories BEGIN
                INSERT INTO recall(rowid,body) VALUES(new.id,new.body); END;
            CREATE TRIGGER IF NOT EXISTS forget AFTER DELETE ON memories BEGIN
                DELETE FROM recall WHERE rowid=old.id; END;",
        )?;
        Ok(Self(db))
    }
    pub fn insert(&self, text: &str, embedding: Option<&[f32]>) -> Result<i64> {
        let blob = embedding.map(vector).transpose()?;
        self.0.execute(
            "INSERT INTO memories(body,embedding) VALUES(?1,?2)",
            params![text, blob],
        )?;
        Ok(self.0.last_insert_rowid())
    }
    pub fn get(&self, id: i64) -> Result<Option<Entry>> {
        Ok(self
            .0
            .query_row("SELECT id,body FROM memories WHERE id=?", [id], entry)
            .optional()?)
    }
    pub fn delete(&self, id: i64) -> Result<bool> {
        Ok(self.0.execute("DELETE FROM memories WHERE id=?", [id])? > 0)
    }
    /// Treat user input as a phrase, never as an FTS expression.
    pub fn search(&self, text: &str, limit: u32) -> Result<Vec<Entry>> {
        let phrase = format!("\"{}\"", text.replace('"', "\"\""));
        let mut stmt = self.0.prepare(
            "SELECT rowid,body FROM recall WHERE recall MATCH ?1 ORDER BY rank,rowid LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![phrase, limit], entry)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn nearest(&self, query: &[f32], limit: u32) -> Result<Vec<Entry>> {
        let mut stmt = self.0.prepare(
            "SELECT id,body FROM memories WHERE length(embedding)=length(?1)
            ORDER BY vec_distance_L2(embedding,?1),id LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![vector(query)?, limit], entry)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_text_and_delete() -> Result<()> {
        let m = Memory::in_memory()?;
        let id = m.insert("Quick brown fox", None)?;
        assert_eq!(m.get(id)?.unwrap().text, "Quick brown fox");
        assert_eq!(m.search("BROWN", 1)?[0].id, id);
        assert!(m.search("absent\" OR fox", 5)?.is_empty());
        assert!(m.delete(id)?);
        assert!(m.get(id)?.is_none());
        assert!(m.search("fox", 1)?.is_empty());
        Ok(())
    }
    #[test]
    fn vector_ranking() -> Result<()> {
        let m = Memory::in_memory()?;
        m.insert("distant", Some(&[4., 3.]))?;
        m.insert("other model", Some(&[1.]))?;
        m.insert("near", Some(&[0., 1.]))?;
        assert_eq!(m.nearest(&[1., 1.], 1)?[0].text, "near");
        assert!(m.insert("bad", Some(&[f32::NAN])).is_err());
        assert!(m.nearest(&[], 1).is_err());
        Ok(())
    }
}
