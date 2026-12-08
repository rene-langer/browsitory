### Remotes and transfers

- Fixed: Pull with rebase after the upstream was force-pushed replayed the old upstream's
  commits too, which then conflicted or came back as duplicates; it now replays from the fork
  point, as `git pull --rebase` does, also with `pull.rebase=merges` (#1400).
- Fixed: a branch whose remote stores its branches elsewhere (a custom fetch refspec) showed no
  ahead/behind, was marked as gone (and offered by Clean up branches), and Pull failed; a branch
  tracking a local branch (`branch.<name>.remote = .`) showed no ahead/behind and Pull failed.
  The upstream is now found as git finds it (#1407).
- Added: fetch, pull, push, clone and submodule updates send the headers `http.extraHeader`
  and `http.<url>.extraHeader` set, so header-based authentication (Azure DevOps, CI tokens)
  works (#1405).
- Fixed: Fetch all and the background fetch fetched remotes marked
  `remote.<name>.skipFetchAll` (#1408).
- Fixed: Pull with `pull.rebase=merges` took the committer from `user.name`/`user.email` only,
  ignoring `committer.*`, the `GIT_COMMITTER_*` variables and includes picked by remote URL
  (#1372).
- Fixed: the proxy, certificate, push, pull, fetch, commit template, hooks folder and other
  settings Browsitory reads now come from files that `includeIf "hasconfig:remote.*.url:…"`
  includes, as in git (#1373).
