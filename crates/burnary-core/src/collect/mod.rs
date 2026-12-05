//! Passive collection from the session logs of observed tools. Files are only ever read.
//!
//! A log that changed since the last pass is read again from the start: the store ignores
//! what it already knows. This keeps collectors stateless and handles rotation and rewrites.

pub mod claude;
pub mod codex;
mod import;

pub use import::{Progress, Source, SourceReport, Summary, import};

use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::model::{Batch, Checkpoint, Provider, Timestamp};
use crate::store::{self, Store};

/// Outcome of one collection pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub files_read: usize,
    pub files_unchanged: usize,
    /// Files or directories that could not be read.
    pub unreadable: usize,
    /// Complete lines that could not be understood.
    pub invalid_lines: usize,
}

#[derive(Debug)]
pub enum Error {
    /// The log directory cannot be read: usage is unknown, not zero.
    Unavailable(io::Error),
    Store(store::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(error) => write!(f, "session logs unavailable: {error}"),
            Self::Store(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unavailable(error) => Some(error),
            Self::Store(error) => Some(error),
        }
    }
}

impl From<store::Error> for Error {
    fn from(error: store::Error) -> Self {
        Self::Store(error)
    }
}

/// Turns the lines of one log into a batch.
trait Parser: Default {
    /// Returns `false` if the line cannot be understood.
    fn line(&mut self, line: &[u8]) -> bool;
    fn finish(self) -> Batch;
}

fn run<P: Parser>(store: &mut Store, provider: Provider, root: &Path) -> Result<Report, Error> {
    let (files, mut report) = list(root).map_err(Error::Unavailable)?;
    for path in files {
        collect_file::<P>(store, provider, &path, &mut report)?;
    }
    Ok(report)
}

/// Lists the logs under `root`. The report only counts what could not be listed.
fn list(root: &Path) -> io::Result<(Vec<PathBuf>, Report)> {
    let mut report = Report::default();
    let mut files = Vec::new();
    walk(fs::read_dir(root)?, &mut files, &mut report);
    files.sort();
    Ok((files, report))
}

/// Reads one log if it changed, and commits its data with its checkpoint.
fn collect_file<P: Parser>(
    store: &mut Store,
    provider: Provider,
    path: &Path,
    report: &mut Report,
) -> Result<(), store::Error> {
    let source = path.to_string_lossy().into_owned();
    let Ok(fingerprint) = fingerprint(path) else {
        report.unreadable += 1;
        return Ok(());
    };
    let known = store.checkpoint(provider, &source)?;
    if known.is_some_and(|c| c.fingerprint.as_ref() == Some(&fingerprint)) {
        report.files_unchanged += 1;
        return Ok(());
    }
    let mut parser = P::default();
    let Ok((offset, invalid)) = read_lines(path, &mut parser) else {
        report.unreadable += 1;
        return Ok(());
    };
    let mut batch = parser.finish();
    batch.checkpoint = Some(Checkpoint {
        provider,
        source,
        offset,
        fingerprint: Some(fingerprint),
    });
    store.apply(&batch)?;
    report.files_read += 1;
    report.invalid_lines += invalid;
    Ok(())
}

/// Lists `.jsonl` files. Symbolic links are not followed.
fn walk(entries: fs::ReadDir, files: &mut Vec<PathBuf>, report: &mut Report) {
    for entry in entries {
        let Ok((path, kind)) = entry.and_then(|e| Ok((e.path(), e.file_type()?))) else {
            report.unreadable += 1;
            continue;
        };
        if kind.is_dir() {
            match fs::read_dir(&path) {
                Ok(entries) => walk(entries, files, report),
                Err(_) => report.unreadable += 1,
            }
        } else if kind.is_file() && is_log(&path) {
            files.push(path);
        }
    }
}

/// Codex compresses older logs with Zstandard.
fn is_log(path: &Path) -> bool {
    let name = path.to_string_lossy();
    name.ends_with(".jsonl") || name.ends_with(".jsonl.zst")
}

/// Taken before reading, so that data appended during a read is picked up next time.
fn fingerprint(path: &Path) -> io::Result<String> {
    let metadata = fs::metadata(path)?;
    let modified = metadata.modified()?.duration_since(UNIX_EPOCH);
    let nanos = modified.map_or(0, |d| d.as_nanos());
    Ok(format!("{}:{nanos}", metadata.len()))
}

/// Feeds complete lines to the parser. Returns the number of bytes consumed, after
/// decompression, and of invalid lines.
///
/// In a plain log, a last line without a newline is still being written and is left for later.
/// A compressed log is finished, so its last line is read.
fn read_lines(path: &Path, parser: &mut impl Parser) -> io::Result<(u64, usize)> {
    let file = File::open(path)?;
    let compressed = path.extension().is_some_and(|e| e == "zst");
    let mut reader: Box<dyn BufRead> = if compressed {
        Box::new(BufReader::new(zstd::Decoder::new(file)?))
    } else {
        Box::new(BufReader::new(file))
    };
    let mut line = Vec::new();
    let (mut offset, mut invalid) = (0, 0);
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line)?;
        if read == 0 || (!compressed && line.last() != Some(&b'\n')) {
            return Ok((offset, invalid));
        }
        offset += read as u64;
        if !line.trim_ascii().is_empty() && !parser.line(&line) {
            invalid += 1;
        }
    }
}

fn parse_timestamp(text: &str) -> Option<Timestamp> {
    let instant = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    i64::try_from(instant.unix_timestamp_nanos() / 1_000_000)
        .ok()
        .map(Timestamp)
}
