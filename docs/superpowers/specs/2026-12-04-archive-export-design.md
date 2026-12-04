# Export a commit or tag as an archive (#1303)

## Goal

**Export as archive…** writes a commit's tree (or one folder of it) to a `.zip` or `.tar.gz`
file the user picks, like `git archive`, from the commit menu, the tag menu, the command palette
and a folder's menu in a commit's **All files** tree.

## What the archive holds (`git_core::archive`)

The reference is `git archive --format=zip|tar.gz [--prefix=<p>] <commit> [-- <folder>]`:

- Entries in tree order: a folder entry (`dir/`) before its contents, files, executables,
  symlinks. With a folder, its parent folders' entries come first (`a/`, `a/b/`), then its
  contents, as git does for a pathspec. A submodule (gitlink) is an empty folder entry: git
  doesn't recurse into submodules either.
- An optional prefix folder (`name/`, a trailing `/` added when missing) in front of every
  path, with its own folder entry first, as `--prefix` does.
- tar: ustar entries owned by `root/root` (uid/gid 0), git's modes with its default
  `tar.umask` 002 (files 0664, executables and folders 0775, symlinks 0777 with their target),
  the committer time as every entry's mtime, and a `pax_global_header` whose `comment` is the
  commit id (what `git get-tar-commit-id` reads). Long paths and link targets use the `tar`
  crate's GNU long-name entries where git writes pax headers; both read back the same.
  Gzip level 6, git's default.
- zip: deflate (level 6), the executable bit and symlinks as Unix modes in the external
  attributes, folder entries, the commit id as the archive comment, and the committer time as
  the DOS time (in the committer's own time zone, so the archive doesn't depend on the
  machine's zone) plus the UTC "UT" extra field git also writes. Zip64 only for a file of 4 GiB
  or more.
- `export-ignore`: honoured, read like `git archive` reads attributes: the `.gitattributes`
  files *in the exported commit* (never the work tree's or the index's), `$GIT_DIR/info/attributes`
  and the global attributes file (`core.attributesFile`, else `$XDG_CONFIG_HOME/git/attributes`
  or `~/.config/git/attributes`). A matched folder drops everything in it; a folder whose
  contents are all ignored keeps its own entry, as in git. Patterns follow gitattributes
  (no `!` patterns, a trailing `/` matches folders only, a pattern without `/` matches the
  name at any depth below its file's folder, `core.ignoreCase`).
- Not supported, documented: `export-subst` (the file is written as stored, `$Format:…$` not
  expanded), attribute macros (`[attr]`), the system attributes file, `tar.umask`, and the
  working-tree conversions `git archive` applies (`text`/`eol`/`core.autocrlf` line endings,
  `ident`, `filter` smudge such as Git LFS): blobs go in as stored, as the issue asks.
  So the archive equals `git archive`'s when no such attribute applies.

Streaming: the entry list (paths, ids, modes) is collected first, for the count; then one blob
at a time is read and written through a buffered file writer. The archive is never held in
memory.

Writing: to a temporary file next to the destination, renamed onto it only when complete; a
failed or cut-off export leaves an existing file as it was and removes its temporary file.
The destination is used exactly as picked: no extension is appended (the save dialog asked
about replacing *that* path; appending one would replace another file silently). The format
follows the picked name's extension (`.zip`; `.tar.gz`/`.tgz`), else the format chosen in the
dialog. A folder at the destination is refused.

## Off the worker's hot path, with progress

The export only reads objects, so it doesn't go through the repository's worker: the worker
handle carries its git folder (captured at spawn, like the work tree root), and the export opens
a `Repository` of its own on the calling thread (`WorkerHandle::export_archive`, no round trip).
The desktop app runs it with `off_runtime` (not behind the repository's gates), the sidecar on
the `free` lane. Progress (`done`/`total` files, at most every 100 ms and at the end) goes out
as the `archive-progress` Tauri event / `archiveProgress` sidecar notification
(`ArchiveProgressDto`, keyed by an operation id the frontend picks).

## Hosts

- Desktop: `export_archive(repoPath, request)` shows the save dialog (zip and tar.gz filters,
  the suggested name), then writes; `null` when cancelled.
- VSCode: `export_archive` is answered by the extension host (VSCode's save dialog), which then
  calls the host-only sidecar method `write_archive` with the picked absolute path.
- Both dialogs ask before replacing an existing file.

## Frontend

`AppState.dialog` kind `exportArchive` (`commitId`, a `label` for the file name, `path` for a
folder or `null`), opened by the commit menu (**Export as archive…**, export group), the tag
menu, the palette (**Export commit as archive…** for the selected commit) and a folder's menu in
**All files** (**Export folder as archive…**). The dialog: format (zip / tar.gz), a "Folder in
the archive" field prefilled with `<repo>-<label>/` (empty: none), **Export…**. While the export
runs the dialog shows `n of m files`; when it ends it closes and a notice names the file.
The suggested name is `<repo>-<label>[-<folder>].<ext>`; the label is the tag name, else the
short id.
