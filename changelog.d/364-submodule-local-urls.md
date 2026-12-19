### Submodules from local folders

- Fixed: like git since 2.38.1, a submodule whose URL is a folder on this computer (a path, a
  `file://` URL, or a relative URL against a remote that is a folder) is no longer cloned or
  fetched by Update, Add submodule or a clone with submodules unless `protocol.file.allow` (or
  `protocol.allow`) is `always` in your git config: "transport 'file' not allowed". The setting
  is read where git reads it: your own config for a clone, the submodule's for a fetch into it.
  A pull with `submodule.recurse` still fetches into a checked-out submodule, as `git pull`
  does.
- Changed: Sync copies a `file://` URL as `git submodule sync` does; Update and Add submodule
  accept one when your git config allows local folders, as git does.
- Internal: `@types/node` is back on Node 24 for `extension/` and `extension/e2e/`, which run in
  VS Code's extension host (Node 24), and Renovate keeps it there (#364).
