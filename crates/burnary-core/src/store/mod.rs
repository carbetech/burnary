//! SQLite persistence.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};

use crate::model::{Batch, Checkpoint, Provider, Session, Timestamp, TokenUsage, UsageEvent};

/// Schema migrations, applied in order. Never edit a released one: append.
const MIGRATIONS: &[&str] = &[include_str!("schema_v1.sql")];

#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    /// The database was written by a more recent version of Burnary.
    UnsupportedSchema {
        found: i64,
        supported: i64,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => write!(f, "database error: {error}"),
            Self::UnsupportedSchema { found, supported } => write!(
                f,
                "database schema {found} is newer than the supported schema {supported}"
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            Self::UnsupportedSchema { .. } => None,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

pub struct Store {
    connection: Connection,
}

impl Store {
    /// Opens or creates the database and migrates it. The parent directory must exist.
    pub fn open(path: &Path) -> Result<Self, Error> {
        Self::initialize(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self, Error> {
        Self::initialize(Connection::open_in_memory()?)
    }

    fn initialize(mut connection: Connection) -> Result<Self, Error> {
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", true)?;
        // Checked before anything is written, so that a newer database stays untouched.
        migrate(&mut connection)?;
        // In-memory databases keep their own journal mode, which is fine.
        connection.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        Ok(Self { connection })
    }

    /// Writes a batch and its checkpoint in one transaction.
    ///
    /// Writing is idempotent. A repeated event keeps the highest value of each counter,
    /// because providers may log a call again while its counts are still growing.
    pub fn apply(&mut self, batch: &Batch) -> Result<(), Error> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut session = transaction.prepare_cached(
                "INSERT INTO sessions (provider, id, parent_id, project) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (provider, id) DO UPDATE SET
                     parent_id = coalesce(excluded.parent_id, parent_id),
                     project = coalesce(excluded.project, project)",
            )?;
            for s in &batch.sessions {
                session.execute(params![s.provider.as_str(), s.id, s.parent_id, s.project])?;
            }

            // max() returns NULL if any argument is NULL, hence the coalesce on both sides.
            let mut event = transaction.prepare_cached(
                "INSERT INTO usage_events (provider, id, session_id, occurred_at_ms, model,
                     input, cache_read, cache_write_5m, cache_write_1h, cache_write_other,
                     output, reasoning)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT (provider, id) DO UPDATE SET
                     model = coalesce(excluded.model, model),
                     input = max(coalesce(input, excluded.input), coalesce(excluded.input, input)),
                     cache_read = max(coalesce(cache_read, excluded.cache_read),
                                      coalesce(excluded.cache_read, cache_read)),
                     cache_write_5m = max(coalesce(cache_write_5m, excluded.cache_write_5m),
                                          coalesce(excluded.cache_write_5m, cache_write_5m)),
                     cache_write_1h = max(coalesce(cache_write_1h, excluded.cache_write_1h),
                                          coalesce(excluded.cache_write_1h, cache_write_1h)),
                     cache_write_other = max(
                         coalesce(cache_write_other, excluded.cache_write_other),
                         coalesce(excluded.cache_write_other, cache_write_other)),
                     output = max(coalesce(output, excluded.output),
                                  coalesce(excluded.output, output)),
                     reasoning = max(coalesce(reasoning, excluded.reasoning),
                                     coalesce(excluded.reasoning, reasoning))",
            )?;
            for e in &batch.events {
                let t = &e.tokens;
                event.execute(params![
                    e.provider.as_str(),
                    e.id,
                    e.session_id,
                    e.occurred_at.0,
                    e.model,
                    t.input,
                    t.cache_read,
                    t.cache_write_5m,
                    t.cache_write_1h,
                    t.cache_write_other,
                    t.output,
                    t.reasoning,
                ])?;
            }

            if let Some(c) = &batch.checkpoint {
                // The offset may go backwards when a source is rotated.
                transaction.execute(
                    "INSERT INTO checkpoints (provider, source, byte_offset, fingerprint)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (provider, source) DO UPDATE SET
                         byte_offset = excluded.byte_offset,
                         fingerprint = excluded.fingerprint",
                    params![c.provider.as_str(), c.source, c.offset, c.fingerprint],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn session(&self, provider: Provider, id: &str) -> Result<Option<Session>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT parent_id, project FROM sessions WHERE provider = ?1 AND id = ?2",
                params![provider.as_str(), id],
                |row| {
                    Ok(Session {
                        provider,
                        id: id.to_owned(),
                        parent_id: row.get(0)?,
                        project: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Events of one session, oldest first.
    pub fn events(&self, provider: Provider, session_id: &str) -> Result<Vec<UsageEvent>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, occurred_at_ms, model, input, cache_read, cache_write_5m,
                    cache_write_1h, cache_write_other, output, reasoning
             FROM usage_events WHERE provider = ?1 AND session_id = ?2
             ORDER BY occurred_at_ms, id",
        )?;
        let read = |row: &Row<'_>| {
            Ok(UsageEvent {
                provider,
                id: row.get(0)?,
                session_id: session_id.to_owned(),
                occurred_at: Timestamp(row.get(1)?),
                model: row.get(2)?,
                tokens: TokenUsage {
                    input: row.get(3)?,
                    cache_read: row.get(4)?,
                    cache_write_5m: row.get(5)?,
                    cache_write_1h: row.get(6)?,
                    cache_write_other: row.get(7)?,
                    output: row.get(8)?,
                    reasoning: row.get(9)?,
                },
            })
        };
        let events = statement
            .query_map(params![provider.as_str(), session_id], read)?
            .collect::<Result<_, _>>()?;
        Ok(events)
    }

    pub fn checkpoint(
        &self,
        provider: Provider,
        source: &str,
    ) -> Result<Option<Checkpoint>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT byte_offset, fingerprint FROM checkpoints
                 WHERE provider = ?1 AND source = ?2",
                params![provider.as_str(), source],
                |row| {
                    Ok(Checkpoint {
                        provider,
                        source: source.to_owned(),
                        offset: row.get(0)?,
                        fingerprint: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }
}

fn migrate(connection: &mut Connection) -> Result<(), Error> {
    // The version is read inside the write lock so that two processes cannot both migrate.
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found: i64 = transaction.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let supported = MIGRATIONS.len() as i64;
    if !(0..=supported).contains(&found) {
        return Err(Error::UnsupportedSchema { found, supported });
    }
    for migration in &MIGRATIONS[found as usize..] {
        transaction.execute_batch(migration)?;
    }
    transaction.pragma_update(None, "user_version", supported)?;
    transaction.commit()?;
    Ok(())
}
