use crate::credentials::{CredentialService, CredentialStore, RemoteCredentialProvider};
use crate::wire::ErrorDto;
use std::sync::mpsc::Sender;

use git_core::submodule::{AddSubmoduleOptions, SubmoduleInfo};

use super::{Command, ReadHandle, WorkerHandle};

pub(super) fn list(repo: &git2::Repository, reply: Sender<Result<Vec<SubmoduleInfo>, ErrorDto>>) {
    let result = git_core::submodule::list_submodules(repo).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn init(repo: &git2::Repository, path: String, reply: Sender<Result<(), ErrorDto>>) {
    let result = git_core::submodule::init_submodule(repo, &path).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn update(
    repo: &git2::Repository,
    path: String,
    recursive: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result =
        git_core::submodule::update_submodule(repo, &path, recursive).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

/// The clone authenticates as a clone without a typed token does: the SSH agent for SSH URLs,
/// none for HTTPS (a public repository; a private one fails as missing a credential).
pub(super) fn add<S: CredentialStore>(
    repo: &git2::Repository,
    credentials: &CredentialService<S>,
    url: String,
    path: String,
    branch: Option<String>,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let options = AddSubmoduleOptions { url, path, branch };
    let mut provider = RemoteCredentialProvider::new(credentials, None);
    let result = git_core::submodule::add_submodule(repo, &options, &mut provider)
        .map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn sync(repo: &git2::Repository, recursive: bool, reply: Sender<Result<(), ErrorDto>>) {
    let result =
        git_core::submodule::sync_submodules(repo, recursive).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn init_all(
    repo: &git2::Repository,
    recursive: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result =
        git_core::submodule::init_all_submodules(repo, recursive).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

pub(super) fn update_all(
    repo: &git2::Repository,
    recursive: bool,
    reply: Sender<Result<(), ErrorDto>>,
) {
    let result =
        git_core::submodule::update_all_submodules(repo, recursive).map_err(ErrorDto::from_error);
    let _ = reply.send(result);
}

impl WorkerHandle {
    pub fn init_submodule(&self, path: String) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::InitSubmodule {
            path,
            reply: reply_tx,
        })
    }

    pub fn update_submodule(&self, path: String, recursive: bool) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::UpdateSubmodule {
            path,
            recursive,
            reply: reply_tx,
        })
    }

    pub fn add_submodule(
        &self,
        url: String,
        path: String,
        branch: Option<String>,
    ) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::AddSubmodule {
            url,
            path,
            branch,
            reply: reply_tx,
        })
    }

    pub fn sync_submodules(&self, recursive: bool) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::SyncSubmodules {
            recursive,
            reply: reply_tx,
        })
    }

    pub fn init_all_submodules(&self, recursive: bool) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::InitAllSubmodules {
            recursive,
            reply: reply_tx,
        })
    }

    pub fn update_all_submodules(&self, recursive: bool) -> Result<(), ErrorDto> {
        self.request(|reply_tx| Command::UpdateAllSubmodules {
            recursive,
            reply: reply_tx,
        })
    }
}

impl ReadHandle {
    pub fn list_submodules(&self) -> Result<Vec<SubmoduleInfo>, ErrorDto> {
        self.read(|reply_tx| Command::ListSubmodules { reply: reply_tx })
    }
}
