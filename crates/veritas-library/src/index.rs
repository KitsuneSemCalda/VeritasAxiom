//! The SQLite FTS5 index. It is a cache: rebuilt from the markdown files, never the source.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{Connection, params};

use crate::{Entry, Hit, Kind, LibraryError};

/// Most words a query may have.
pub const MAX_QUERY_WORDS: usize = 16;
/// Longest single query word, in characters.
pub const MAX_WORD_CHARS: usize = 64;

pub(crate) struct Index {
    conn: Connection,
}

/// Turn free text into an FTS5 expression that can only mean "all of these words".
///
/// Every word is quoted, so `OR`, `NEAR`, `NOT`, `*`, `-` and `column:` lose their special meaning
/// and arrive as plain terms. Words are alphanumeric runs, so a quote cannot appear inside one.
pub(crate) fn match_expression(query: &str) -> Result<String, LibraryError> {
    let words: Vec<&str> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words.is_empty() {
        return Err(LibraryError::Invalid(
            "the query has no searchable words".to_owned(),
        ));
    }
    if words.len() > MAX_QUERY_WORDS || words.iter().any(|w| w.chars().count() > MAX_WORD_CHARS) {
        return Err(LibraryError::Invalid(format!(
            "a query may have at most {MAX_QUERY_WORDS} words of {MAX_WORD_CHARS} characters"
        )));
    }
    Ok(words
        .iter()
        .map(|word| format!("\"{word}\""))
        .collect::<Vec<_>>()
        .join(" "))
}

impl Index {
    pub(crate) fn open(path: &Path) -> Result<Self, LibraryError> {
        Ok(Self {
            conn: Connection::open(path)?,
        })
    }

    /// Replace the whole index with `entries`, atomically.
    pub(crate) fn rebuild(
        &mut self,
        entries: &BTreeMap<String, Entry>,
    ) -> Result<(), LibraryError> {
        let tx = self.conn.transaction()?;
        tx.execute_batch(
            "DROP TABLE IF EXISTS docs;
             CREATE VIRTUAL TABLE docs USING fts5(
                 name UNINDEXED, kind UNINDEXED, title, body,
                 tokenize = 'unicode61 remove_diacritics 2');",
        )?;
        {
            let mut insert =
                tx.prepare("INSERT INTO docs (name, kind, title, body) VALUES (?1, ?2, ?3, ?4)")?;
            for entry in entries.values() {
                insert.execute(params![
                    entry.name,
                    entry.kind.name(),
                    entry.title,
                    entry.body
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn search(
        &self,
        expression: &str,
        kind: Option<Kind>,
        limit: usize,
    ) -> Result<Vec<Hit>, LibraryError> {
        let mut statement = self.conn.prepare(
            "SELECT name, title, kind, snippet(docs, 3, '[', ']', '...', 14)
             FROM docs
             WHERE docs MATCH ?1 AND (?2 IS NULL OR kind = ?2)
             ORDER BY rank, name
             LIMIT ?3",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows =
            statement.query_map(params![expression, kind.map(Kind::name), limit], |row| {
                Ok(Hit {
                    name: row.get(0)?,
                    title: row.get(1)?,
                    kind: row.get(2)?,
                    snippet: row.get(3)?,
                })
            })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
