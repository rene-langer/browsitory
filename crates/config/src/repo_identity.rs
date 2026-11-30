use std::path::{Path, PathBuf};

use crate::ConfigError;

pub fn canonicalize_repo_paths_at(
    _config_file: &Path,
    _canonical: impl FnMut(&Path) -> Option<PathBuf>,
) -> Result<bool, ConfigError> {
    unimplemented!("#230")
}

pub fn rename_repo_path_at(
    _config_file: &Path,
    _from: &Path,
    _to: &Path,
) -> Result<(), ConfigError> {
    unimplemented!("#230")
}
