//! Whether the repository's own programs may run: false in an untrusted VSCode workspace
//! (Restricted Mode). The VSCode sidecar sets it from the extension host's
//! `vscode.workspace.isTrusted`; the desktop app has no workspace trust and never clears it.
//!
//! One value is shared by the registry and every worker it spawns, so granting trust while
//! repositories are open reaches them all at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct WorkspaceTrust(Arc<AtomicBool>);

impl Default for WorkspaceTrust {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }
}

impl WorkspaceTrust {
    /// A workspace in Restricted Mode, until `set_trusted(true)`.
    pub fn restricted() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn is_trusted(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    pub fn set_trusted(&self, trusted: bool) {
        self.0.store(trusted, Ordering::SeqCst);
    }
}
