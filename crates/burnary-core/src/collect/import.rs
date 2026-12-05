//! Import of the whole history of several sources, with progress and interruption.
//!
//! Each file is committed with its checkpoint, so an interrupted import resumes where it
//! stopped by simply running again.

use std::fs;
use std::io;
use std::ops::ControlFlow;
use std::path::PathBuf;

use super::claude::Claude;
use super::codex::Codex;
use super::{Report, collect_file, list};
use crate::model::Provider;
use crate::store::{self, Store};

/// A directory of logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub provider: Provider,
    pub root: PathBuf,
}

/// Advancement over all sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Debug)]
pub struct SourceReport {
    pub source: Source,
    /// An error means the usage of this source is unknown, not zero.
    pub outcome: io::Result<Report>,
}

#[derive(Debug)]
pub struct Summary {
    /// One entry per requested source, in order.
    pub sources: Vec<SourceReport>,
    /// The caller stopped the import: reports are partial.
    pub interrupted: bool,
}

/// Imports every source. `on_progress` is called before the first file and after each one;
/// returning [`ControlFlow::Break`] stops the import between two files.
///
/// An unavailable source does not stop the others. A database error does.
pub fn import(
    store: &mut Store,
    sources: &[Source],
    mut on_progress: impl FnMut(Progress) -> ControlFlow<()>,
) -> Result<Summary, store::Error> {
    let mut reports = Vec::new();
    let mut files = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        let outcome = list(&source.root).map(|(found, report)| {
            files.extend(found.into_iter().map(|path| {
                let size = fs::metadata(&path).map_or(0, |m| m.len());
                (index, path, size)
            }));
            report
        });
        reports.push(SourceReport {
            source: source.clone(),
            outcome,
        });
    }

    let mut progress = Progress {
        files_done: 0,
        files_total: files.len(),
        bytes_done: 0,
        bytes_total: files.iter().map(|(_, _, size)| size).sum(),
    };
    let mut flow = on_progress(progress);
    for (index, path, size) in files {
        if flow.is_break() {
            break;
        }
        let provider = sources[index].provider;
        // Only listed sources have files.
        if let Ok(report) = &mut reports[index].outcome {
            match provider {
                Provider::ClaudeCode => {
                    collect_file::<Claude>(store, provider, &path, report)?;
                }
                Provider::Codex => collect_file::<Codex>(store, provider, &path, report)?,
            }
        }
        progress.files_done += 1;
        progress.bytes_done += size;
        flow = on_progress(progress);
    }

    Ok(Summary {
        sources: reports,
        interrupted: progress.files_done < progress.files_total,
    })
}
