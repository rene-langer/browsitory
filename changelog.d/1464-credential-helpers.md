### HTTPS sign-in through git's credential helpers

- Added: an HTTPS remote without a token saved in Browsitory signs in through the credential
  helpers your git config names, as `git push` does in the terminal: Git Credential Manager,
  `osxkeychain`, `libsecret`, `gh auth setup-git` and others, for fetch, pull, push, clone and
  submodules. `credential.helper`, `credential.<url>.helper`, `credential.useHttpPath`, chains
  of helpers and an empty value that drops the ones before it work as in git; the server taking
  or refusing the credential is passed back to the helpers (`store`, `erase`). A token saved in
  Browsitory still comes first. Helpers come only from your global, XDG or system config and
  git's `GIT_CONFIG_COUNT` variables, never from a repository's own config; the background fetch
  asks only helpers that already ran for a transfer you started, and asks them not to prompt
  (#1464).
