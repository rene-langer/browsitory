# Archive export plan (#1303)

Spec: `docs/superpowers/specs/2026-12-04-archive-export-design.md`. Tests first, each in its own
commit before the code, with the red run quoted.

1. **Dependencies.** `tar` (default features off), `flate2`, `zip` (default features off,
   `deflate-flate2`) in `git-core`; all three are already in `Cargo.lock` through
   `tauri-plugin-updater`. Check `cargo deny check licenses`, add `docs/LICENSE_COMPLIANCE.md`
   rows, regenerate `THIRD_PARTY_NOTICES.md`. Stop and report if any licence is off the list.
2. **git-core tests** (`crates/git-core/tests/archive.rs`, `require_tool("git")`): each builds a
   repository, runs `git archive` and `write_archive` and compares the entry lists (path, kind:
   folder / file / executable / symlink, symlink target, contents; tar mode, uid/gid, mtime):
   - whole tree, zip and tar.gz, with a prefix, executables, a symlink, nested folders;
   - a folder (`-- a/b`): parent folder entries, then its contents;
   - `export-ignore` from the root and a subfolder `.gitattributes`, a `-export-ignore`
     override, a folder pattern with trailing `/`, `**`, `info/attributes`; attributes in the
     work tree or index that the commit doesn't have are not read;
   - a submodule: an empty folder entry;
   - a long path (over 100 bytes) in tar;
   - tar's `pax_global_header` read by `git get-tar-commit-id`; the zip comment is the id;
   - documented differences pinned: `export-subst` and `eol=crlf` files as stored;
   - an existing destination is replaced only on success: a failing export (unknown commit)
     leaves it as it was and leaves no temporary file; a folder destination is refused;
   - the format follows the extension (`.tgz` with Zip requested writes tar.gz) and no
     extension is appended;
   - progress: the last report is `total` of `total`, the file count.
3. **git-core implementation** (`archive.rs`): attribute matcher (`archive/attributes.rs`,
   reusing `wildmatch`), entry walk, tar and zip writers, temp file + persist.
4. **repo-service:** `WorkerHandle` carries the git folder; `export_archive` opens its own
   repository; `ArchiveRequestDto`, `ArchiveFormatDto`, `ArchiveOutcomeDto`,
   `ArchiveProgressDto` in `wire.rs`. Worker test: exporting while the worker is busy.
5. **Transports:** Tauri `export_archive` (dialog, `off_runtime`, `archive-progress` events);
   sidecar `write_archive` (host-only, `free` lane, `archiveProgress` notifications); extension
   host native `export_archive`. Regenerate the method lists, DTO files and wire snapshots.
6. **Frontend tests then code:** `RepoClient.exportArchive` / `subscribeArchiveProgress` in both
   clients (transport parity), `ExportArchiveDialog` (defaults, prefix, format, progress, cancel
   of the save dialog, error), the menu entries (commit, tag, folder in All files) and the
   palette command.
7. **Docs:** guide section (`docs/guide/files-at-a-commit.md` plus the commit / tag menu pages),
   ARCHITECTURE note, changelog fragment `changelog.d/1303-archive-export.md`.
