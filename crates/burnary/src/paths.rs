//! Default locations. Burnary's own configuration comes later (BUR-008).

use std::ffi::OsString;
use std::fs::{DirBuilder, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use burnary_core::collect::Source;
use burnary_core::model::Provider;

pub struct Environment {
    home: PathBuf,
    codex_home: Option<OsString>,
    claude_config: Option<OsString>,
    data_home: Option<OsString>,
}

impl Environment {
    pub fn read() -> io::Result<Self> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        let home = var("HOME").ok_or_else(|| io::Error::other("HOME is not set"))?;
        Ok(Self {
            home: home.into(),
            codex_home: var("CODEX_HOME"),
            claude_config: var("CLAUDE_CONFIG_DIR"),
            data_home: var("XDG_DATA_HOME"),
        })
    }

    fn or_home(&self, value: &Option<OsString>, default: &str) -> PathBuf {
        value
            .as_ref()
            .map_or_else(|| self.home.join(default), PathBuf::from)
    }

    pub fn database(&self) -> PathBuf {
        let default = if cfg!(target_os = "macos") {
            "Library/Application Support"
        } else {
            ".local/share"
        };
        // The XDG specification ignores relative values.
        let data = self
            .data_home
            .as_ref()
            .filter(|v| Path::new(v).is_absolute());
        let data = data.map_or_else(|| self.home.join(default), PathBuf::from);
        data.join("burnary/burnary.db")
    }

    /// Log directories of the observed tools, following their own environment variables.
    pub fn sources(&self) -> Vec<Source> {
        let codex = self.or_home(&self.codex_home, ".codex");
        let claude = self.or_home(&self.claude_config, ".claude");
        let source = |provider, root| Source { provider, root };
        let mut sources = vec![
            source(Provider::ClaudeCode, claude.join("projects")),
            source(Provider::Codex, codex.join("sessions")),
        ];
        // Only exists once a session has been archived.
        let archived = codex.join("archived_sessions");
        if archived.exists() {
            sources.push(source(Provider::Codex, archived));
        }
        sources
    }
}

/// Creates the database and its directory readable by their owner only: they reveal
/// project paths. Existing permissions are left as they are.
pub fn create_private(database: &Path) -> io::Result<()> {
    if let Some(directory) = database.parent() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
    }
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(database)
    {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}
