# Architecture

## Crate/package layout

```
browsitory/
├── crates/
│   ├── git-core/        # git2-based service layer, UI-agnostic, unit-tested headlessly
│   ├── config/          # repo registry + preferences: recent-repos list, backed by TOML
│   ├── repo-service/    # transport-agnostic worker threads, credentials, forge/PR API access,
│   │                    #   and the wire DTOs both transports send (`wire`)
│   ├── tauri-app/        # thin Tauri command adapter over repo-service
│   └── vscode-sidecar/  # JSON-RPC-over-stdio adapter over repo-service, for the VSCode extension
├── extension/             # VSCode extension host, webview security, and sidecar lifecycle
└── frontend/              # React + TypeScript + Vite, shared by Tauri and the VSCode webview
```

`vscode-sidecar` is `tauri-app`'s sibling for the VSCode extension target: a standalone binary
speaking line-delimited JSON-RPC 2.0 over stdio instead of Tauri's IPC. It wires every
`RepoClient` method except the VSCode-native ones (`pickRepoFolder`, `getAppVersion`,
`getLastSeenVersion`, `setLastSeenVersion`, `openExternalUrl`, `logFrontendError`, and the
external-tool launchers `openInEditor`, `revealInFileManager`, `openTerminal`, `openDiffTool`,
`openMergeTool`), which the `extension/` host
implements directly against VSCode APIs instead of round-tripping through the sidecar — see
`docs/superpowers/specs/2026-08-30-vscode-extension-design.md`'s "VSCode-native integrations"
section. Transfer progress (`subscribeTransferProgress`) rides the same JSON-RPC connection as
everything else, as server-initiated notifications (`crates/vscode-sidecar/src/dispatch/remote.rs`'s
`spawn_progress_relay`) rather than request/response calls. Target-specific VSIX packages each
bundle the `extension/` host, the `frontend/dist-vscode` webview bundle, and exactly one matching
sidecar binary.

Dependency direction: `tauri-app` → `repo-service` ← `vscode-sidecar`, `repo-service` →
`git-core`, `config`, and `config` → `git-core` (for the limits both enforce, such as
`MAX_CONTEXT_LINES`). Neither transport depends on the other.

### Wire DTOs

The JSON shapes both transports send and receive are defined once, in `repo_service::wire`
(`crates/repo-service/src/wire.rs`): about 70 DTOs, their `From` impls to and from the
`git-core`, `config` and `repo-service` types, the transfer and hook event payloads
(`transfer_progress_dto`, `hook_progress_dto`), and the error envelope every failed request
answers (`ErrorDto`, see "Error handling"). The Tauri commands and the sidecar handlers
both map through these, so a mapping can't drift between the two. Only transport-specific types
stay in the transport crates:

- `tauri-app`: the clone and init types (`clone.rs`: `CloneRequestDto`, `HttpsInputDto`,
  `CloneOutcomeDto`, `CloneErrorDto`; the VSCode extension has no clone), `MergeToolOutcomeDto`
  (VSCode uses its own merge editor), the Tauri event names, and `list_open_repos`'s
  `(entries, activePath)` tuple.
- `vscode-sidecar`: `FileVersionDto` and `read_file_version`'s `{ text }` (extension host
  only), and every method's params struct. In VSCode, `list_open_repos` and
  `persist_open_repos` never reach the sidecar: the extension host answers them (#1128, see
  "VSCode host and sidecar lifecycle").

A wire field that holds one of a fixed set of names carries the enum itself, never a string:
the `git-core` enums (`StatusKind`, `DiffLineOrigin`, `TransferOperation`, `TransferErrorKind`,
`OperationKind`, `TerminalRebaseKind`, `SequenceKind`, `RebaseDivergence`) and
`repo-service`'s `HookSource` derive `Serialize` themselves and go on the wire as their variant
names. Where the payload adds names of its own, `wire.rs` has a small enum
(`TransferProgressPhaseDto`: `TransferPhase` plus `Starting`, `RemoteFailed`, `Completed`,
`Failed`; `HookProgressPhaseDto`).

Each transport keeps its own serialization path: Tauri sends `serde_json::to_string` of the
value (fields in declaration order); the sidecar goes through `serde_json::Value` (fields
sorted). The wire snapshots in "Testing strategy" pin both.

### VSCode host and sidecar lifecycle

One `SidecarBridge` belongs to each open Browsitory webview panel. The host handles the
VSCode-native methods above itself; all repository/config/credential requests keep their
original JSON-RPC id and are forwarded one-per-line to one lazily spawned sidecar. Valid sidecar
responses remove their ids from the pending set before being relayed unchanged.

The bridge state machine is `idle` → `running` → `reconnecting` or `failed`. Process `exit` or
`error` and stdin write failure detach the old process, reject every unresolved id with JSON-RPC
code `-32001`, and emit one id-less `transportStatus` notification carrying the same diagnostic.
Requests are never retained for replay, because repository methods include mutations whose
completion is unknowable after transport loss. A later repository request makes one fresh spawn
attempt; a synchronous spawn failure moves to `failed`, rejects that request, and waits for a
later user retry rather than scheduling background restarts. A sidecar that exits before it
wrote anything to stdout, with something on stderr, couldn't start on this machine (#1465: a C
library too old for it, a broken install): the bridge moves to `failed` with "Browsitory sidecar
couldn't start (exited with code N): <stderr, on one line, its first 1000 characters>. Close and
reopen the Browsitory panel to try again." and answers every later request with that message
instead of spawning again, until the panel (and its bridge) is closed. One that exits without a
word on stderr, or after it answered, is restarted as before. The linux-x64 sidecar is a static
musl build, so no glibc version is needed (see `docs/RELEASING.md`). Panel closure and extension
deactivation dispose the webview listener and bridge and drain pending ids. A live child's stdin
is ended rather than the child killed (#961): the sidecar then lets its running request threads
finish before it exits, since one cut off in a libgit2 write leaves `.git/index.lock` behind. The
bridge kills it only if it is still running after `SIDECAR_EXIT_GRACE_MS` (5 s). When the
extension host itself goes away (a window reload or close, quitting VSCode), stdin ends and
nothing reads stdout any more (#1129): a failed answer write only marks the reader gone (later
answers are skipped), so the other requests still finish, and the sidecar bounds its own wait
after stdin ends to the same 5 s (`EXIT_GRACE` in `main.rs`) and then exits, because the host's
kill timer died with the host.

**Open tabs per window (#1128, owner decision).** The desktop app keeps its open tabs in
`config.toml` (`open_repos`, `active_repo`). In VSCode each window keeps its own, in the
extension's `workspaceState` under `openRepos` (`extension/src/openRepos.ts`): the host answers
`list_open_repos` and `persist_open_repos` itself (both in `NATIVE_METHODS`, the sidecar has no
such methods), so neither another VSCode window nor the desktop app sees or overwrites them.
After a sidecar restart the bridge sends `open_repo` for each repository of that state before
the request that started it. A window with no saved state (a new one, or the first start after
0.18.0; nothing is migrated from `config.toml`, whose list is the desktop app's) restores no
tabs; **Browsitory: Open** then opens the workspace's repositories. Recent and pinned
repositories, workspaces and every setting stay shared in `config.toml`. The webview's
watchers live in the sidecar, so after a transport loss `useRepoWatch` starts its watcher again
on each `transportStatus` notification (#1130); until it answers, the checks poll.

**Host requests and notifications (#677, #678, #679, #759).** The extension host asks the
webview to open repositories, show a file's or lines' history or its blame at HEAD (#1322,
`FileBlamePane` in place of the diff pane, closed by a picked row or a compare; the desktop
palette's "Blame of current file", #1340, opens it too, for the current diff's file at the
selected commit, or at HEAD in the working tree, and not in a compare), show a folder's
history (#1353, the Explorer's folders: the desktop's `path:` search; a repository's root folder
sends `openRepositories`) or a working tree file (#1353, Source Control's changes:
`UncommittedDiffPane`'s `fileRequest` makes it current in the group it was clicked in, read from
the Git extension's undeclared `resourceGroupType`, 1 being the index), select a
commit (from the Timeline view, through `useGoTo` like Go to), or run a global shortcut with an id-less
`hostRequest` notification (`extension/src/hostRequests.ts`; `RepoClient.subscribeHostRequests`
on the frontend). The extension never imports from `frontend/`, so it keeps its own copies of
`HostRequest`, `DiffSource` and `OpenRepos`; `extension/src/frontendTypes.contract.test.ts` compares them with
`RepoClient.ts`'s and fails when they drift (#1059). It holds them until the webview sends `hostReady`, which `useHostRequests`
causes once the restored tabs are open, so a request's tab isn't replaced by the restore. The
webview also sends `webviewFocus`, which sets the `browsitory.webviewFocused` context key. Both
are handled in `extension.ts` and never reach the bridge or the sidecar. VSCode hands every key
pressed in a webview to its own keybindings, even when the page prevents the default, so the
global shortcuts VSCode binds itself (`vscodeKeybinding` in `frontend/src/lib/keybindings.ts`)
are contributed as hidden `browsitory.shortcut.<id>` commands with keybindings for
`activeWebviewPanelId == 'browsitory' && browsitory.webviewFocused`. The webview leaves those
keys alone in VSCode (`data-host="vscode"`) and runs the shortcut when the request arrives.
`frontend/src/lib/vscodeKeybindings.ts` derives the contributions from `GLOBAL_SHORTCUTS`, and
its test keeps `extension/package.json` equal to them. A `WebviewPanelSerializer` brings the
panel back after a reload.

**Commit hover link (#781).** `extension/src/gitHover.ts` registers a history item details
provider with VSCode's Git extension (`getAPI(1).registerSourceControlHistoryItemDetailsProvider`,
stable API since before the `engines` minimum, no proposed API). Its `provideHoverCommands`
answers "Show in Browsitory" with the repository's root as argument; the Git extension appends the
commit's hash and shows the link in the inline blame, Timeline and Source Control Graph hovers.
The command (`browsitory.showHoverCommit`, not contributed) sends the `showCommit` host request.
The Git extension (1.147) shows the commands of only the first provider that returns any, so
for a repository with a GitHub remote the built-in GitHub extension's "Open on GitHub" wins, and
it adds no provider commands for unpublished commits. A provider registered before another
extension's would hide that one's links, so `browsitory.gitHover.enabled` turns ours off. The
menus that would fit better (`scm/historyItem/context`) are proposed API.

**File drops in VSCode (#818).** VSCode hands a drag from its Explorer (and other workbench views)
over a webview to its editor drop overlay, setting the webview's `pointer-events: none`, unless
Shift is held. A drag from the file manager reaches the page, and VSCode's own `dragenter`
listener on the content window passes it to the overlay only when the page didn't cancel the
event. So `vscodeRepoClient.subscribeFileDrops` listens on the document in the capture phase and
cancels `dragenter`/`dragover` for drags carrying `Files`, `text/uri-list` or VSCode's
`application/vnd.code.uri-list` (the full list; `text/uri-list` holds only the first URI). An
Explorer drop's URIs go to the host's `resolve_dropped_uris`, which keeps the `file:` URIs of a
local window or the `vscode-remote:` ones of a remote window (`droppedPath` in
`extension/src/hostRequests.ts`) and answers their paths; the patches among them are read with
`read_patch_file` (desktop limits: a patch's name, 64 MB). The webview never gets a file
manager drop's paths, only the files' content: such a drop's `FileDropEvent` carries
`DroppedFile`s, whose patches are read in the page and applied; a folder can't be opened that
way, and the app says to Shift-drag it from the Explorer instead.

**The user's keys (#898).** `frontend/src/lib/keymap.ts` keeps the user's keys on top of the
built-in keymap (the global shortcuts and the merge editor's keys, one namespace for conflicts):
a shortcut gets other keys, a second key, or none. They are kept in `config.toml`'s
`[keybindings]` table with the other Preferences settings (owner decision): each changed
shortcut's id with its keys as names (`"mod+shift+k"`, `"F4"`; `mod` is Cmd on macOS, Ctrl
elsewhere), read and written through `get_keybinding_settings`/`set_keybinding_settings`. The
config crate drops an entry that is no list of strings, and the frontend drops unknown ids and
key names and reserved keys. `main.tsx` connects the desktop client once (`connectKeymap`); a
change made before the saved keys arrive wins. Only the desktop app applies them: the sidecar
answers the same commands, but the VSCode webview never connects, and the generated VSCode
keybindings stay the built-in ones. `keybindings.ts` reads the effective keys wherever it
reads a shortcut's (`chordsFor`, the labels, `matchShortcut`), and components that show keys
re-render through `useKeymap`. Reserved keys (copy, paste, Esc, Tab, Enter, Space, plain arrows,
plain Backspace/Delete/Home/End/PageUp/PageDown, F6, the OS quit/close keys) can't be taken; a
shortcut keeps its own reserved built-in keys, and Ctrl/Cmd+1 … 9 stays fixed. A key that types
a character, and Backspace, Delete, Home, End, PageUp or PageDown with any modifier
(`TEXT_FIELD_KEYS`, #1142), never runs a shortcut from a text field.
No window shortcut runs while the focus is in a dialog, a menu or the palette
(`useWorkspaceShortcuts`, #1117), except the palette's own key, which closes it.

**Window zoom (#1459).** The desktop app zooms its webview as a browser does
(`Webview::set_zoom` through the `set_zoom` command; Tauri's own zoom keys stay off), so icons,
row heights and the graph scale with the text. `lib/zoom.ts` keeps the level (50 to 300 %) in
web storage, and `state/useWindowZoom.ts` applies it at start and on each change and binds the
`zoom-in`/`zoom-out`/`zoom-reset` shortcuts on the window itself, with or without a repository,
in text fields and dialogs too. They are ordinary rebindable shortcuts marked `desktopOnly`:
the VSCode webview never zooms (`setZoom` rejects there) and its shortcut sheet leaves them
out, as VSCode's own zoom scales the panel. Interface size (`data-ui-size`) still sets only
the text size, on top of the zoom.

**VSCode's keys (#900).** In VSCode the keys are rebound in VSCode's own Keyboard Shortcuts
(owner decision); Preferences → Keyboard links there (`open_vscode_keybindings` runs
`workbench.action.openGlobalKeybindings` filtered to `browsitory.shortcut.`). VSCode has no API
for resolved keybindings, so `extension/src/keybindingsFile.ts` reads the user's
`keybindings.json` (JSONC, next to the extension's global storage folder; in a profile, the
profile's file, else the default one) and applies it to the contributed keybindings as VSCode
does: added keys, `-command` removals, and another command's key without a `when` clause winning.
The host sends the result as a `keybindings` host request when a panel starts and whenever the
file changes; `applyHostKeybindings` shows and matches those keys for the VSCode-bound shortcuts
(not saved, not user overrides). A two-step key or a `when` clause it can't evaluate is the
limit: such a key still works in VSCode but isn't shown. In a remote window (WSL, SSH, Dev
Containers) the extension runs in the remote extension host, where the global storage folder is
on the remote machine and the user's `keybindings.json` on the local one; VSCode has no API for
that file, so the webview shows the built-in keys there (#1134, documented in the guide).
The menu entries' `when` clauses are evaluated in the window, where a remote file has the
scheme `vscode-remote` (the remote extension host gets it as `file:`), so they match
`resourceScheme =~ /^(file|vscode-remote)$/` (`manifest.test.ts`).

## Why Tauri + a web frontend, not egui again

A prior pass (see git history on this branch before 2026-08-11) used `egui` for a
single-language, no-webview native UI. It worked, but `egui`'s immediate-mode canvas can't be
embedded in a VSCode webview later — a stated product requirement ("frontend shall be either
the standalone app or a vscode integration"). Tauri packages a plain web frontend as a
standalone app today, and that same frontend becomes the VSCode webview later by adding one
more `RepoClient` implementation — no UI rewrite.

## Why git2 (libgit2 bindings), not gitoxide

`git2` is mature and complete: native interactive rebase primitives, native
merge conflict handling, native stash/cherry-pick, native remote transports. The pure-Rust
alternative (`gitoxide`/`gix`) is a closer license fit (no GPL exception needed at all), but
its write-side operations (merge, rebase) are less mature as of this writing. `git2` is the
pragmatic choice; the libgit2 license deviation is documented, not silently accepted — see
`AGENTS.md`'s License policy section. Because the tests and the "git2 API gotchas" below
characterize libgit2 behaviour, Renovate holds
`git2`/`libgit2-sys` updates for Dependency Dashboard approval (`renovate.json`; see
`AGENTS.md`'s Dependency updates section) — re-check those notes when approving one.

### Process-wide libgit2 settings

`git_core::repo::configure_libgit2()` runs first thing in `main` of both hosts (`tauri-app`,
`vscode-sidecar`), before any repository is opened. It turns off libgit2's strict object hash
verification (`git2::opts::strict_hash_verification(false)`, #840): by default libgit2 hashes
every object it inflates again and compares it with its id, which cost up to two thirds of a
history walk's time on a 130k-commit repository (file history 22 s to 8 s, blame 68 s to
33 s). git checks object hashes in `git fsck` and when it receives objects, not on ordinary
reads; with the check off a corrupted object reads as whatever it inflates to, as in git.
libgit2 still checks the zlib stream and the pack index checksums, and objects the app
writes are still hashed to get their ids. The setting is process-wide (it can't be limited
to one repository or lane). Tests run with libgit2's default unless they call the function
(`crates/git-core/tests/hash_verification.rs`, and the sidecar's
`the_sidecar_reads_objects_without_rehashing_them`, which pins that the binary calls it).

It also sets libgit2's server timeout to `SERVER_TIMEOUT` (120 s,
`git2::opts::set_server_timeout_in_milliseconds`, #1064): a socket read or write on a remote's
connection that gets nothing for that long fails, so a fetch, pull, push or clone whose network
went away without a reset (Wi-Fi changed, a VPN dropped, the laptop slept) ends instead of
waiting forever. Git servers send a keep-alive every 5 s by default while they prepare a pack
or run hooks, so a working transfer never goes that long without a byte. libgit2's socket
stream (HTTP(S) on Linux and macOS under OpenSSL/SecureTransport, `git://`) and libssh2's
session timeout honour it; libgit2's WinHTTP transport (HTTP(S) on Windows) sets WinHTTP's
timeouts to infinite and ignores it. The connect timeout stays the operating system's (#547).
`crates/git-core/tests/server_timeout.rs` pins the value and that a stalled fetch fails once
the timeout passes.

Last, it registers the SSH transport that runs the SSH program from Preferences (see "SSH
program" below); the hosts then install the setting as its source
(`config::use_ssh_program_setting`). libgit2 doesn't lock its list of transports, so this must
happen before any other thread connects to a remote.

### Blame and the history walks

File history, line history and blame share one walk (`git_core::history`, #838/#839): each
tracked commit carries its path's tree entries (`PathEntries`), and a parent's are compared
top-down, so only folders whose ids differ are read. A lookup scans the one entry in the
tree's stored form (`tree_entry`) instead of parsing the whole tree (libgit2's tree parsing of
big root trees was most of the walk). Blame is computed on this walk (`git_core::blame`) and
no longer uses libgit2's `git_blame_file`: libgit2 1.9 diffs both commits' trees at every
commit of history (about a minute on a 130k-commit repository, where `git blame` needs about
a second; the upstream fix, libgit2/libgit2#7472, is unreleased). It assigns lines as git and
libgit2 do: whole-file passes to an identical parent, then zero-context blob diffs (after
xdiff's `trim_common_tail`) per parent, renames via libgit2's rename detection, no move or
copy detection. Its owners match libgit2's on this repository's files, except where libgit2
loses a file's origin (it then agrees with `git blame`). Like libgit2, it doesn't use git's
indent heuristic, so a few ambiguous lines differ from `git blame`.

Blame skips the commits `blame.ignoreRevsFile` lists (#1301, `blame::ignored_revisions`): every
value, relative to the work tree, `~/` and `:(optional)` handled, a missing file or a line that
isn't a full commit id skipped (git stops with an error on both). The values are a set: git
sorts its list, so an empty value, which its docs say resets the list, drops nothing there
either. An ignored commit's changed lines (those its first parent with the file doesn't explain
by the normal diff) pass to that parent through `match_ignored`: within each hunk, an
order-keeping pairing of new and old lines with the greatest summed similarity (shared
non-whitespace byte pairs, ASCII case ignored), then an unpaired line takes the old line at its
own offset when that one is free and the order holds; a line left over stays with the ignored
commit (git's "unblamable" lines). This is our own matching, deliberately not a port of git's
GPL `fuzzy_find_matching_lines`; the tests pin the cases where both agree (reformatted lines,
lines only added, a comment line inserted above reformatted ones). A hunk over a million line
pairs is matched by position only. `blame.markIgnoredLines`/`markUnblamableLines` aren't shown.

Each blamed line also carries its number in its commit's version and its commit's `previous`
(#1302, `BlameLine::previous`, `git blame --porcelain`'s field): the commit's first parent and
the file's path there, the same path or libgit2's rename source; `None` for a root commit or
one that added the file. The wire keeps `previous` once per commit (`BlameCommit.previous`) and
the line number per line (`BlameLine.origLine`). The frontend's `BlameHistory` opens the blame
of `previous` at that line for "Blame before this change" and keeps the stack for Back; the
owners (`ReadOnlyFileSection`, `UncommittedFileViewer`) still load the file's own blame.

File and line history keep their walk between calls (#860): the worker's `WalkCache` holds the
two most recent file and two most recent line history walks (`history::HistoryWalks`), keyed
by the start commit's walk (repository, start, grafts), the path and the lines. Each keeps the
walk order (shared with a cached graph walk of the same start), the next position, the paths
or ranges tracked at the frontier and the commits found so far (badges are added per answer
from the cache's ref badges). A call answers the first `limit` entries and walks on only when
fewer were found, for at most 250 ms after at least one commit (sorting the walk the first time
isn't charged); `complete` says the history ended. So "Load more" continues the walk, a refresh
with HEAD unchanged walks nothing, and a moved HEAD is a new walk. The panel asks again with
the same limit until the page is full or `complete`, and stops when it closes.

### Authors, `.mailmap`, notes and `commit.template`

Every author and committer the history shows goes through `git_core::mailmap` (#1275): graph,
search, file and line history rows, the commit details, blame and the rebase plan. It follows
git's `mailmap.c` rather than libgit2's mailmap, which matches case-sensitively (git uses
`strcasecmp`), can't map a signature with an empty name or `<`/`>` (`git_signature_new`
rejects them) and isn't `Send`. Sources as git reads them: the work tree's `.mailmap` (not a
symlink, git 2.32's `O_NOFOLLOW`), `mailmap.blob` (`HEAD:.mailmap` in a bare repository), then
`mailmap.file`. The graph's cached ref decorations (`RefDecorations`) carry the parsed mailmap
and are keyed by the refs and the sources' bytes, so a page reads it once; a refresh whose
loaded rows came from another mailmap answers a full first page instead of keeping their
authors, and the change stamp's `refs` part hashes the sources, so a `.mailmap` edit reloads
the history. `author:`/`committer:` match the mapped identity, as `git log --author` does.
Identities git keeps raw stay raw: the author a rebase, pick or amend keeps, the squash
message, and the co-author suggestions.

The commit details' notes (#1277) come from the refs `git show` reads (`load_display_notes`):
`core.notesRef` (via libgit2's `note_default_ref`), then each `notes.displayRef` in config
order (files by level, system first, as git reads them), a glob expanded to its refs sorted by
name, each ref once; `GIT_NOTES_REF`/`GIT_NOTES_DISPLAY_REF` aren't read. They are read with the
details, which `CommitHeader` reads again on each refresh (`refreshGeneration`), so a note
changed or undone shows.

Writing a note (#1352, `git_core::notes`) goes to `core.notesRef` only (`refs/notes/commits`
when unset; a ref outside `refs/notes/` is refused, as `git notes` refuses it); the
`notes.displayRef` refs stay read-only. `set_note` is `git notes add -f -m`: the message cleaned
with `commit::stripspace` (no comment stripping), an empty result removing the note (nothing
written without one), and `remove_note` is `git notes remove` (refused without a note). The tree
is edited with libgit2's `TreeUpdateBuilder`, not `git_note_create`, so the notes commit carries
git's message ("Notes added by 'git notes add'", "Notes removed by 'git notes add'" /
"… 'git notes remove'") and reflog entry (`notes: <message>`) with `identity`'s author and
committer: an existing note is replaced where it is in a fanout tree, a new one goes into the
deepest fanout folder of its id, as libgit2 does (git rebalances the fanout on write; both read
any). The ref moves with `reference_matching`, so a concurrent change is refused. `SetNote` is a
`RefsAndIndex` undo step: the snapshots record `refs/notes/*` too.

`commit.template` (#1276) is read by `git_core::commit::commit_template` and handed to the
commit box, whose text is cleaned up as `git commit -m` cleans it (below), not as an edited
message. So the text it gets is the template less what git's cleanup would take out of an
edited message: comment
lines (`core.commentString`/`core.commentChar`; none for `auto`, where git's chosen character
starts no line), the scissors line and below for `commit.cleanup=scissors`, nothing for
`verbatim`/`whitespace`. The box seeds it through the same last-seeded check as a merge
message, so it never replaces typed text, a seeded merge, pick, revert or squash message wins,
and an unchanged template counts as no message, as `git commit` refuses it. `CommitDock` reads
it again whenever HEAD moves.

**Message cleanup** (#1328, `commit::MessageCleanup`): a commit, amend or reword gets
`git commit -m`'s `cleanup_message`, an annotated tag `git tag -a -m`'s. A commit's mode comes
from `commit.cleanup` for a message not edited in the editor (`default`, `scissors` and an
unknown value are `whitespace`; `strip` also drops lines starting with `core.commentString` /
`core.commentChar`, none for `auto`; `verbatim` none of it). Before the message hooks it gets
`strbuf_stripspace` without comments (git's `clean_message_contents`, not for `verbatim`);
after them `commit.verbose` (a boolean or a count, as git reads it) cuts at the scissors line
(`wt_status_locate_end`), then the mode applies, and `message_is_empty` (only whitespace and
`Signed-off-by:` lines, any text at all for `verbatim`) refuses with `EmptyMessage`. A tag is
always `strip` (`auto` is `#` there, as `git tag` doesn't pick a character) and may end up
empty. `append_trailers_for` and `append_signoff` put trailers before what the cleanup drops at
the end (`ignored_log_message_bytes`): the scissors part when it cuts, and with `strip` the
trailing comment and blank lines. git does that in every mode; in the others Browsitory keeps
`#` lines as message text and appends after them (#1299's tests), so the result differs from
git only where git would put a trailer above a `#` line that stays.

**Identity** (#1324, `git_core::identity`): every commit, amend, cherry-pick, revert, rebase
step, fold, stash, mail applied as a commit, annotated tag and sign-off takes its author and
committer from `identity::author`/`committer` (never `Repository::signature`, which reads
`user.*` only), as git's `ident.c`: per field the `GIT_AUTHOR_*`/`GIT_COMMITTER_*` variable (even
empty), then `author.*`/`committer.*`, then `user.*` (an empty setting counts as unset); an
email from none of them is empty when any `*.email` setting exists, else `EMAIL` unless
`user.useConfigOnly`. Leading and trailing crud goes (`strbuf_addstr_without_crud`). Where git
guesses from the system or writes an empty email, `identity` returns `ErrorCode::NotFound`
(`MissingIdentity`, the identity dialog): libgit2's `git_signature_new` refuses an empty email.
`<` or `>` inside is refused, as libgit2 refused it (git drops them). Revert and fold's fixup
commit are authored by the author identity, as git's; libgit2's stash (no untracked files)
takes one signature, the author identity, for both. `GIT_AUTHOR_DATE`/`GIT_COMMITTER_DATE`
(#1337) date it, read by `git_date::parse`, a port of the grammar of git's `parse_date_basic`
(`approxidate` stays out, as `fmt_ident` leaves it out): a date without a zone is local time,
through the C library's `localtime_r`/`localtime_s` at that instant (git's `mktime`); an empty
variable is now, an unreadable one `ErrorCode::Invalid` ("invalid date format").

**`includeIf "hasconfig:remote.*.url:…"`** (#1358): libgit2 1.9 evaluates only `gitdir:`,
`gitdir/i:` and `onbranch:` and skips this one silently, so identity and signing read their
config through `remote_url_includes::config`. Without a matching include it is `repo.config()`;
with one, every level is rebuilt from its entries in order (libgit2's own includes already
spliced in, include lines dropped) with the included file's entries at its `path` entry, written
per level to a temporary file, added at the level's own `ConfigLevel` and snapshotted. The
pattern is `wildmatch`ed (`WM_PATHNAME`) against every `remote.*.url` value (git reads them from
the whole config first). The level stays the including file's, so a signing program included
from the user's config is trusted as theirs (#1121). A remote URL inside such a file is refused
with git's message. Since #1373 the settings Browsitory reads itself go through it too: the
network ones (proxy and TLS from the user's levels only, see "Trust boundary";
`http.extraHeader`), push and pull
(`push.default`, `remote.pushDefault`, `branch.<name>.pushRemote`/`remote`/`merge`/`rebase`/
`mergeoptions`, `push.autoSetupRemote`, `push.followTags`, `pull.rebase`, `pull.ff`, `merge.ff`),
fetch (`fetch.prune`, `remote.<name>.prune`/`pruneTags`, `skipFetchAll`, `followRemoteHEAD`,
`fetch.followRemoteHEAD`), `merge.verifySignatures`, `revert.reference`, `notes.rewriteRef`/
`notes.rewrite.<command>`/`notes.rewriteMode`, `branch.autoSetupMerge`/
`autoSetupRebase`, `init.defaultBranch`, `rebase.autoStash`, `merge.autoStash`,
`rebase.updateRefs`, `commit.template`, `commit.cleanup`, `core.commentChar`, `core.hooksPath`,
`hook.<name>.*`, `submodule.recurse`, `push.recurseSubmodules`, `maintenance.auto`, `merge.log`,
`merge.suppressDest`,
`status.showUntrackedFiles`, `diff.renameLimit`, `blame.ignoreRevsFile`, `notes.displayRef`,
`mailmap.*`, `versionsort.suffix`, the diff and merge tool settings, and the filter and merge
driver names. Writes still go to `repo.config()`. What libgit2 reads itself (#1409):
`url.<base>.insteadOf`/`pushInsteadOf` are applied again from that config where Browsitory
loads a remote to fetch, push or list it (`remote_url_includes::find_remote`, libgit2's
`apply_insteadof` rules, set with `git_remote_set_instance_url`/`_pushurl`, which libgit2-sys
doesn't bind). For the rest (`core.autocrlf`, `core.eol`, `core.filemode`, `core.ignorecase`,
`core.attributesFile`, `core.excludesFile`, `http.followRedirects` …) `repo::reload_core_settings`,
which the worker runs before every command, gives libgit2 a config of its own
(`remote_url_includes::reload`): the repository's config opened afresh, each level outside the
repository (ProgramData, system, XDG, global) that holds a matching include replaced (`force`)
by its rebuilt file, and the write order set to the local level, as libgit2 sets it for a
repository (`git_config_set_writeorder`; an added level would otherwise take the writes). The
repository's own config object is kept and given back once no include matches. Left out: an
include in the repository's own config (`.git/config`, `config.worktree`), as that level must
stay the file writes go to; libgit2 reads `core.attributesFile`/`core.excludesFile` once per
`Repository` (its attribute cache); and transfers run on a `Repository` the helper thread
opens, without this config, so `http.followRedirects` from such an include isn't applied there.
libgit2's local transport pushes to the remote's URL even when its push URL differs
(`local_push`), with or without an include. Pinned in `tests/hasconfig_libgit2.rs`.

## The `RepoClient` IPC boundary

`frontend/src/ipc/RepoClient.ts` defines the interface every UI component depends on — see that
file directly for the current method list rather than a copy here, which would just go stale.

`frontend/src/ipc/tauriRepoClient.ts` implements it over `@tauri-apps/api`'s `invoke()`. Only
files under `frontend/src/ipc/` may import `@tauri-apps/*`: `tauriRepoClient.ts`, and
`updater.ts`, which wraps `@tauri-apps/plugin-updater` and `@tauri-apps/plugin-process` for the
desktop app's update banner. Every other frontend file receives a `RepoClient` as a
prop/context value (or calls an `ipc/` module such as `updater.ts`), so it can't accidentally
couple to Tauri.
`frontend/src/ipc/vscodeRepoClient.ts` implements the same interface over webview `postMessage`.
Both build most of it from `createRepoClient(call)` in `frontend/src/ipc/createRepoClient.ts`
(#504), which holds every method the transports send alike (backend name and params) once; a
transport passes its call function and adds only the members that really differ, listed in
`TransportSpecific` there (clone and init, `listOpenRepos`'s reply shape, the event
subscriptions, `logFrontendError`). What a transport does around a call (logging, error mapping,
the desktop's wait for its event listeners before a command that emits transfer or hook events)
lives in its call function, not in a per-method override. A new operation is one line in
`createRepoClient.ts`.
`frontend/src/ipc/transportStatus.ts` is a transport-neutral lifecycle seam that lets `App`
reuse its global `InlineError` path without importing VSCode APIs. Tauri registers no lifecycle
status listener and retains its existing updater/error behavior.

The rule is enforced mechanically, not just by review: `frontend/eslint.config.js` has a
`no-restricted-imports` override banning `@tauri-apps/*` and `vscode` imports from all of
`frontend/src/**` except `frontend/src/ipc/**`, so a violation fails `pnpm lint` (and CI).

The desktop webview's capability (`crates/tauri-app/capabilities/default.json`) grants only the
plugin permissions the frontend calls from JavaScript: `core:default`, `updater:default`,
`process:allow-restart` and `log:default` (#1053). Folder pickers, save dialogs, opening a URL
or a file and revealing a path are Tauri commands that call the dialog and opener plugins from
Rust, which needs no permission; granting `dialog:default` or `opener:default` would let any
script in the webview open URLs and reveal paths around `open_external_url`'s checks.
`crates/tauri-app/tests/capabilities.rs` pins the list.

## Frontend state

Each open repository tab is one `RepoWorkspace` (`frontend/src/RepoWorkspace.tsx`). Its
repository data and the actions on it come from `useAppState` (`frontend/src/state/useAppState.ts`,
built from one action slice per domain); the views read the actions they need from
`WorkspaceActionsContext` (`frontend/src/state/useWorkspaceActions.ts`, #491) and get their data
as props. The workspace renders its dialogs in `WorkspaceDialogs`, outside the sidebar: a
collapsed sidebar stays mounted but `hidden`, and a modal opened inside it would be invisible yet
leave the page inert.

### Diff layout: Unified, Split, Auto

The diff toolbar's layout (#640) is `useDiffViewOptions`' `layout`, per viewer in `localStorage`
(`diff.layout`; a `diff.split` of `"true"` from before Auto reads as Split). On `auto` (#1256)
each `DiffView` decides from its own width (`useAutoSplit`): measured before the first paint
(a layout effect), then by a `ResizeObserver` on the diff element, so it applies alike in every
pane and in the stacked working tree view. It turns split at the `autoSplitWidth` diff setting
(`[diff] auto_split_width`, clamped to `config::AUTO_SPLIT_WIDTHS` on read and write and again by
`useDiffSettings`) and back to unified only 64 px below it (`AUTO_SPLIT_SLACK`), since the
layout changes the diff's height and so can add or remove the pane's scrollbar; a zero width (a
hidden tab) keeps the layout. A picked Split or Unified measures nothing.

### Layout: the commit details and the commit box

Preferences → Appearance → Layout (#1263) holds two per-machine choices
(`lib/layoutPreferences.ts`, `localStorage`, like the graph's): the commit details beside the
commit list (`SplitView`, the default) or below it (`StackedSplitView`, a top pane of a saved
height, `history-diff-height`, above the diff), and the commit dock below the working-tree
changes (pinned to the pane's bottom, the default) or above them (pinned to its top). They are
not in `config.toml`, so the desktop window and a narrow VS Code panel each keep their own. The
diff side keeps `SplitView`'s right-pane padding and scrolling in both, and a `SplitView` inside
it reports the width it needs to the sidebar's, as before. With the details below, the merge
editor has the whole width, so the history column's narrowing for it (#980) doesn't apply.

### Spell checking the commit message

The message field sets `spellcheck` from `[commit_message] spell_check` (on by default, #1259).
Whether words are underlined is up to the webview: WKWebView (macOS) and WebView2 (Windows)
check editable fields with the system's spell checker; WebKitGTK (Linux) checks only when the
app turns it on for its web context (`webkit_web_context_set_spell_checking_enabled`), which
Tauri and wry don't expose. So `tauri-app` has `webkit2gtk` as a direct Linux-only dependency
(#1291; the same crate and version wry uses) and `spell_check::apply` reaches the context
through `WebviewWindow::with_webview`: at startup and whenever the commit message settings are
saved it turns spell checking on or off with the setting, and sets the languages from the
locale as GLib reads it for messages (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`), since
WebKit loads no dictionary without them. VS Code creates its windows with Electron's spell
checker off, which webviews can't turn on.

### Kept tabs and changes from outside the app

`App` keeps the workspaces of the last `MOUNTED_TABS` (4) shown tabs mounted
(`frontend/src/state/useMountedTabs.ts`, #642); an inactive one is hidden with `display: none`.
Everything in a workspace that listens globally (shortcuts, palette and drop requests, the focus
checks below, automatic fetch) is gated by its `active` prop, so a hidden workspace never reacts.
Element ids in a workspace come from `useId()`, never a fixed string: an id reference resolves to
the first match in the document, and `aria-describedby` reads a hidden target, so a fixed id would
borrow a hidden tab's label or reason (`MountedTabIds.test.tsx`, #1135). A hidden element has no width, so `useNarrowLayout` and `SplitView` ignore a zero width instead of
collapsing the sidebar (as does the diff layout's Auto, `useAutoSplit`, which keeps the diff's
layout), and `useScrollMemory` puts the lists' scroll positions back when the tab is
shown again. An older tab unmounts (PERF-001's reason: one visible view shouldn't cost N tabs' DOM
and IPC) and reads the repository again when it mounts. The tab strip activates manually: arrow
keys only move the focus.

Changes made outside the app (#650) are found by comparing a change stamp:
`git_core::change_stamp` hashes what the app shows (the work tree as `status` reads it,
with each changed file's size and modification time; the index entries without their stat data;
HEAD, references, the stash reflog, the configuration, the mailmap's sources, the files of an
operation in progress and each linked worktree's HEAD). Ignored files and the rest of the git folder (objects, reflogs,
`FETCH_HEAD`) don't count. `get_change_stamp` is an ordinary worker read on both transports.

A status read (`get_status`, `get_status_with_stamp`) writes refreshed stat data back to the index
as `git status` does (#841, `git_core::index_refresh`), so a file whose times changed but whose
content didn't is hashed once, not on every read. libgit2's own `update_index` would write the
index it read at the start of the scan without checking that the file is still that index, so the
scan reads a hard-linked scratch copy in the git folder, libgit2 writes its refresh there, and the
real index is replaced under `index.lock` only while it is still the one the copy was made from. A
held lock, a changed index or any error skips the write; the read never waits or fails for it. An
index with an intent-to-add entry isn't refreshed (libgit2 would drop the mark). The scratch
folder is `browsitory-index-refresh-<pid>-<random>`; a process killed during the scan leaves it
behind, so each scan first removes such folders whose process no longer runs (never its own
process's), and those named without a process id (before #1162) once they are an hour old. Only
a folder holding nothing but `index` and `index.lock` is removed, file by file, then
`remove_dir` (#1162).

The status scan doesn't recurse into a wholly untracked folder (#845): libgit2 reports it as one
`dir/` entry, and `git_core::untracked` walks it, stopping one file past
`UNTRACKED_FOLDER_THRESHOLD` (500). A smaller folder is listed file by file from that walk (the
stamp hashes those files too); a larger one stays one `StatusEntry` with `untracked_folder`,
whose files `list_untracked_folder` reads on demand. Staging (`stage_file("dir/")`) and deleting
(`discard_file("dir/")`) such an entry act on its non-ignored files, never on a nested repository
in it. Changes inside a collapsed folder don't move the stamp.

`status.showUntrackedFiles` is porcelain config libgit2 never reads (#1357):
`status::status_options(repo)` (used by the status, the index-refreshing scan and the stamp) sets
`include_untracked(false)` when it is `no` or false (`config.get_bool`, so `off`, `0` and any case
count, as with git). `normal`, true, `all`, unset and values git rejects list untracked files as
above; `all` adds nothing, since small folders are listed file by file anyway. `HeadInfo`'s
`untracked_files_hidden` tells the Changes pane to say so. Remove worktree's clean check uses
`status_with_untracked`, which lists them whatever the setting: `git worktree remove` checks with
`git status` and so deletes untracked files the setting hides.

A path that isn't valid UTF-8 (#1354) can't cross the wire as a string. `git_core::raw_path`
lists it under git's quoting of the bytes (`quote_c_style` as with `core.quotePath`, without the
quotes: `caf\351.txt`), with `non_utf8_path` set; the untracked walk keeps raw names
(`untracked::Found`), and the stamp reads such files' size and time through the raw path. That
name is only shown: the Changes pane gives such an entry no row (a notice names it), and the bulk
path lists (`stagePaths.ts`) leave it out, so no command receives it. Everything that decides
"clean" from the status (Remove worktree) sees it as a change. On Windows git stores names as
UTF-8; a file name that isn't Unicode is listed with replacement characters and marked.
The commands that work on paths as text refuse such a file rather than skip it (#1363): the undo
snapshot leaves it out where the command can't change it and fails with
`UndoError::NonUtf8Path` where it may (an uncapped snapshot, or a folder stored whole), and a
restore never writes such a path (`flatten_tree` leaves it out with everything below it); Stash
(all, with untracked files, or a selected folder) fails with `StashError::NonUtf8Path`; the
switch's in-the-way check and a discard of a tracked file that is now a folder holding one
refuse, naming it.
The stamp has two parts (`ChangeStamp`, `{ refs, workTree }`, #685): `refs` covers HEAD, the
references, the stash list, the configuration, the operation files and the linked worktrees;
`workTree` the index and the work tree. `refresh()` keeps the history reads (the graph and its
expanded merges, branches with ahead/behind, tags, the current and every remote's upstreams) when
their key, the `refs` part plus the graph selection, "Collapse merges" and the limit, equals the
one they were read with, so staging, unstaging, discarding or editing a file re-reads only the
status, the stashes, the worktree, submodule and remote lists, HEAD and undo state. The selected
reflog goes with the history reads (#1161): it is kept when they are and it was read for the same
reference and number of entries. It is read in pages, newest first (`get_reflog(reference,
limit)`, `git_core::reflog::read_reflog_newest`: only the entries sent get their commit's
summary looked up); the frontend asks for one entry more than it shows to know whether older
ones follow, and **Load more** reads `REFLOG_PAGE_SIZE` (200) more. A reflog that changes
without a ref moving (`git reflog expire` in a terminal) shows on the next Refresh command or
ref change. The Refresh
command (`refresh({ full: true })`), a failed refresh and a missing stamp read everything.
`AppState.historyGeneration` advances only for a refresh that read the history again or failed
(#1118), while `refreshGeneration` advances for every one: the open working-tree diffs follow the
second, and what only the history changes follows the first (an open commit search, which keeps
the matches on screen until its re-run's first round is in, a file or line history, the open
remote folders' branch lists and a branch compare's range). When the
history reads do run, the worker keeps each branch's ahead/behind count by its pair of tips
(`git_core::ahead_behind::AheadBehindCache`, #112): only a branch or upstream that moved is
counted again, the upstream reads after the branch list count nothing, the branch list drops the
pairs it no longer lists, and a changed shallow or graft file forgets every count. These reads
look up each remote once per call, not per branch (`git_core::remote_cache::Remotes`, #1495):
libgit2's remote lookup reads the whole configuration, which grows with the tracking branches,
so a lookup per branch made them quadratic (1,000 tracking branches: 38 s before, under 0.1 s
after). The stash
list, which every refresh reads, keeps each stash's file count and "has staged changes" by its
commit id (`git_core::stash::StashCountCache`, #1070): a stash commit never changes, so its
trees (an untracked folder saved with it included) are walked once per worker, and the list
drops the counts of stashes it no longer lists. Refreshes
are coalesced per tab (#222): one runs and at most one waits; a call while one runs shares the
waiting one, which starts after the running one ends, so it still sees the caller's change.
`useAppState.refresh()` reads the stamp together with the status, from one scan of the work tree
(`get_status_with_stamp`, `git_core::change_stamp::status_with_stamp`, #841), before its other
reads (a change landing during them then differs), and `checkForChanges()` refreshes only when the current stamp differs from that one, so
the app's own action, whose refresh already read the new stamp, causes no second refresh.
`useExternalChanges` calls it while the tab is shown, the app visible and nothing of the tab
running: every 3 s, stretched to ten times the last check's duration (at most 60 s), and at once
on window focus (not while a watcher runs, #841), on becoming visible again (the VSCode panel's visibility included) and when the
tab is shown. At most one check runs at a time, and none while a refresh runs.

A file system watcher says when to check (#756). `repo_service::watch::RepoWatchers` keeps one
`RepoWatcher` (the `notify` crate, a licence exception, see `docs/LICENSE_COMPLIANCE.md`) per path
the frontend watches; `useExternalChanges` calls `watchRepo` when its workspace mounts and
`unwatchRepo` when it unmounts (at most the 4 kept tabs are watched), and `closeRepo` stops it
too. The watcher follows what the stamp reads: the work tree minus what git ignores, and the git
folder's (and, for a linked worktree, the common folder's) HEAD, index, `refs/`, `packed-refs`,
configuration, stash reflog, `info/exclude` and the files of an operation in progress; objects,
other reflogs and `*.lock` files are left out (`watch/paths.rs`), and so are mere reads (inotify
reports opening a file: the app's own stamp check would otherwise report itself). Events are
debounced (300 ms quiet, at most 2 s) into one `Changed`, sent as the `repo-watch` Tauri event or
the `repoWatch` sidecar notification (`RepoWatchDto { repoPath, kind }`), which the extension host
relays to the webview like the other notifications. A report for the shown tab checks at once; one
that arrives during a check queues one more check; one for a hidden tab is dropped (showing it
checks anyway). While watched, the poll above slows to every 30 s as a fallback (some network file
systems report nothing).

On Linux, inotify needs a watch per folder and a user's watches are shared with every program
(VS Code's own watcher included), so the watcher walks the tree itself and adds one watch per
folder git doesn't ignore, plus the git folders that hold the files above (`.git`, `refs/**`,
`logs`, `logs/refs`, `worktrees/*`, ...), never `objects/`. New folders get watches as they appear,
moved or deleted ones lose them, and a changed `.gitignore` or `info/exclude` walks the tree again,
once per debounced batch however many such events it holds (#1068), before the batch's `Changed`.
More than 20 000 work tree folders (`MAX_FOLDERS`) is not watched. macOS (FSEvents) and Windows
(ReadDirectoryChangesW) use one recursive watch per root. When a watcher can't start (`watchRepo`
answers `false`) or stops (the watch limit was reached: `Stopped`), the reason goes to stderr (the
desktop log, the extension's output channel) and the frontend polls every 3 s again. A watcher is
marked stopped (and its watches freed) before `Stopped` is sent, so a `watchRepo` that follows the
event starts a new one (#797).

### Who owns a dialog's open state

Every dialog has exactly one owner, chosen by who opens and closes it (#493):

- **`AppState.dialog`**, when more than one place opens it (a menu and the command palette) or a
  `useAppState` action opens or closes it itself (a push that needs a target opens "Push to…", a
  stash that landed closes the stash dialog). It is one `WorkspaceDialog | null` union
  (`frontend/src/state/workspaceDialog.ts`): push, force push, delete remote branch, create tag,
  delete remote tag, a remote's edit / credentials / remove, merge, reword and stash, and the
  palette's delete tag, drop stash and remove worktree (#993, #990: the confirmations the Tags,
  Stashes and Worktrees panels show themselves for their own buttons). There is one
  `openDialog(dialog)` and one `closeDialog(kind?)`. Only one is open at a time: opening one
  replaces the open one, which is what lets a single field hold them all. An action that finishes
  closes only its own kind (`withoutDialog`), never a dialog opened meanwhile. Being in
  `AppState`, the dialog survives a `refresh()` (the same object, so identity-keyed state such as
  `RemoteDialogs`' snapshot keeps working).
- **`RepoWorkspace` (or one of its hooks)**, when the palette and a view open it but nothing in
  `useAppState` does: the discard confirmations (`discardRequest`), the cherry-pick/revert parent
  picker and reset dialog (`commitDialog`, which carries the element to return focus to), the
  terminal-abort confirmation, the palette and the shortcut sheet.
- **The component itself**, when only that component opens it: `BranchTree`'s force delete, Set
  upstream dialog, clear-upstream confirmation and inline rename, for example.

A component whose dialog is owned higher up is always controlled: it takes the state and its
setter (or just an open callback) as required props and keeps no local copy. There is no "local
state unless a callback is passed" mode, so a test exercises the same state flow production uses;
tests that render such a component alone hold the state in a small wrapper
(`frontend/src/test/BranchTreeWithDialogs.tsx` for `BranchTree` and its remote dialogs, the
`DiffPane` wrapper in `DiffPane.test.tsx` for the discard confirmations).

Two kinds of UI state stay out of `dialog` on purpose. The sidebar's inline New branch and Add
remote forms (`createBranchDraft`, `addRemoteDraftOpen`) are not modal: they can be open together
and next to a dialog, so each keeps its own `AppState` field (the palette opens them too). And a
prompt that an operation's state raises (the hook failure dialog, a diverged pull's choice)
stays with that state. A running fetch, pull or push is no dialog at all: the toolbar shows it
(`RepoActivity`, from `transfer` and `transferSubject`), and the window stays usable (#659); a
tab that unmounts mid-transfer hands it to the next mount of its workspace
(`useRemoteTransferActions`). The rebase planner (`rebaseOnto`/`rebasePreset`) predates
the rule and still has its own fields.

### A dialog's frame

Every modal dialog is built from the same parts (`frontend/src/components/primitives/`, #987),
and new dialogs use them too: `FormDialog` (a form or a prompt with several buttons) or
`ConfirmDialog` (one question, confirm or cancel) for the `<dialog>` itself, `DialogHeader` for
the visible bold title (both shells render it from their `title`, which is also the dialog's
`aria-label`, so E2E specs keep finding a dialog as `dialog[aria-label=…]`), and
`DialogActions` for the one button row: right-aligned, primary action first, Cancel last. The
primary button carries `data-tone="primary"` (the accent fill the Commit button uses). An action
that loses data carries `data-tone="danger"` instead (#988): red, outlined and bold in panes and
menus (`ContextMenuItem.destructive` for a menu item), filled in a dialog's button row.
`ConfirmDialog` takes it as `tone="danger"` and is a plain primary otherwise; use it only where
data is lost, not for every confirmation. A confirmation's message says what happens and whether
**Undo** brings it back (#989); a disabled primary button says why in visible text
(`BlockedReason`, tied with `aria-describedby`). Overlays that hold a long list (the operation
log, the shortcut sheet, the rebase planner) use `Panel` with a `footer` instead, so their
buttons stay in view while the list scrolls.

### Rows, trees and menus from the keyboard

No control sits inside an element whose children are presentational (`role="button"`,
`role="option"` is the documented exception in `ListRow.tsx`): a screen reader would neither
announce it nor keep its label out of the row's name (#355). A standalone `ListRow` with
controls of its own (the Tags rows' checkbox, a "…") passes them as `leading`/`actions`: the
`<li>` keeps the pointer behaviour and the row's content is a `role="button"` element beside
them, its Tab stop.

The Branches section is a WAI-ARIA tree (#143, the APG tree view pattern, `BranchTreeView.tsx`):
every row a `treeitem` `<li>` (folders hold their rows in a `group`), one Tab stop by roving
`tabIndex` (the row focused last while it is shown, else Local), and the keys handled once on the
`tree`: ↑/↓, Home/End, ←/→ to close, open, or move between a folder and its rows, Enter/Space,
typeahead, and the Menu key or Shift+F10 for a row's menu. The view builds the rows shown as one
list per render, which both the keys and the rendering read, so they can't disagree. A row's
swatch and "…" stay as pointer affordances with `tabIndex={-1}`; their actions are in the row's
menu ("Show in graph" is the swatch's). The keys live in one hook, `state/useTreeKeyboard.ts`,
which takes the render's tree of rows and returns the rows shown, each row's `tabIndex` and the
tree's handlers; the Files tab of a commit (`CommitTreeBrowser`, #1240) uses it too: Enter opens
a file, and a folder's clock button has its menu's **History of folder** as its keyboard path.

A `ContextMenu` item that can't run is `aria-disabled`, not `disabled` (#355): the arrow keys,
Home/End and typeahead stop on it, so its visible reason (its `aria-describedby`) is read, and
choosing it does nothing. The menu opens on its first enabled item. Tests check menu items with
`toHaveAttribute("aria-disabled", "true")`: jest-dom's `toBeDisabled`/`toBeEnabled` only read
`disabled`.

### Drag and drop inside the app

Dragging inside the page (#744) uses pointer events through one hook,
`frontend/src/state/usePointerDrag.ts`, not the HTML5 drag API. The desktop app keeps Tauri's
native file-drop handler on for dropped folders and patches (#649), and with it on, WebView2 on
Windows delivers no HTML5 drag events inside the page; pointer events work the same there, in
WebKitGTK and in the VSCode webview. A press turns into a drag after 4 px. The listeners sit on
`window`, so a source row that a windowed list unmounts mid-drag doesn't end it. The target is
the element under the pointer (`elementFromPoint`) carrying `dropTargetProps(scope, key)`, so
each drag sees only its own targets. The window listeners call the callbacks of the latest
render through a ref set in a layout effect: an event between a commit and its passive effects
must not reach the render before (#1207). Escape or `pointercancel` cancels, and the click that ends a
drag is swallowed. A drag is never the only way: the rebase planner's rows also move with
**Move up**/**Move down** and Alt+Up/Down, and every move is announced in a status region.

A branch dropped on a branch in the sidebar asks `branchDropActions` (`lib/actions/branchActions.ts`)
what it offers: the menus' Merge and Rebase, under the menus' rules, so the current branch must be
one side of the drop. The answer is shown on the hovered row (`data-drop-position` `on` or
`refused`) and in the label beside the pointer, and a drop opens a menu with the choices and
Cancel. A collapsed folder hovered for `FOLDER_OPEN_DELAY_MS` opens for that session only.

Commits dragged from the graph onto a branch cross two components: `CommitGraph` starts the drag
and `BranchTree` is its drop side. `RepoWorkspace` owns the drag (`useCommitDragSession`,
`state/useCommitDrag.ts`) and shares it through `CommitDragContext`; the Branches section
registers its handlers there and shows the verdict on its rows like a branch drag, from
`commitDropActions` (`lib/actions/commitActions.ts`): the commit menu's Cherry-pick rules, or the
multi-selection's for several commits, and only the current branch takes the drop. The drop
menu's choice runs back through the session: the pick, the parent picker or a sequence.

### Language, dates and numbers

Browsitory 1.0 is English only (owner decision on #1461): every string is an English literal in
its component, plurals are built in place, backend error text is shown as it comes with an
English hint by its kind (`lib/errorMessages.ts`), the extension's contributions have no
`package.nls.json`, `<html lang="en">` is fixed, and the layout isn't checked right to left.
There is no i18n framework; what one would take is in #1508 (Backlog).

What does follow the user's locale is formatting, and it follows one rule, Preferences →
Appearance → **Date format**: with **ISO** (the default) dates are `YYYY-MM-DD HH:MM` and
numbers English (`1,234`, `1.5 s`); with **System**, dates, times and numbers all use the
operating system's or webview's locale, as `Intl` sees it. Dates go through `lib/formatDate.ts`
(`formatAbsoluteDate`, `formatShortDate`, `formatTime`, each taking `useDateFormat()`, which
carries **Time** too), numbers through `lib/formatNumber.ts` (`formatNumber`, and
`formatBytes` in `lib/fileSize.ts` on top of it): counts, sizes, durations, the find bar's and
the search's status. No component calls `toLocaleString` or `Intl` with a hard-coded or default
locale of its own. Words stay English whatever the setting: "3 days ago"
(`formatRelativeDate`), the history's compact ages ("5m", "2d") and the units ("lines", "KB").

## git2 API gotchas

- `StatusEntry::path()`, `Signature::name()`/`email()`, and `Reference::shorthand()` return
  `Result<&str, Error>` — never `Option`, not even nested. Handle with `let Ok(x) = ... else {
  continue };` in a loop, or `.ok().unwrap_or_default()` otherwise (no `.flatten()` — there's no
  `Option` layer to flatten; it won't compile). See `crates/git-core/src/status.rs`,
  `crates/git-core/src/graph.rs`.
- `Commit::summary()` is the one in this family that's actually `Result<Option<&str>, Error>` —
  `Ok(None)` means no summary, not an error. This is the one that wants
  `.ok().flatten().unwrap_or_default()`. See `crates/git-core/src/graph.rs`.
- Both shapes coexist in this crate — check the actual signature rather than assuming from a
  similar-sounding accessor; a plain-`Result` accessor rejects `.flatten()` and fails to compile
  with an unhelpful error at the call site.
- `StringArray::iter()` (from `Repository::remotes()`) yields `Result<Option<&str>, Error>` per
  slot — needs `.iter().flatten().flatten()`, not a single `.flatten()`.
- libgit2 handles two per-entry index marks differently from git (`git_core::index_marks`):
  - **skip-worktree** (`git update-index --skip-worktree`, every file outside a sparse
    checkout's cone). Its status reports a *missing* skip-worktree file as deleted (#1146), so
    `status::entries` drops that deletion, and `stage_file` refuses such a path as `git add`
    does. Its `Index::read_tree` clears the mark on every entry (#1145): Reset, Abort
    (merge, cherry-pick, revert, the terminal sequence, rebase) and Undo's restore take the
    marks from `index_marks::marks_after`, computed before anything is written, and write the
    index with `reset_index_to_tree`/`reset_index_marking`. As git's reset (`builtin/reset.c`):
    a path with an index entry keeps its stage-0 mark (a conflicted one ends unmarked); a path
    without any entry is marked when the sparse patterns leave it out (#1172), and
    `Marks::added` lists those so no checkout writes them. Undo also puts back the
    intent-to-add marks its snapshot recorded (#1174). Reset hard, and Abort rebase the same
    way (`index_marks::left_alone`), check out every path except a skip-worktree file the
    target keeps (same blob and mode), one that is missing in a sparse checkout with readable
    patterns, `Marks::added`, and an intent-to-add file the target lacks (a forced checkout
    deleted it); Reset hard refuses, before writing anything, when the target changes a
    skip-worktree file with local edits (git: "Entry '…' not uptodate"), since the status hides
    that edit and Undo couldn't bring it back; Abort rebase leaves such a file as it is.
    In a sparse checkout both then apply the patterns to every entry already in the index too,
    as git's unpack-trees does (`apply_sparse_checkout`, #1187;
    `index_marks::apply_sparse_patterns`): an unmarked entry outside them is marked and its
    file removed after the checkout (`remove_left_out_files`, which prunes emptied folders and
    leaves a file it can't remove unmarked), a marked one inside is unmarked and written, and a
    marked one outside whose unchanged file is on disk loses that file (git drops the mark of a
    file it finds, then marks it again). Deliberate difference: a marked file with local edits
    keeps its mark and its file (git would overwrite or remove it), since nothing shows the
    edit or brings it back. An intent-to-add entry is judged like any other (the target's entry
    takes its place), and a conflicted path ends unmarked, as git's abort leaves it. A mixed
    reset leaves the marks of existing entries, as git's does.
    Stash (#1184): libgit2's `stash_save2` recorded a missing marked file as deleted
    and its reset wrote the file and dropped the mark, so with any skip-worktree entry Stash
    all takes the path-limited route. Its status passes (`Marked::as_git_sees`) drop a marked
    file's deletion (libgit2's diff already reports a marked file that is there as
    unmodified), as git's stash takes the file for unchanged
    (`update-index --ignore-skip-worktree-entries`): such a file is neither stashed nor
    written, and keeps its mark. A marked path with a staged change goes into the work-tree
    tree with its index entry, and only that entry goes back to HEAD's (removed when HEAD
    lacks the path). Apply (`OutsideCone`, all of its routes): libgit2 left out a stashed
    change to a missing marked file (Pop then dropped the stash) and wrote a file the restored
    staged changes add, unmarked. A marked path the stash's work-tree tree changes against its
    base is unmarked and written from the index first, so the apply merges it as any file, as
    git writes it (conflicts included); a refused apply puts that back. A path only its index
    tree changes stays marked, its staged change restored into the index only, as with git. With staged changes restored, a path outside the patterns (of those, or
    new to the index) whose staged version is its work-tree version then ends marked, its file
    removed, as git leaves it; every other marked path keeps its mark. Deliberate difference:
    restoring staged changes, git drops an unstaged edit of a marked path (the file stays
    marked and missing); here it is written and unmarked, as git does without `--index`.
    `OutsideCone` lives in `git_core::outside_cone` and serves the operations below too.
  - **Merge, cherry-pick, revert, rebase, switch, check out commit and pull** (#1185, #1191):
    libgit2's merge and checkout took a missing marked file they change for a local deletion
    and refused ("1 uncommitted change would be overwritten by merge", `LocalChanges` for a
    switch), and wrote a file they add outside the cone, unmarked. `outside_cone::around` wraps
    the libgit2 call (`Repository::merge` for merge and squash, `cherrypick`/`revert` for a pick
    step and each rebase step, the safe `checkout_tree` of a fast-forward, switch, checkout
    commit, rebase onto, pull fast-forward and the rewind of an aborted cherry-pick/revert
    sequence), given what it leaves: the merged index (`merge_commits`, `cherrypick_commit`,
    `revert_commit`, which the callers compute for their guards anyway) or the target tree.
    Before it, every marked stage-0 path whose version that outcome changes is unmarked and its
    missing file written from the index (`OutsideCone::prepare`), so libgit2 merges or checks
    it out as any file. Afterwards each such path whose stage-0 entry is the outcome's version,
    and each path new to the index outside the sparse patterns, is marked and its file removed;
    every other marked path keeps its mark. That is git's result: unpack-trees keeps a changed
    marked file marked and unwritten with the new blob, and marks a new path outside the
    patterns. A conflicted path keeps its file (with conflict markers), unmarked, as git's merge
    writes it (`record_conflicted_index_entries`). Deliberate difference: git's cherry-pick,
    revert and rebase leave such a conflicted file unwritten (the conflict sits in the index
    with no file to resolve); here it is written as for a merge. A marked file on disk anyway
    (git drops its mark when it reads the index) that the operation changes ends marked and
    removed, as with git. A refused operation is rolled back (`OutsideCone::roll_back`). Only
    with readable patterns (`Sparse` not `Off`): without them git applies no sparse checkout.
    Abort of a merge, cherry-pick or revert (`apply_operation_reset`) leaves a touched marked
    path whose file is missing out of its forced checkout: only its index entry goes back to
    HEAD's, marked, as git's `reset --merge` leaves it. Unlike Reset hard and Abort rebase
    (#1187), entries the operation doesn't change keep their mark as
    they are; git's unpack-trees also re-applies the patterns to them (an unmarked clean file
    outside the cone is marked and removed, a marked one inside is written), which matters only
    when marks and patterns disagree. `branch::changes_in_the_way` (the files a refused switch
    or pull names) skips a marked path whose only change is its missing file.
  - **Sparse patterns** (`git_core::sparse`, #1172), read as git reads them (`dir.c`):
    `core.sparseCheckout`, `core.sparseCheckoutCone` and the work tree's own
    `info/sparse-checkout` (`repo.path()`, so `.git/worktrees/<name>/` for a linked worktree;
    libgit2 reads its `config.worktree`). No file: no sparse checkout, as git. Cone mode is
    matched exactly: a file is in when it is at the top level, its folder is a parent
    (`/a/` then `!/a/*/`) or a folder above it is recursive (`/a/b/`); `/*` alone takes
    everything; escapes are removed; folders compare ignoring ASCII case under
    `core.ignorecase`. A line that doesn't fit the cone format turns cone matching off, as in
    git. Non-cone patterns (gitignore-style) are matched as git's `path_in_sparse_checkout`
    matches them (#1187): the last matching pattern decides (a negative one leaves the path
    out), a pattern with a trailing `/` matches only the folders above a file, one without a
    `/` matches a path's last name at any depth, a path no pattern decides takes its folder's
    verdict, and one undecided up to the top is out. Globs go through `git_core::wildmatch`, a
    port of git's `wildmatch.c` (`*`, `**`, `?`, classes with ranges, `!`/`^` and `[:name:]`,
    escapes, ASCII case folding under `core.ignorecase`); as in git, a pattern with a `/` hands
    it the rest from the last byte of its literal part on, so `lib**/c.rs` doesn't take its
    `**` for the start of a folder name. `tests/sparse_non_cone.rs` compares
    the verdict for 46 paths and 84 patterns files with the marks `git sparse-checkout reapply`
    sets.
  - **intent-to-add** (`git add -N`): an entry with the empty blob. libgit2's status reports it
    as a staged new file and `write_tree` commits the empty blob (#1164). The status lists it as
    one unstaged new file (deleted when its file is gone) with `StatusEntry.intent_to_add` (wire
    `intentToAdd`), so the app shows git's ` A` rather than untracked: Stage modified includes
    it (`git add -u`), Delete untracked leaves it out, and its discard empties it as `git
    restore` does (#1173). libgit2's checkout rewrites an entry whose stat data it writes
    without the mark (the emptied file would then be staged), so `stage::checkout_tracked` runs
    with `update_index(false)` when an intent-to-add path is among its paths. Every commit made
    from the repository's index writes its tree with `committed_tree`, which leaves such
    entries out. `read_tree` drops them, as `git reset` does; the file stays, untracked.
- libgit2 1.9.6's path-limited stash (`stash_save_ext` with a pathspec) is unusable: after
  stashing the paths it resets the *whole* index and worktree to HEAD (forced checkout, plus
  removing untracked files), discarding every change outside the paths, and its untracked commit
  holds all untracked files. git2 0.21's `StashSaveOptions` also has no message setter.
  `stash::save_stash` therefore builds a path-limited stash itself and pushes it on `refs/stash`
  before reverting only the stashed paths. Stash all with untracked files (the default) takes
  that route too (#1243): `stash_save2` builds its untracked-files tree from
  `git_diff_tree_to_workdir` against the index's tree, which ignores the index's stat data, so
  it reads and hashes every tracked file, changed or not, while the worker holds the state lock
  (on 150,000 files with 10 changed: 4.5 s, of which its reset was 0.26 s; the path-limited
  stash takes 0.5 s, `git stash push -u` 1 s). Two cases keep such a stash on `stash_save2`,
  which handles them as git does: a staged submodule change (`staged_gitlink_change`; the
  path-limited stash leaves submodules out), and, where names fold, two names the drive or the
  index takes for one (`names_fold_together`: two index entries such as `Café`/`CAFÉ` after
  `git add -A`, which the path-limited stash refuses as `CasePair`, or a deleted file `D` with
  the untracked `d/x` in its place, whose status it can't read). Stash all without untracked files
  still uses `stash_save2` (its diffs use the index), except where a route check in
  `save_stash` sends it through the path-limited stash (a hazard, a kept entry in an untracked
  folder, an edit removed from the index, a skip-worktree entry, a changed link kept as a file
  (#802, see below), a changed file libgit2's CRLF filter cleans otherwise than git (#1229, see
  below), files left out with `StashOptions.leave_out` (#1107)). On that route Stash all with
  untracked files writes the untracked commit also when it is empty, as `stash_save2` and `git
  stash -u` do (#1184). With nothing left out, Stash all's one status pass (`WorktreeScan`,
  #243) also gives the route its selection (`WorktreeScan::selection`), and no staged rename's
  other side can be missing.
- **A link kept as a file** (`core.symlinks` off: a tracked link checked out as a file holding
  its target). git hashes such a file through the clean filters (`index_path` filters every
  regular file) and keeps the link mode; it checks it out raw. Every path that hashes one does
  the same (#802): Stage, Mark resolved, the stash's `worktree_blob` (`read_worktree_file` says
  whether it read a real link, hashed raw) and `index_marks::edited_skip_worktree` (so a hard
  reset or rebase doesn't take a file that differs only before the filters for an edit). libgit2's
  `stash_save2` records it raw and as a regular file, so Stash all with such a change takes the
  path-limited route (`changes_link_kept_as_file`).
- **The safer-autocrlf check** (#802, #1229). libgit2's CRLF filter (`core.autocrlf`,
  `text=auto`) passes a file through unchanged when the index entry at its path (stage 0, else
  the base's, stage 1) isn't a regular file or its blob holds any CR (`has_cr_in_index`), where
  git keeps the CRs only when that entry's blob (stage 0, else "ours", stage 2) holds a CRLF and
  isn't binary (`has_crlf_in_index`; binary is a lone CR, a NUL, or more than one control
  character per 128 printable ones, `convert_is_binary`). So a file whose stored blob has a lone
  CR, a file that replaced a link, a link kept as a file and a conflict whose base and "ours"
  differ there would keep CRs git drops, or the other way round. `undo::crlf_check_differs`
  tells when the two checks disagree; then Stage, Mark resolved, the stash's `worktree_blob` and
  `index_marks::edited_skip_worktree` filter the file through `undo::git_crlf_filters`: a second
  handle on the repository whose in-memory index (never written) has git's blob there as a
  regular file when git reads it as text, else nothing. A repository is opened only for such a
  file. Stash all with such a change takes the path-limited route (`cleans_a_file_otherwise`):
  `stash_save2` would record it as libgit2 cleans it.
- **Path-limited stash shape (deliberate, differs from git).** The worktree commit is HEAD's tree
  plus the selected files' worktree contents, the index commit is HEAD's tree plus the selected
  files' index entries, and the untracked commit holds only the selected untracked files. git
  stores the whole index in the index commit; then "Restore staged changes" (and `git stash
  apply --index`) would re-stage, or refuse over, files the stash never took. A file's mode in
  the worktree commit, where `core.filemode` or `core.symlinks` is off, is its index entry's
  (else HEAD's), as git's stash keeps it: a staged `update-index --chmod=+x` or a link staged
  over a file stays (#1230).
- **Symlink write-through.** A forced checkout of a path that is now a symlink (a tracked file
  replaced by a link, a typechange) writes the blob *through* the link, overwriting its target,
  which may be another file with unsaved edits or a file outside the repository. Likewise any
  path below a symlinked directory. `save_path_limited_stash` refuses a path with a symlinked
  ancestor ("'d/f' is beyond a symbolic link.") before writing anything, and removes a selected
  symlink before its checkout (the link is in the stash; Pop restores it). The revert removes
  untracked files *before* checking out tracked paths (a checkout turning a directory back into
  HEAD's symlink would make `l/f` resolve into the link's target; that case is now refused up
  front, see below), and every removal re-checks for a symlinked ancestor at that moment and
  skips rather than follows.
- A selected tracked path that is now a real directory but a symlink, file or submodule in HEAD
  (or the index, with keep-index) makes `save_stash` refuse before writing anything
  (`StashError::DirectoryReplacedNonDirectory`, like git's "could not write file 'l' with mode
  120000: directory not empty"): the forced checkout would replace the directory and silently
  delete what the stash does not hold, such as ignored files or untracked files left out. The
  untracked-first revert order stays as a second safety net. **Exception (#207, deliberate,
  differs from git):** a folder that replaced a regular file, with untracked files included,
  is stashed when it holds nothing but untracked files and links (`stashable_folder`: no
  ignored entry, no `.git`, nothing tracked): the folder's files join the untracked commit, the
  file's deletion goes into the worktree commit, and the revert removes the files (pruning the
  folder) before it checks the file out. git's `stash push -u -- d` records only `d/x` (its
  worktree tree is HEAD's, the deletion is lost), puts `d` back, and its own pop then fails
  ("cannot create directory at 'd': File exists"); with an ignored file in `d/` it saves the
  stash and stops half-way ("could not write file 'd'… directory not empty") with the index
  changed. Browsitory's stash pops through `apply_in_order` (below). A folder that replaced a
  symlink or submodule stays refused.
- Known libgit2 stash-apply quirk, not handled: an apply can leave a `<path>~Updated upstream`
  file next to a conflicted path of the tracked changes. For the untracked files it can't happen:
  stashes whose untracked files meet a tracked file or folder take Browsitory's own apply
  (`apply_in_order`, below).
- Entries in the way (#186, #208, #211). libgit2's whole stash resets with
  `GIT_CHECKOUT_FORCE` (plus `REMOVE_UNTRACKED` with untracked files, stash.c
  `reset_index_and_workdir`). Its checkout removes a non-folder where the restored tree has a
  folder (`checkout_action_with_wd_blocker`) and a folder where it has a file
  (`checkout_action_with_wd_dir`, removed with everything in it, a nested `.git` included),
  ignored or not; `wd_item_is_removable`, which protects nested repositories, only applies to
  worktree-only items. git's `reset --hard` deletes the same entries. Before a whole stash,
  `stash::entry_in_the_way` finds the first entry the reset would delete because it sits where
  the restored tree has a folder, where it has a file (folders only), or below a path it has as a
  file, and `save_stash` refuses: an untracked file with `UntrackedInTheWay`, only without
  "Include untracked files" (with them it is in the stash); an ignored file or folder with
  `IgnoredInTheWay` and an untracked nested repository (a folder with a `.git`) with
  `RepositoryInTheWay`, in both modes, since neither is ever stashed. Ignored folders are
  checked whole (`recurse_ignored_dirs(false)`), so unrelated ones such as `target/` cost one
  status entry. The restored tree is HEAD's; with keep-index the index's too: libgit2 1.9.6
  resets once, to the index commit (stash.c l.751), but `git_checkout_tree` keeps HEAD as the
  checkout baseline, so an entry in the way of a path HEAD has and the index deletes is still
  removed (git's keep-index stash deletes it too). The path-limited stash checks only its own
  tracked paths (`UntrackedInTheWay`, `FolderIsNowAFile`, `DirectoryReplacedNonDirectory`).
  Under `core.ignorecase` paths compare case-insensitively (`docs` over `Docs/f`). An untracked
  symlink is skipped there: the hazard route refuses it as `BeyondSymlink`. A file removed from
  the index and edited (`git rm --cached d`, status `INDEX_DELETED | WT_NEW`) is not refused.
- A file removed from the index but not ignored (`git rm -r --cached d`, then edited). libgit2
  1.9.6 builds the stash's worktree tree from an index-to-worktree diff without
  `RECURSE_UNTRACKED_DIRS` (stash.c l.391). For `d/f` it reports `d/` untracked and `d/f`
  deleted, and `stash_delta_merge` (l.360) only joins the two for the same path, so the edit
  was lost: Pop deleted `d/f`, and with keep-index the reset deleted it at once. With untracked
  files `build_untracked_tree` (l.292) does recurse, so the edit landed in the untracked commit
  (a top-level `f` in both trees), and the apply merged it against HEAD's version: conflict
  markers and `WouldOverwrite`. `save_stash` therefore sends a whole stash with any such
  non-folder through the path-limited stash. The check (`edit_removed_from_index`) costs a
  HEAD-to-index diff plus one no-follow stat and one ignore check per staged deletion, with no
  worktree scan. The path-limited stash records the file once, as a tracked change: the edit in
  the worktree tree, the index commit without it, never in the untracked commit. Then it puts
  HEAD's version back in the worktree and HEAD's entry back in the index (with keep-index the
  index has no entry, so the file is deleted, as with git). Pop brings the edit back; with
  "Restore staged changes" the removal from the index too (`git stash pop --index`). Deliberate
  difference: git's `stash -u` records the edit in both trees and its own pop then fails;
  Browsitory's stash pops in both. Known limitation: the path-limited stash's own refusals
  apply on this route. For example, a file removed from the index plus an unrelated tracked
  file `t` that is now a folder gets `DirectoryReplacedNonDirectory` for `t`, which libgit2's
  whole stash would have handled. A folder that replaced a regular file is no longer one of them
  when it holds only untracked files (#207, above).
- Stash lines (#1320, `stash::stash_lines`) is `git stash push -p` for lines of one hunk of a
  tracked file's unstaged diff, built like the path-limited stash: the hunk is found again
  (`stage::find_hunk`, its shown lines compared as for line staging) and the selection written
  as a forward and a reverse one-hunk patch (`line_patch`). The reverse is checked against the
  working tree before anything is written; the forward is applied to a tree holding only the
  file's index blob (`apply_to_tree`). The stash's working-tree tree is HEAD's with that result,
  its index commit HEAD's with the file's index entry (git's `-p` records the whole index; with
  nothing else staged the two are the same tree, which the tests compare with
  `git stash push -p`), pushed with git's reflog message. Then the reverse is applied to the
  working tree; the index is left alone (`-p` implies `--keep-index`). The worker records the
  work-tree part as a discard (`FullUncapped` storing the file, `worktree_only`) and gates it as a
  stash save; `refs/stash` is not in undo snapshots, so Undo keeps the stash. A later pop over
  the file's other changes is refused (`WouldOverwrite`), as `git stash pop` refuses it.
- The path-limited stash's revert (`git_checkout_tree` with the reverted paths) updates the
  index only for the files it writes. A path removed from the index whose worktree file already
  matches HEAD (an unedited `git rm --cached f`, or the unedited `d/g` of `git rm -r --cached
  d`) stayed removed, so Pop refused with `StagedChanges` (#248). After the checkout it now puts
  HEAD's entry back for every reverted path HEAD has as a file or link. HEAD may have a folder
  or submodule at a path whose index entry was a staged file; that path is skipped. It does
  this entry by entry, not with `reset_default`, which takes pathspecs (`[ab]` would also
  unstage `a` and `b`). A replaced entry keeps its assume-unchanged and skip-worktree flags;
  intent-to-add is dropped.
- `save_stash` refuses any stash while the index has conflicts (`ConflictsBeforeStash`),
  before choosing a route. libgit2's whole stash and git refuse too ("cannot create a tree from
  a not fully merged index"). The path-limited stash (Stash file…, and Stash all on the hazard
  or #247 routes) would otherwise record the file with its markers and put HEAD's entry back in
  the index. The merge would stay in progress, so the next commit would drop the other side.
  The index is re-read first (`read(false)`), so a conflict from a terminal merge counts.
- Repositories and ignored files in an untracked folder. With untracked files, libgit2's reset
  (`REMOVE_UNTRACKED`) removes an untracked folder whole (`checkout_action_wd_only`);
  `wd_item_is_removable` only spares a folder that itself holds a `.git`, so `vendor/lib/.git`
  below the untracked `vendor/` was deleted with its history, and so were ignored files such as
  `vendor/x.o`. git's `stash -u` keeps both (`git clean -d` skips nested repositories and
  ignored files). `save_stash` sends such a stash (Include untracked on, an untracked repository
  or an ignored entry below a folder that the index or HEAD has no path in) through the
  path-limited stash, as it does for symlink hazards (`kept_entry_in_untracked_folder`): it
  stashes the same files git does and deletes only those. An untracked folder holding only
  ignored entries doesn't count: libgit2's iterator reports it as ignored and leaves it. Known
  limitation: on that route the path-limited stash's own refusals apply (a folder that replaced
  a tracked file is stashed only when it holds just untracked files, #207). Before, the stash
  succeeded and deleted the nested repository or ignored files.
- An ignored file that is also `INDEX_DELETED` (`git rm --cached .env`, then ignored, then
  edited) is not in libgit2's stash (its worktree commit skips ignored files; git records it),
  and the reset writes HEAD's version over it (with keep-index it deletes it); Pop then deletes
  it. For a folder ignored as a whole (`git rm -r --cached build`, `build/` ignored) status
  (`recurse_ignored_dirs(false)`) flags only the folder entry `IGNORED`; its files show up as
  plain `INDEX_DELETED`. `entry_in_the_way` therefore refuses with
  `StashError::IgnoredOverwritten` for any `INDEX_DELETED` entry without `WT_NEW` whose worktree
  path is a non-folder (one no-follow stat per staged deletion) and a restored file, in both
  modes. It names the ignored folder when the file is inside one. Stash file… refuses its
  selected staged deletions by the same rule, on the same whole-worktree status
  (`WorktreeScan::ignored_overwritten`, #259); the path-limited status can't tell, since with
  untracked files left out it never reports `WT_NEW`. Stashing such a file would put HEAD's
  entry back in the index, so a pop without "Restore staged changes" would leave it tracked
  again with its local edit unstaged; `git stash push -- .env` refuses too ("did not match any
  file(s) known to git").
- A gitlink in the index that HEAD doesn't have (`git add lib` on a nested repository, or `git
  submodule add` before the commit) makes libgit2 1.9.6's stash fail with "cannot create blob
  from '…/lib': it is a directory" while the folder is there; without the folder the stash
  succeeds but leaves the gitlink staged, so Pop refuses. `save_stash` checks the index first
  (`refuse_staged_repository`) and refuses a whole stash, or Stash file… on that path, with
  `StashError::NewSubmodule` (a `submodule.*.path` in `.gitmodules` names it),
  `EmbeddedRepository` (the folder holds a `.git`) or `NewGitlink`; nothing is written. git
  stashes the gitlink and keeps the folder (#244). A gitlink HEAD already has, changed or not,
  stashes fine: the stash records the outer gitlink only and never moves the nested
  repository's HEAD or touches its files (git doesn't recurse into it either).
- Stash file… on a staged rename's new path also stashes the old path's deletion
  (`with_rename_partners`, renames detected HEAD to index as in `status::status`; #152). If the
  worktree has something at the old path again, picking only the new path refuses
  (`RenameSourceRecreated`) instead of stashing and overwriting it; picking the old path
  stashes both. Stash all on the path-limited route selects every change, so it never refuses
  this: the new file at the old path is stashed like any edit to a file removed from the index
  and comes back on Pop. Submodule renames aren't paired (the new gitlink is refused first), nor
  are paths that aren't UTF-8 (skipped everywhere in the path-limited stash).
- Stash file… refuses a case-only rename (`git mv README readme`; `CaseOnlyRename`,
  `refuse_case_only_rename`) where names fold. libgit2's ignore-case index (`core.ignorecase`)
  finds one name as the other, so the stash's index tree held both names and the revert changed
  nothing. "Case-only" means what libgit2 compares as one entry (`icase_index_key`):
  `strcasecmp`/`git__strcasecmp` and a `git__tolower` hash (index.c, index_map.c), ASCII letters
  only, byte by byte; on macOS and Windows also what the drive takes for one file (`stash_fold`,
  #389). Seen on CI with a rename made by `mv` (`git mv` refuses where the drive folds) and
  staged by libgit2: APFS folds `Straße`/`Strasse`, `Café`/`CAFÉ` and NFC/NFD spellings
  (`worktree_guard::fold_name`); NTFS only `Café`/`CAFÉ` (letter-by-letter simple upper case,
  `ntfs_fold`), not `ß`/`ss` or NFC/NFD. libgit2 kept the two names apart, so Stash all refused
  with a misleading `IgnoredOverwritten("Straße")` (the deleted old name found the file) and
  Stash file… with that or `RenameSourceRecreated`; now they get `CaseOnlyRename` like `README`
  → `readme`. NFC/NFD only matters with `core.precomposeunicode` off: on (git's and libgit2's
  default on macOS) both read the NFD name as NFC and see no rename. On Linux with
  `core.ignorecase` the drive and libgit2 keep all of these apart and they stash normally
  (`a_unicode_rename_the_drive_keeps_apart_stashes_normally`, which also covers `ß` and NFC/NFD
  on Windows). `git add -A` after such an `mv` keeps the old name (its lstat finds the file) and
  adds the new one, so the index holds two names of one file. Stash all handles that (libgit2's
  reset removes the new name before writing the old one; Pop restores both entries), but Stash
  file… on either name deleted the shared file until Pop, or wrote a stash that changed nothing
  and Pop refused, so it refuses with `CasePair` (below). The check runs before the
  ignored-file check, since the staged deletion `Old` can find a file at `Old` (the new `old` on a drive that folds names, or an ignored
  `Old` beside it) and would look like an ignored file removed from the index. "Where names
  fold" is `worktree_guard::try_folds_case`, as for every stash check (#337, #369): macOS, Windows, or
  `core.ignorecase`. The stash never probes the drive (`dir_folds_case`), so on a Linux
  casefold folder or a vfat mount without `core.ignorecase` the check doesn't run. Stash all
  refuses them too (#370; `refuse_staged_case_only_rename`, before `entry_in_the_way` and any
  write): the index has a path HEAD doesn't, and HEAD a path differing from it only in case
  (`stash_fold`) that the index doesn't. Through libgit2's stash, Linux with `core.ignorecase`
  wrote a stash whose index tree held both names and left the rename in place, and on macOS and Windows
  the deleted `Old` found the file `old` (`IgnoredOverwritten("Old")`, seen on CI). `git stash`
  stashes the rename and puts `Old` back on all three (on macOS its worktree tree holds both
  names); libgit2's stash can't, and the path-limited route refuses as
  Stash file… does, so refusing is the consistent fix.
- A case pair (`A` and `a`, committed on a case-sensitive drive, then `core.ignorecase` on; on
  macOS and Windows such a pair can't even be checked out) is no rename, but libgit2 1.9 can't
  stash around it either (#392). Its forced checkout of HEAD (stash.c
  `reset_index_and_workdir`, `GIT_CHECKOUT_FORCE`) keeps only one of the two in its ignore-case
  index, even with nothing to check out
  (`libgit2_forced_checkout_drops_one_of_a_case_pair_under_ignorecase` pins this): the other
  became a staged deletion. Whether its file was deleted too depended on the order the
  directory lists the two names in: the workdir iterator sorts with plain `strcasecmp` and no
  tie-break (`filesystem_iterator_entry_cmp_icase`, iterator.c), the tree iterator breaks ties
  case-sensitively, so on a tmpfs (newest first) or an ext4 htree (hash order) the walk paired
  the tree's `A` with the file `a` for some names and not others. Locally (tmpfs and ext4, all
  26 letter pairs, both write orders) the index lost one entry every time and the file only for
  some names, which is how the ubuntu-latest runner could delete `a` where a local run kept the
  file (the runner's report is #392). The path-limited
  stash's checkout of a pair member did the same (one entry dropped, sometimes the file
  deleted, Pop then refused with `StagedChanges`). git keeps both. `save_stash` therefore
  refuses with `StashError::CasePair` where names fold (`try_folds_case`), before anything is
  written: Stash all when HEAD or the index holds two paths `icase_index_key` takes for one
  (checked after the rename check, so a case-only rename keeps its `CaseOnlyRename`), Stash
  file… when it picks one of them (`refuse_case_only_rename` tells a pair, two names in HEAD or
  in the index alone, from a rename, one name in each; there by `stash_fold`, so on macOS and
  Windows also two names only the drive folds, see above). Stash file… on other paths keeps the
  pair, since its checkout is limited to the stashed paths. Only whole paths count: `D/f` and
  `d/g` are two entries to libgit2 and stash normally.
- libgit2's stash apply checks the untracked tree out *before* the tracked changes (git does it
  the other way round), and merges it against the **index** (`merge_index_and_tree(NULL,
  repo_index, untracked_tree)`, stash.c l.1117), which still has every tracked path the stash
  deletes. So two stash shapes can't be applied through it: an untracked file `d` with the
  deletion of the folder `d/` (#186; libgit2 reported success and left `d~Stashed changes`, a
  pop dropped the stash) and the mirror, an untracked `d/x` with the deletion of the file `d`
  (#206; checked out as `d~Updated upstream` with success). `apply_stash` detects them before
  anything is written (`untracked_file_over_folder`: an untracked file's path is a real folder
  and the stash recorded that swap, its base has the folder and its worktree tree doesn't;
  `untracked_below_tracked_file`: an untracked file has a proper prefix that is a stage-0 index
  path) and applies them itself in git's order (`apply_in_order`, #229). It redoes libgit2's
  merges with HEAD's tree for the index (both require them to match, else `StagedChanges`): the
  worktree tree onto HEAD against the stash's base, and the index to leave behind, the index tree
  with "Restore staged changes" (a conflict is `IndexConflict`) or else HEAD plus the stash's new
  files (`stage_new_files`). Then one safe checkout writes the merge and the untracked files
  together, labels "Updated upstream"/"Stashed changes"; libgit2's checkout removes before it
  writes, so the folder (or file) is gone before the file (or folder) appears. The index
  becomes the merge when it has conflicts, else the unstashed index, else stays; unchanged
  entries keep their stat cache. A checkout stopping part-way is rolled back (#321). Only these
  shapes take the route; every other stash keeps libgit2's apply (owner decision on #229).
  Refused before writing: an untracked file at or above a path the merge keeps
  (`FileReplacedFolder(path)`, HEAD changed a file of the folder since;
  `UntrackedBelowTrackedFile`, a file `d` committed after stashing or changed by HEAD since,
  reported also when the index differs from HEAD), a real folder at an untracked file's path
  that holds anything HEAD hasn't as a file (`UntrackedOverFolder`: an untracked, ignored or
  nested-repository entry; libgit2's safe checkout doesn't refuse that and fails with "Is a
  directory"), a file/folder collision in the merge (`FileFolderConflict`) and a case pair
  brought in. A local edit in the way is `WouldOverwrite`. Where names fold
  (`try_folds_case`), paths compare folded (`fold_name`, whole components), so the mirror shape
  over the file `D` applies too (#234). Deliberate difference: `git stash pop` fails on the
  mirror shape (it restores untracked files first); Browsitory applies it. A folder that appeared
  after stashing gets `UntrackedOverFolder` ("move the folder first"), as before.
- libgit2's stash apply fails with "odb: cannot read object: null OID cannot exist" for a stashed
  file whose directory is a symlink in HEAD; `apply_stash` maps it to
  `StashError::SymlinkReplacedByDirectory` (the stash is kept). A stashed untracked file below
  such a symlink is refused before that as `UntrackedBelowTrackedFile`.
- `Repository::stash_pop` drops the stash even when the apply left conflicts; Browsitory applies
  and drops itself. `stash_apply` refuses whenever the index differs from HEAD
  (`ErrorCode::Uncommitted`); `stash::apply_stash` maps that and the other refusals to
  user-facing `StashError` variants.
- `cleanup_state` (`git_repository_state_cleanup`) deletes every `state_files` entry:
  `MERGE_HEAD`, `MERGE_MODE`, `MERGE_MSG`, `REVERT_HEAD`, `CHERRY_PICK_HEAD`, `BISECT_LOG`,
  `rebase-merge/`, `rebase-apply/` and `sequencer/`. The last four belong to a `git bisect`,
  `git rebase` or `git cherry-pick A B C` running in a terminal, so `git-core/src` never calls
  it (#249; the test `no_cleanup_state_in_git_core_src` in `tests/bisect.rs` keeps it that way).
  The one place git-core deletes `BISECT_LOG` is `bisect::reset`, the app's `git bisect reset`
  (see "Bisect").
  An operation's own files are removed by `commit::clear_operation_files` (`MERGE_HEAD`,
  `MERGE_MODE`, `MERGE_MSG`, `AUTO_MERGE`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`; missing files are
  fine, every file is tried, the first error is returned). libgit2's mixed and hard `git_reset`
  also end with `cleanup_state`, so `reset::reset_to` does those two itself (forced checkout for
  hard, index from the target tree, move HEAD with git's "reset: moving to <id>" reflog message,
  `clear_operation_files`); a soft reset still uses `git_reset`, which cleans nothing. The index
  is written before HEAD moves, as `git reset` does and libgit2 doesn't (#796), so HEAD never
  names the target over the old index, and a failed index write leaves HEAD where it was. A ref
  that another git process holds locked stops it before anything is written (#1544, git writes
  first).
- `ORIG_HEAD` (#1355): libgit2 writes it only in `git_merge` and `git_rebase_init`, neither of
  which a fast-forward, a reset or Browsitory's own rebase goes through, so `orig_head::record`
  writes it (HEAD's commit; on an unborn branch it is deleted, as `git reset` does) where git
  does: `reset_to` before HEAD moves (every mode), `start_merge` once the target is resolved
  (also up to date, refused by `--ff-only` or a checkout, or squashed), `pull_after_fetch` when
  up to date (not for a rebasing pull of a branch ahead, which git's rebase leaves alone) and
  before a fast-forward's checkout, `start_rebase` after its refusals and `pre-rebase`, before
  the checkout (also pull's rebase, fold, autostash and `rebase.updateRefs` runs), and
  `rebase_merges` before it builds the new history. A merge into an unborn branch writes none,
  as git. Undo snapshots ignore it (`change_stamp`). Compared with git in `tests/orig_head.rs`.
- Fast-forward reflog messages (#1367) are git's: `merge <name>: Fast-forward` (the target as
  given, `origin/x` for a remote-tracking ref) and `pull: Fast-forward` (git's `pull` with no
  arguments; also "Pull → Merge", `MergeOptions::pull`, when it fast-forwards, #1406); a merge
  or pull into an unborn branch writes "initial pull". Compared with git in
  `tests/fast_forward_reflog.rs` and `tests/operation_reflog.rs`.
- Merge messages (#1401, `merge_msg`): a merge that stops for its commit replaces libgit2's
  `MERGE_MSG` with `git fmt-merge-msg`'s: `Merge branch 'x'` or `Merge remote-tracking branch
  'origin/x'`, ` into <branch>` unless a `merge.suppressDest` pattern (wildmatch, an empty value
  clears the list, `main`/`master` when unset) matches the branch (`HEAD` when detached), then
  with `merge.log`/`merge.summary` the merged commits' subjects in git's walk order (date, a tie
  in the order found; merge commits left out; `(n commits)` and `...` past the count). "Pull →
  Merge" (`MergeOptions::pull`, the wire's optional `pull`) is named as `git pull` names it,
  `Merge branch '<remote branch>' of <url>`, the branch found through the remote's fetch
  refspecs and the URL as `FETCH_HEAD` writes it (`transport_anonymize_url`, trailing `/` and
  one `.git` taken off). A tag (`refs/tags/<name>`, #1393) is `Merge tag '<name>'` (as
  `git merge <name>`), then an annotated tag's body up to its signature (git's
  `parse_signed_buffer`; git's commented signature check is left out), and lists under
  `* tag '<name>':`; a commit given by its full id is `Merge commit '<id>'` and `* commit
  '<id>':` (`start_merge` and `merge_preview` take both: `merge::resolve_target`; a full id is the
  commit even when a branch has that name, which still names the merge, as with git). Compared with git in `tests/merge_tag_or_commit.rs`. No
  `By`/`Via` lines: git writes them only for its editor. The message
  is built before anything is written; the file/folder conflict path uses it too. Every paused
  merge, cherry-pick, revert (with git's revert message, `-m`'s `reversing changes made to`
  included), pick or revert without committing, file/folder step and rebase step ends its
  `MERGE_MSG` with git's `append_conflicts_hint` (#1384): `# Conflicts:` and `#\t<path>` lines in
  the `core.commentChar`/`core.commentString` prefix (`#` for `auto`), after git's scissors line
  with `commit.cleanup=scissors`, right after the message (no line break added). Compared with
  git in `tests/merge_message.rs` and `tests/conflict_message.rs`.
- Pull into an unborn branch (#1366, git's `pull_into_void`): `pull_after_fetch` checks out the
  upstream's tree with the pull's safe checkout (`check_out_pulled_tree`, which names the files
  in the way) and creates the branch with "initial pull"; no `ORIG_HEAD`, autostash or
  `post-merge`. A pull that rebases refuses while the index has entries
  (`RemoteError::UnbornWithStagedChanges`), as git. `current_upstream` reports a configured
  upstream on an unborn branch with no counts, so the toolbar offers Pull there.
- Check out pull request (#1348): `PullRequest` carries the head repository (GitHub
  `head.repo.full_name`, `null` for a deleted fork; Bitbucket `source.repository.full_name`) and
  whether it is the base's. `fetchPullRequest` (`Command::FetchPullRequest`, a transfer like a
  pull: free of the undo stack, its reply at the end) builds a `remote::PullRequestSource` from
  it (`PullRequestCheckout::source`): GitHub's `refs/pull/<n>/head` into
  `refs/remotes/<remote>/pr/<n>` (and the source branch into its tracking ref for a
  same-repository one), Bitbucket's source branch, or a Bitbucket fork's branch from
  `forge::fork_url` (the remote's URL with the fork's `owner/name`) into `refs/remotes/pr/<n>`.
  `fetch_with` takes these explicit refspecs (and the URL, as an anonymous remote with the named
  remote's credentials and settings), checks that the remote advertises every source ref before
  it downloads, and never prunes. A provider's branch name reaches a refspec only when
  `Branch::name_is_valid`. `setPullRequestBranch` (one undo step, `RefsAndIndex`) makes
  `pr/<n>-<source>` with its upstream written to config, fast-forwards it, resets it only when
  asked, and never moves a branch checked out here or in another worktree; the frontend then
  switches with `switchBranch`, so the usual switch rules and dialogs apply.
- Merge preview (#1346, `merge::merge_preview`, `getMergePreview`): read-only. Up to date and
  fast-forward come from `merge_analysis`; the incoming count (a revwalk), the files (merge base
  to theirs, `find_similar`, per-file line stats) and the conflicts each start only while the
  worker's 1 s budget (`MERGE_PREVIEW_BUDGET`) lasts, and the walk and the file loop also stop
  when it runs out (`None`, "couldn't check in time"). libgit2's in-memory merge itself can't be
  interrupted. The conflicts are the merge's own: `refuse_unsafe_merge` (and the other refusal
  checks `start_merge` makes) run as for the real merge, the file/folder recording is applied to
  the in-memory index, and a refusal is reported as its text (`refusal`) instead of conflicts.
- `cleanup_state` does not remove `SQUASH_MSG` and neither does `clear_operation_files`;
  `merge::clear_squash_message` does, after a commit, an abort, a reset or an undo.
- During a terminal `git rebase` or `git am` libgit2 reports `RebaseMerge`/`RebaseInteractive`/
  `Rebase`/`ApplyMailbox`/`ApplyMailboxOrRebase`, whatever else is paused (it checks the rebase
  folders first), so `HeadInfo.operation` is `None` even while git's `MERGE_MSG` for a
  conflicted step exists. `repo::terminal_rebase` reads git's folders itself (see "Terminal
  rebases").
- `repo.state()` checks the rebase folders, then `MERGE_HEAD`, `REVERT_HEAD` (+
  `sequencer/todo` → `RevertSequence`), `CHERRY_PICK_HEAD` (+ todo → `CherryPickSequence`), and
  only then `BISECT_LOG` → `Bisect`. So a bisect is hidden by any other paused operation, and a
  terminal sequence paused between steps (`sequencer/todo` without a pick head) is `Clean`
  (`pick::terminal_sequence` reads the sequencer files instead, see "Cherry-pick sequences").
  `repo::no_operation` (`Clean | Bisect`) is the "nothing in progress" check everywhere: git
  allows picks, reverts, rebases, reset, amend and commits during a bisect (#250). A merge or
  pick paused during a bisect still reads as that operation. `repo::head_info` reports the
  bisect separately (`HeadInfo.bisect`, from `BISECT_LOG` and `BISECT_START` in `repo.path()`,
  so per worktree).
- `git_merge` ignores the merge analysis: called when a fast-forward is possible it still writes
  `MERGE_HEAD`, which is what `FastForward::Never` relies on.
- **libgit2 misses a file/folder conflict when a name sorts between (#410).** libgit2 1.9 finds
  a file/folder conflict only when the file and the folder's entries are neighbours in sorted
  order. `c` < `c.txt` < `c/g` (`.` sorts before `/`): merging a side that deletes `c.txt` and
  adds `c/g` into a HEAD that added the file `c` gives a merged index with both `c` and `c/g` at
  stage 0 and no conflict (without `c.txt`, `ab` against `ab/g`, it records the conflict `ab`
  and checks the file out as `ab~HEAD`). git reports "CONFLICT (file/directory)", merges `c/g`
  and leaves HEAD's file as the conflict `c~HEAD`. With libgit2 a cherry-pick, revert or rebase
  step committed a tree without the file `c` while the work tree kept `c` and never got `c/g`;
  a merge (squash, a diverged pull's merge) and a stash apply stopped part-way with "failed to
  make directory 'c': directory exists". Every operation that writes a libgit2 merge checks its
  in-memory merge (`merge_commits`, `cherrypick_commit`, `revert_commit`; for a stash
  `merge_trees` redoing `git_stash_apply`'s merges against HEAD's tree) before anything is
  written. `file_folder::find_file_folder_conflict` finds an entry `p` while another entry lives
  below `p/`, where `p` is a stage-0 entry or a conflict entry without a stage 2 (see the file
  coming in over a folder, below); libgit2's own conflict entry `p` with HEAD's side (stage 2)
  next to `p/…` is left alone.
  Each operation then produces git's outcome itself (#416), without libgit2's
  `merge`/`cherrypick`/`revert`/`stash_apply`, whose checkout of such an index fails.
  `file_folder::check_out_as_conflicts` rewrites the merged index (`record_as_conflicts`: the
  stage-0 `c` becomes `c~<our label>` at stage 2, "added by us", or `c~<their label>` at stage 3
  when the file comes from the other side; a `/` in a label becomes `_` and a taken name gets
  `_0`..., as git does), makes it the repository's index and checks it out safely (`c/g` is
  written, HEAD's file moves to `c~HEAD`), rolled back by `partial_checkout` when it stops
  part-way (#321/#329). The conflict is a stage-2-only (or stage-3-only) entry, "added by
  us/them" like git's own. git's labels: `HEAD` for ours; the branch for a merge,
  `<short id> (<subject>)` for a cherry-pick or rebase step, `parent of <short id> (<subject>)`
  for a revert; `Updated upstream`/`Stashed changes` for a stash.
  - **A file coming in over HEAD's folder (#607)**: here libgit2 does find the conflict, but
    records the incoming file only as a conflict entry at `c` (stage 3, "added by them"; stages 1
    and 3, "deleted by us", when HEAD deleted a file the other side changed) next to the folder's
    entries at stage 0. With a name sorting between them (`c.txt`), its checkout then writes the
    file over the folder and fails on Linux ("could not open 'c' for writing: Is a directory",
    while on macOS libgit2's own checkout got through in CI); without
    one it writes the file as `c~<its own label>` but leaves the conflict at `c`. git moves the
    conflict stages to `c~<their label>`. `record_as_conflicts` does the same: the entry keeps
    its stages and moves to `c~<their label>`, checked out as above.
    `libgit2_still_writes_a_file_coming_in_over_a_folder_onto_the_folder` pins the libgit2 side.
  - **Merge, squash, cherry-pick and revert**: the caller writes the operation's state files as
    libgit2 would (`MERGE_HEAD`/`MERGE_MODE`/`MERGE_MSG`, or `CHERRY_PICK_HEAD`/`REVERT_HEAD`/
    `MERGE_MSG`; a squash only `SQUASH_MSG`), so Abort (`reset --merge` semantics, via the index
    diff) works as for any other conflict. A pick's checkout allows conflicts (skips a file with
    local changes in the way) as libgit2's pick does; a merge's refuses, as libgit2's merge does.
  - **Rebase steps**: the rebase is Browsitory's own (`advance` picks each step with libgit2's
    `cherrypick`, no `rebase-merge/`), so `rebase::stop_at_file_folder_conflict` writes
    `CHERRY_PICK_HEAD` and `MERGE_MSG` like the pick and stops the step at a conflict
    (`RebaseStop::Conflict`): Continue lands the resolved index, Abort goes back to the branch.
  - **Stash apply/pop**: `stash::file_folder_merge` redoes libgit2's merge of the stash's
    worktree tree against HEAD's; `apply_with_file_folder_conflict` checks it out with the
    stash's untracked files (written and rolled back with it, then dropped from the index; an
    untracked file at a path the merge holds is still refused with `FileFolderConflict`). As
    git, a conflicted apply leaves the merged changes staged, and a pop keeps the stash. A
    local change or an untracked file in the way refuses (`WouldOverwrite`), as libgit2's apply
    does. With "Restore staged changes" (`--index`) a collision in the index tree's merge is
    refused as `IndexConflict`, as `git stash apply --index` refuses it ("Conflicts in index.
    Try without --index."); one only in the worktree tree's merge gives the conflict without
    the index, as git's "Index was not unstashed."
  The test
  `libgit2_still_merges_a_file_and_a_folder_without_a_conflict` (`tests/file_folder_conflict.rs`)
  pins the libgit2 behaviour: when a libgit2 update fixes it, that test fails and the guard can
  give way to libgit2's conflict.
- **Settings written without a value** (`flag` alone in a config file, boolean true to git)
  crash libgit2 (a null dereference, SIGSEGV: the worker process dies, not the command) wherever
  it matches a value pattern against one or reads its value unchecked: `git_config_set_multivar`
  and `git_config_delete_multivar` on a setting with that name (`git_remote_create` adds its
  `fetch` that way; `git_config_rename_section` rewrites every setting of a section so), any
  `branch.*.remote` in `git_remote_rename`/`git_remote_delete` (#1180), `merge.default` at the
  start of every merge, in memory too (`git_merge_trees`, `git_merge_commits`, `git_merge`,
  cherry-pick, revert, stash apply, unless the caller names a driver, which git2 can't), and
  `merge.conflictstyle` at the start of every checkout whose options name no conflict style
  (Browsitory's, and libgit2's own in stash save, `git_apply` to the work tree and
  `git_worktree_add`) (#1182). `git_config_set_string` and `git_config_delete_entry` are safe
  (no pattern), and so are the other settings these paths read (`merge.renames`,
  `merge.renamelimit`, `diff.renames`, `diff.renamelimit`, `merge.ff`, `diff.ignoresubmodules`,
  the `core.*` checkout settings), each checked in a child process. `git_core::valueless_setting`
  refuses, naming the setting as git does ("missing value", "bad config variable"), before
  anything changes: a valueless `branch.*.remote` (Rename/Remove remote), a left-over
  `remote.<new>.fetch` (Add remote), and a valueless `merge.default` (`refuse_for_merge`) or
  `merge.conflictstyle` (`refuse_for_checkout`) at the start of every command that merges or
  checks out. The leftover check that compares HEAD with an in-memory pick or revert
  (`head_info`, Commit) counts the operation as still paused instead (`can_merge_in_memory`).
  Clone and Update submodule check out in another repository (#1189): a clone, and a
  submodule's first clone, refuse a valueless conflict style in the user's and the system's
  config (`Config::open_default`, all the new repository has; `refuse_for_new_checkout`, before
  the destination is made); Update submodule of a checked-out one refuses it in the submodule's
  own repository (`refuse_for_checkout` on it). A clone's refusal crosses IPC as the
  `CloneError` kind `ValuelessSetting`. The refusal names the level the setting is in, with the
  `git config` flag that edits it (`--global` for the global and XDG files, `--system`).
- **Branch and remote sections**: libgit2's `git_config_rename_section` picks a section's
  settings with the unanchored pattern `<section>\..+`, in every config file: deleting branch
  `a` removed branch `a.b`'s settings, renaming remote `origin` garbled
  `browsitory.remote.origin.*`, and a setting of the section in the user's own config made the
  command fail halfway (#1181). So Delete/Rename branch and Rename/Remove remote don't use
  libgit2's branch delete and move or remote rename and delete: `git_core::config_section`
  removes and moves exactly `<section>.<variable>` (a variable never holds a dot) of the
  repository's own file, as `git branch -D/-m` and `git remote rm/rename` do, without a value
  pattern for a single value (one written without a value is removed as is; a rename writes it
  as `true`, what git reads it as, where git keeps the bare line). A setting with several values,
  one of them without a value, is refused. The ref moves first, then the settings. Rename remote
  also rewrites each fetch refspec's `:refs/remotes/<old>/`, moves `refs/remotes/<old>/*` when it
  rewrote one, and renames the remote in `branch.*.remote`, `branch.*.pushRemote` and
  `remote.pushDefault`; Remove remote deletes only the remote-tracking refs a fetch refspec of
  the remote (and no other remote's) stores into under `refs/remotes/` (libgit2 deleted local
  branches its push refspec named) and the settings naming it. Undo's own settings snapshot and
  restore match a branch's settings the same way (#1151) and never remove a setting without a
  value. The tests (`tests/valueless_config.rs`, `tests/config_sections.rs`) run each crashing
  command in a child process, so a crash fails the test instead of the test binary, and compare
  the branch and remote commands with the git CLI on a copy of the repository.
- **Worktree prune and submodules** (#1327): libgit2's `git_worktree_prune` deletes the work
  tree and `<commondir>/worktrees/<name>` recursively, and a linked worktree keeps its
  submodules' repositories there (`modules/<name>`), with their local branches and stashes.
  `worktree::remove_entry` therefore refuses first, as `git worktree remove`'s
  `validate_no_submodules` does: a gitlink in the worktree's index whose folder holds a `.git`,
  or a non-empty `modules` folder (a deinitialized submodule keeps its repository there). Unlike
  git it refuses when the work tree folder is gone too; **Prune worktrees** (`git worktree prune`)
  still removes such an entry. There is no forced removal; the message points to
  `git worktree remove --force`. `tests/worktree_submodules.rs` compares with the git CLI.
- **Short ref names resolve in DWIM order** (#1331): `revparse_single("origin/x")` tries
  `refs/origin/x`, `refs/tags/origin/x`, `refs/heads/origin/x`, then `refs/remotes/origin/x`,
  as git does (which warns "refname is ambiguous"). The frontend therefore passes full ref names
  (`refs/remotes/<remote>/<branch>`, `refs/heads/<name>`) as start points and rebase targets,
  keeping the short names for labels.
- **Commit against the working tree** (`diff::compare_working_tree*`, #118): libgit2's
  `diff_tree_to_workdir_with_index` composes tree → index and index → working tree, so it lists
  a path whose index entry differs from both sides (a staged edit undone on disk, a
  `git rm --cached` file still there, shown deleted without its untracked copy), and its rename
  detection pairs untracked files only with `for_untracked`. `diff_tree_to_workdir` ignores the
  index but hashes every file it compares (25 to 50 times slower here, 1,600 files) and goes
  by the ignore rules alone. `tree_to_working_tree` uses the composition only to find the
  paths that may differ, compares just those directly, and keeps the composition's answer for
  an ignored path that only one of the tree and the index has. The result is what
  `git add -A` on a copy of the index followed by `git diff --cached -M <commit>` says, which
  `tests/compare_working_tree.rs` checks with the git CLI.
- **Commits on each side of a compare** (`compare_commits`, #1397): two walks, `left` hiding
  `right` and the other way round, each sorted as the graph sorts (`TOPOLOGICAL | TIME`). The
  cherry mark uses libgit2's `git_diff_patchid`, which matches `git patch-id --stable`: every
  commit of the smaller side gets one, a commit of the larger side only when it touches exactly
  the same paths (the rebase's `change_of`; the tree comparison is cheap, the patch id reads
  every blob), as git's `--cherry-mark` does. Merge commits and commits that change nothing get
  none. A marked commit names the newest commit of the other side with the same patch id. The
  whole walk runs for every page (the totals and the marks need it); the frontend asks for 100
  more commits a side at a time. `tests/compare_commits.rs` compares with
  `git rev-list --cherry-mark --left-only/--right-only --date-order`.
- **Renames in a commit's files and line counts** (`diff::detect_commit_renames`, #709): the
  commit's file list (`commit_changed_files`) and `commit_stats` read one diff, so a rename is
  one entry in both, counted as `git diff --numstat -M` counts it. libgit2's `find_similar`
  compares every removed file with every added one, its `rename_limit` is only a per-file cap,
  and it doesn't read `diff.renameLimit` the way git does. So: an exact-only pass first (ids
  compared, skipped above `EXACT_RENAME_PAIRS` = 5000 × 5000 pairs, where git would still hash
  them), then git's rule on what is left (removed × added over `diff.renameLimit` squared,
  default 1000, 0 meaning 32767: skip the similarity pass), with libgit2's own cap lifted since
  these limits bound the work. Skipping sets `renames_skipped`, which the details show. No copy
  detection (git's default `diff.renames=true` has none). `commit_stats` checks its file cap on
  the diff before pairing. `tests/commit_renames.rs` compares both with the git CLI.

## Threading model

`git2::Repository` **is** `Send` (libgit2 handles can be moved between threads, and `git2`
carries an `unsafe impl Send` to say so) but it is **not** `Sync`: a `&Repository` must never
be used from two threads at once. So the handle can be *given* to exactly one thread, but not
*shared*. That rules out the obvious Tauri shape — managed state requires `Send + Sync`, so a
bare `Repository` can't be `State` at all, and `State<Mutex<Repository>>` (which does satisfy
`Sync`) would funnel every concurrent command invocation through a single lock held for the
duration of blocking git work.

The `!Sync` constraint is what message-passing answers. Each opened repository gets one
dedicated OS thread (`crates/repo-service/src/worker/mod.rs`'s `Worker::spawn`) that opens its
own `Repository` handle and owns it exclusively for the thread's lifetime — the handle is moved
in once and never shared by reference. Tauri commands (`crates/tauri-app/src/commands/mod.rs`)
send a `Command` enum value over a `std::sync::mpsc` channel to that thread and receive the
result over a per-call reply channel; only owned, `Send` command/reply values cross the boundary.
Commands clone the channel `Sender` out of the state mutex and drop the guard before blocking
on a reply, so one slow repository operation can't serialize unrelated commands. One worker
thread per open repo also means multiple repos never contend on a shared handle. The thread's
state and loop are `worker/worker_loop.rs`'s `WorkerLoop`: its `step` takes the state lock
(`acquire`), does the undo bookkeeping and operation gate (`before`), runs the command
(`dispatch`, the `match` over `Command` in `worker_loop/dispatch.rs`), then finishes the undo
entry and releases the lock (`after`) (#486).

The worker's `Repository` keeps one index object in memory, shared by every command, and libgit2
writes that copy out whole; git commands read the index file first. So `before` re-reads it
(`index.read(false)`, a stat call when the file is unchanged) ahead of every command, and no
write saves a copy older than what a terminal or another tool staged since (#1167; before, only
an undo snapshot or a status read re-read it, and there is no snapshot while an operation is
paused). A command whose write fails reads the index back from disk (`index.read(true)`), so a
failed change doesn't stay in memory for the next write to save (#1166): `stage_file`,
`stage_paths`/`unstage_paths`, `unstage_file`, and `index_marks::reset_index_to_tree` (Reset,
Abort, Undo).

**Reads during a transfer (#734).** A fetch, pull or push runs on a helper thread with its own
`Repository` (`worker/transfer_thread.rs`), and the worker waits for it. While it waits, the
worker's own handle is idle, so the wait serves reads on it: each poll takes the queued commands,
runs those `policy` places on `Lane::Read` at once (`worker_loop/read.rs`: the reads a refresh
makes, a commit's files and diffs, blame, history, search, compare, stash files, the diff tool,
Save file version, forge detection, undo state) and keeps every other command, in order, for after
the transfer (`WorkerLoop::deferred`). A read served there takes no state lock, does no undo
bookkeeping and isn't gated; idle, a read runs through `step` as before. So a read may answer
before a write sent earlier but not answered yet (nothing orders unanswered commands), never
overlaps the worker's own writes (one thread), and only overlaps a helper's network phase: a new
pack renamed into place, then remote-tracking refs, never the index, work tree, HEAD or
configuration. A pull's merge and `post-merge` hook, commit hooks and signing run on the worker,
so reads still wait for them. A long read delays the wait's next poll (progress, and giving up on
a connecting or stalled transfer) by its own run time.

**Stopping at exit (#965, #1131).** When the desktop app's last window closes, it quits or it
restarts for an update, the process would end every worker thread wherever it is; one cut off in
a libgit2 write leaves `.git/index.lock` (or a ref lock) behind, and every later git command in
the repository fails on it. So `exit.rs` calls `WorkerRegistry::stop_all` with `EXIT_GRACE` (5 s,
like the extension's `SIDECAR_EXIT_GRACE_MS`, #961) before every exit: from the `RunEvent::Exit`
handler, and from the drop of a resource it keeps in the app's resource table, which
`AppHandle::cleanup_before_exit` empties on every exit path. That second hook is the one that
counts for "Restart to update" on Windows: `tauri-plugin-updater`'s install there runs only
`cleanup_before_exit` and then `std::process::exit`, without a `RunEvent::Exit` (on macOS and
Linux `relaunch` goes through `request_restart`, which delivers it). The wait runs once
(`OnceLock`), whichever asks first. When `ShellExecuteW` then fails to start the installer
(a declined UAC prompt), `install` returns the error and the process keeps running, its window
hidden, its workers stopped and its resource tables empty, the downloaded update included
(#1194). The banner then calls `recover_from_failed_update`, which shows the window again when
that `OnceLock` is set and answers whether it was; if so, the banner offers only "Restart
Browsitory" (the process plugin's `relaunch`), as retrying the install can't work any more. Each worker finishes
the command it is running (a transfer included, with the reads its wait serves) and starts no
other (`worker/lifecycle.rs`; the commands still queued are answered `WorkerStopped`), the
registry opens no repository any more, and the exit waits until the workers are idle or the
grace period is over. An idle exit doesn't wait at all.

**Every Tauri command that blocks must be an `async fn`.** A plain `#[tauri::command] fn` is
dispatched by `tauri-macros`' `ExecutionContext::Blocking` path, which runs the function body
*inline on the main/UI thread*; an `async fn` command takes the `ExecutionContext::Async` path
(`InvokeResolver::respond_async_serialized` → `async_runtime::spawn`) and runs off the main
thread. So anything that parks the calling thread — `reply_rx.recv()` on a worker round-trip,
`tauri_plugin_dialog`'s `blocking_pick_folder()` — freezes the whole window if the command is
sync. In `blocking_pick_folder()`'s case it doesn't merely freeze, it *deadlocks*: the dialog
is posted back to the main thread via `run_on_main_thread` and then waited on, so when the main
thread is the caller the dialog can never be dispatched and the app hangs forever. Every
command in `commands/mod.rs` that touches the worker or the dialog plugin is therefore an
`async fn`. Note that an `async fn` command taking a borrowed argument (e.g.
`state: State<'_, AppState>`) must return a `Result`, which is why they all do.

**No worker round trip runs on an async runtime thread (#125).** An `async fn` alone only moves
the wait onto one of Tokio's few runtime threads (one per core): a commit whose hook waits, plus
the refreshes queued behind it on the same serial worker, could occupy all of them and stall
every other command, for every repository, including the `cancel_transfer` meant to stop the
hook. So commands reach a worker only through `repo_worker(&state, &path)?.call(move |w| …)`
(`RepoWorker` in `commands/mod.rs`), which runs the round trip on Tokio's blocking pool
(`off_runtime` → `spawn_blocking`); there is no other way to get a `WorkerHandle`, so a new
command can't block the runtime by accident. `cancel_transfer`/`cancel_search` use
`RepoWorker::signal()`, which writes into state shared with the worker and never waits on its
queue. Clone and the diff tool's grace period use `off_runtime` too. `scan_repos_in_root`
stays plain async: it involves no worker and is microseconds of work (see its comment). The
VSCode sidecar has no async runtime; see "The sidecar's lanes" below.

**The merge tool waits on the runtime, not a thread (#224).** `open_merge_tool` prepares on the
worker, then waits until the external tool exits, which can take as long as its window stays
open. That wait used to hold a blocking-pool thread (and a thread draining the tool's stderr)
per open tool, out of the pool every repository's calls share. `tools::run_merge_tool` starts
the tool as a `tokio::process` child and awaits its exit on the runtime, so an open tool holds
no thread at all; its stderr goes to a file in its temp folder (`PreparedMergeTool::command`),
read for the 126/127 error once it exits, so nothing reads while it runs.

**One blocking thread per repository (#181).** The blocking pool is capped (512 threads), and
each queued round trip used to hold one of its threads until the serial worker replied: a long
hook plus repeated refreshes on one repository could fill the pool, and every other
repository's commands then queued behind it until the hook ended. So `call` first awaits the
repository's gate (`AppState`'s per-repository `tauri::async_runtime::Mutex<()>`, keyed by
the registry's repository key, created by `repo_worker` on first use and dropped by
`close_repo` with the worker) and only then takes a blocking thread.
The guard moves into the blocking closure, so a dropped command future can't release the gate
while its round trip still runs. The worker runs one command at a time, so waiting at the gate
instead of in the worker's queue loses little; waiting calls are parked tasks, not threads, and
Tokio's mutex is FIFO, so calls keep the order in which they reach the gate. Each `call` closure
only makes round trips on its own handle and never awaits another call, so nothing can deadlock
on the gate. What must not wait behind the worker goes through the ungated `signal()`:
`cancel_transfer` and `cancel_search`; the search generation, which `search_commits` claims
before it waits for the gate (`WorkerHandle::claim_search_generation`), so a cancel or a newer
search also cancels a search still waiting there; and the stored work tree path
(`tools::workdir_of`) behind Open in editor, Reveal and Open terminal.

The read lane's commands (#734, see "Reads during a transfer" above) have a gate of their own:
`repo_worker(..).read(|r| ..)` waits at the repository's read gate (`RepoGates::read`) and hands
its closure a `ReadHandle`, which has only the read lane's methods, so nothing else can be sent
that way. A pull's call holds the main gate until the pull ends; its reads pass it, and the
worker answers them while the pull's fetch runs. A repository then holds at most two blocking
threads, one per gate.

The gate keeps the order of calls that reach it, not of commands the webview sent: Tauri spawns
each async command as its own task, and two tasks spawned back to back can reach the gate in
either order. Clicks are milliseconds apart, far more than that window, and the frontend makes
no two mutations back to back without awaiting the first (#411).

**The sidecar's lanes (#221).** The sidecar used to start an OS thread per request, each
blocking until its repository's worker replied: 300 requests queued behind a long hook held
301 threads, and requests sent back to back could reach the worker in any order (a branch
delete overtaking the create sent before it). Now the thread reading stdin routes each request
(`dispatch::route`): one that waits for its repository's worker goes to that repository's lane
(`lanes::Lanes`, keyed by the registry's repository key and a `dispatch::Lane`), a queue run in
arrival order on one thread that exists only while the lane has work; a job that panics loses
its answer but not the lane. The lanes mirror the desktop app's gates: `main` for what goes
through `RepoWorker::call`, `read` for `RepoWorker::read` (#734), and `free`, a thread of its
own as before, for what never waits on the worker's queue (cancels, `get_root_files`,
`repo_workdir`, the operation log, settings) and for `run_user_command`, which spends most of
its time running the command outside the worker, as on the desktop. Each method's lane is
declared in its `methods!` arm, so a new method can't be added without one. A busy repository
holds at most two threads however many requests queue behind it, another repository's
requests aren't affected, and a repository's changes reach its worker in the order the
extension sent them. A search, and a match count chunk (#776), claims its generation when it is
routed, as `queue_search` does on the desktop, so a cancel sent after it stops it while it waits
in the lane. When stdin ends,
the lanes' threads count among the running requests the exit waits for (#1129).

**One worker per repository, whatever the spelling (#223).** Commands name a repository by the
path string the frontend sent, and one repository has many spellings: a trailing slash, a
subfolder, `..`, a symbolic link, another letter case on Windows and macOS. A worktree's Open
button, for example, opens the main worktree under `list_worktrees`' path, which can differ
from the tab's. Keyed by that raw string, each spelling got its own worker (and gate), so two
commands against one repository could run at the same time. `WorkerRegistry`
(`crates/repo-service/src/worker/registry.rs`), shared by `AppState` and the sidecar's `Repos`,
keys workers by `repo_key`: the discovered work tree root (the git folder for a bare
repository), canonicalized, with trailing separators trimmed if that fails. A linked worktree
has its own root and so its own worker. `open` always recomputes the key and records the
spelling as an alias; `get` only reads the aliases (no file system access per command), so a
spelling that was never opened is "repo not open". `close` forgets one alias and drops the
worker only when no alias still names its key; the Tauri app then drops the gate too, under
the registry's lock (`close_with`/`get_with`; lock order registry → gates). `open_with` reports
the other keys it leaves without a worker the same way (a spelling that now names another
repository, a failed respawn), so no gate outlives its worker. `open` keeps the former
`ensure_worker`'s rules: a dead worker is evicted and respawned, and the spawn runs unlocked.
The worker reopens its repository from its spawn path after worktree commands, so that path
must name the same repository for the worker's lifetime (`spawn_path`). The first opener's
spelling won't do (a subfolder may be gone by then), and neither will the work tree root: with
`core.worktree` (a dotfiles repository whose work tree is the home folder) the root has no
`.git`, so discovering from it finds nothing or an enclosing repository. So the worker is
spawned from the git folder (`.git`, `.git/worktrees/<name>`, `.git/modules/<name>`, or a bare
repository itself), then the root, whichever discovers the same key; the spelling is the last
resort.
Two spellings of one repository share its worker, so they share one undo history, and a new
search through one cancels a search still running through the other (one search generation per
worker). Hook and transfer events keep the caller's spelling. A repository renamed while open
keeps its alias until it is closed. The registry is per process: two VSCode windows run two
sidecars, so one repository still gets one worker per window, and the desktop app one more. What
keeps their commands apart is the undo-state lock, which every command that writes the index,
the work tree or a local ref takes (see "State lock" under "Undo stack", #233). One shared
sidecar for all VSCode windows was considered and left (#233): it would still leave the desktop
app as a second process, and would need a socket transport, its own lifecycle and a way through
extension version skew.

**One identity per repository in the frontend (#230).** `open_repo` (both transports) answers
the repository's display path (`worker::display_path`): the root `repo_key` canonicalizes, but
without the `\\?\` prefix `canonicalize` adds on Windows (`\\?\C:\…` → `C:\…`,
`\\?\UNC\server\share\…` → `\\server\share\…`; a volume GUID path keeps it). Where the root
doesn't reopen the repository (`core.worktree`), it is the folder holding the `.git`, else the
git folder, so the path a tab is named by always opens the same repository again. The frontend
names the repository by it from then on: `useOpenRepos` keys tabs by it (another spelling
focuses the existing tab; a restore or workspace with two spellings gives one tab), and every
command, the recent repositories, the tab names and the per-repository settings use it. The
registry records each repository's display path next to its aliases (`displays`): `get`
resolves it whatever spelling opened the repository, and `close_repository_with` (what
`close_repo` calls in both transports) closes the repository with every spelling when given it,
so a tab opened through a subfolder doesn't leave its worker behind when closed; another
spelling is forgotten alone, as `close_with` does. `open_repo` also moves what `config` saved
under the opened spelling to the display path (`config::rename_repo_path`) before adding the
recent entry.

Paths saved by earlier versions move once (`config::canonicalize_repo_paths`, run at startup by
the app's `setup` and the sidecar's `main`, before the frontend reads them; the file then holds
`repo_paths_canonical = true`): recent, pinned and open repositories, the active one, graph
branch selections, merge and pull choices, tab names, Collapse merges and repository user
commands. Duplicates merge: list entries keep the first place (an open tab without a workspace
takes its duplicate's); per-repository settings keep the last entry, the newest (every setter
moves its entry to the end); user commands are the newest list plus the older lists' other
commands (a taken id gets a new one); Collapse merges is on if any spelling had it. A path that
doesn't resolve stays. Workspace members stay as a scan of their root lists them (the workspace
editor matches them against that scan, and looks each scanned member's tab name up by the path
`canonical_repo_paths` answers for it, in one call per scan). The frontend's web storage (`repoWebStorage.ts`) moves
the same way, once per webview (`canonicalizeRepoWebStorage` asks `canonical_repo_paths` for
every stored path before the restored tabs show, since the picker then forgets the storage of
repositories that aren't recent), and again from a spelling to the path its open answers
(`moveRepoWebStorage`): the repository's own choice or draft wins, a history gets the other's
entries after its own up to its limit. The VSCode window's saved tabs (`workspaceState`) are
rewritten with display paths the next time the tabs change.

### Forge page links

"Open on GitHub" and "Copy link" (#1347) need no request: `git_core::web_link::web_repository`
reads a remote's page from its fetch URL as libgit2 loaded it (`url.<base>.insteadOf` already
applied, as `git remote get-url` shows it) and `list_remotes` sends it as `RemoteInfo.web`
(`{ provider, url }`). Hosts are known by name (`github.com`, `gitlab.com`, `bitbucket.org`,
`codeberg.org`, `gitea.com`) or by the host name's first label (`github.`, `gitlab.`, `gitea.`,
`forgejo.`); Bitbucket Data Center is left out, its URLs differ. The page never holds a user name
or password. The frontend's `lib/forgeLinks.ts` builds the commit, file, line and branch URLs per
provider, and `ForgeLinksContext` (provided by `RepoWorkspace`) picks the remote as issue links
do and opens a link through `openExternalUrl`, the host's open-external path in both frontends.
Unlike `ForgeRepository`, this never enables the pull request integration.

### Forge HTTP client

The pull-request adapters talk to GitHub and Bitbucket through `ReqwestForgeApi`
(`crates/repo-service/src/pull_requests.rs`), a blocking `reqwest` client with a 10 s connect
and a 30 s total timeout. The worker only resolves the remote and reads the token; the request
itself runs on a thread of its own (`worker/forge.rs`, #1160), so a forge that doesn't answer
never holds the repository's commands for the timeout. Nothing waits for a listing but its
caller; a create is noted in the operation log when it answers, so the worker waits for it and
serves the read lane's commands meanwhile, as during a transfer. The client is built lazily on
such a thread at its first request, because building it inside Tauri's tokio runtime panics.
TLS is rustls with the aws-lc-rs crypto provider (#1311), which offers the hybrid post-quantum
key exchange X25519MLKEM768 first and falls back to X25519 and the NIST curves. reqwest is built
with `rustls-no-provider`; `pull_requests::install_crypto_provider` installs aws-lc-rs as
rustls's process-wide default once. Both hosts call it first thing in `main`, and the client
calls it again before its first build. The first provider installed stays, and Tauri's updater
plugin installs ring when it finds none, so `main` must come first: the update check then uses
aws-lc-rs too. ring stays in the desktop app's tree for that fallback; the sidecar has none.
aws-lc-sys builds its vendored AWS-LC with the C compiler (prebuilt NASM objects on Windows
x86_64); `.cargo/config.toml` sets `AWS_LC_SYS_USE_SYSTEM=0`, so a build never links an AWS-LC
installed on the build machine. Server certificates are checked against the operating system's
certificate store (`rustls-platform-verifier`), not a bundled root list, so a corporate root CA
the OS trusts works too. The E2E forge fixture server is plain HTTP on `127.0.0.1` and needs no
certificate.

## Undo stack

- **Snapshots** (`git-core::undo`): HEAD, `refs/heads/*` + `refs/tags/*` + `refs/notes/*` (#1352), the index as a tree,
  and, for commands that touch the working tree, a "worktree tree" (HEAD tree with every
  modified/deleted/untracked file overlaid, raw bytes, no filters). Undo restores `before` over
  `after`, redo the reverse, touching only components that differ and only after verifying each
  still equals the expected side (strict: any drift refuses). Files are compared with the
  snapshot's blobs in pieces (a different size differs at once) and written from an odb read
  stream (`worktree_guard::replace_beneath_from`), so a big file is never held whole (#1089);
  a packed blob, which libgit2 can't stream, is loaded.
- **Index marks** (#1174): the snapshot records the index's intent-to-add paths
  (`RepoSnapshot::intent_to_add`; the index tree holds them as empty files). `restore` checks the
  current index's tree *and* intent-to-add paths against one side, and writes the index with
  `index_marks::reset_index_marking`: the skip-worktree marks stay as they are now (as git's
  reset keeps them), the target's intent-to-add paths get their mark back. So Undo works in a
  sparse checkout; a path it adds back to the index outside the sparse patterns is marked
  skip-worktree (`index_marks::marks_after`, as Reset, #1172).
- **Several branches in one step** (#1318): Clean up branches deletes them with one recorded command,
  `DeleteBranches` (`RefsAndIndex`, labelled "Delete N branches", or "Delete branch <name>" for
  one), so one Undo brings them all back with their settings. `branch::delete_branches` checks
  every name before deleting any: the current branch, a branch another worktree holds
  (`repo::branches_held` with `HoldRule::MoveOrDelete`, or being rebased) and the default branch
  (the branch a remote's HEAD points at, `origin` first, else `init.defaultBranch`, `main`,
  `master`) stop the whole batch. The command is refused while an operation is paused (the UI
  disables Clean up branches then). Its candidates (`branch::branch_cleanup`) are the branches
  `git branch --merged <target>` lists (`reach::count_unreachable_from(tip, {target}) == 0`, git's
  rev-list stopping rule, so each check walks only back to the branch's own commits) and those
  whose upstream is gone (`BranchInfo::upstream_gone`, git's `[gone]`: the upstream's tracking
  ref doesn't exist).
- **Upstream tracking ref** (#1407, `remote::upstream_tracking_ref`): the ref a branch's upstream
  is read from, as git's `branch_get_upstream` finds it: the local branch `refs/heads/<merge>`
  for `branch.<name>.remote = .`, else the ref the remote's fetch refspecs map
  `branch.<name>.merge` to (`+refs/heads/*:refs/remotes/mirror/*` gives
  `refs/remotes/mirror/<branch>`), never an assumed `refs/remotes/<remote>/<branch>` (kept only
  for a remote that isn't configured). Ahead/behind, `[gone]`, Clean up branches and Pull read
  it. A merge ref no refspec maps has none: no counts, not gone. Pull then does what `git pull`
  does (#1413): its fetch (`remote::fetch_for_pull`) adds the merge ref, without a destination
  and first, to the remote's own refspecs (`ExplicitFetch::with_configured`), so libgit2 writes
  it as `FETCH_HEAD`'s first line; every other entry is then marked `not-for-merge`, as git
  writes them (libgit2 marks each entry of a refspec without wildcards for merge).
  `pull_after_fetch` reads the commit from that entry and answers with `upstream_ref`
  `FETCH_HEAD`, which the merge (`merge::resolve_target`, named by `merge_msg` as `FETCH_HEAD`
  names it, "Merge branch 'x' of <url>") and the rebase (`revparse`, the first line; no fork
  point, as git has none without a tracking ref) take. `FETCH_HEAD` is parsed by Browsitory
  (`remote::fetch_head_merge`): git2's `fetchhead_foreach` panics on an entry without a ref
  name. Without such an entry Pull refuses with `RemoteError::UpstreamNotTracked`. Pull fetches
  nothing for `remote = .`. The displayed upstream is the tracking ref's short
  name (#1412, `UpstreamInfo`/`BranchInfo::tracking_name`, git's `%(upstream:short)`: `main`
  for `remote = .`, `mirror/feature`), `<remote>/<branch>` only without one (the frontend's
  `lib/upstream.ts`); `BranchInfo.upstream` stays `<remote>/<branch>` for forge links. The
  toolbar's Fetch, its shortcut and Prune's default fetch the first remote for `remote = .`.
  Compared with git in `tests/upstream_tracking.rs`.
- **Branch settings** (#1151): the snapshot records every `branch.<name>.<variable>` of the
  repository's own config file (`ConfigLevel::Local`) by branch name, split at the last dot, in
  file order (`RepoSnapshot::branch_config`). `restore` writes a branch's settings only when it
  creates or deletes that branch (its ref on one side only) and the sides' settings differ,
  after checking the current settings are the expected side's (else `RepositoryChanged`): all of
  the branch's entries removed, the target's added in order. So Undo of a rename moves them back
  and Undo of a delete brings them back; settings an unrecorded command changed (Set upstream) on
  a branch the entry doesn't create or delete are never touched. The recorder keeps them only for
  such branches (`changed_refs_only`) and compares before and after once trimmed.
- **`info/exclude`** (#1394): every snapshot records the blob of
  `$GIT_COMMON_DIR/info/exclude` (`RepoSnapshot::info_exclude`, `None` while it is missing or
  not a regular file; the anchor pins it as `<n>-before-exclude`), so "Ignore on this computer
  only" and Stop tracking with it are ordinary steps that scope `RefsAndIndex` covers. `restore`
  writes the file (whole, renamed over it) or removes it only when the sides differ, after
  checking it is still the expected side's or already the target's (else `RepositoryChanged`);
  an entry saved before snapshots held it has neither side and never touches the file.
- **Work-tree entries** (#1147): a `busy=Discard` command that runs while an operation is paused
  (a marker or a pending entry) or while the index has conflicts gets an entry of its own when it
  changes only the work tree (`DiscardPlan::worktree_only`: discards, Restore file version and
  Restore file from stash, a
  commit's change or a patch applied to the work tree). Its snapshots come from
  `undo::capture_worktree`: HEAD, refs and the work tree, no index (`index_tree: None`), so
  conflicts don't stop it. It goes onto the undo stack directly, never into the pending entry,
  and Undo/Redo run it during the pause through `undo::restore_worktree`, which restores only
  the work-tree files with the usual checks, as raw bytes (no recorded index to check them out
  from); every other entry answers "operation in progress" then. The `busy=Discard` commands
  that change more (Reset hard, apply and stage a patch or a commit's change, apply as commits)
  are refused in that state with the reason (`DISCARD_PAUSED`, `DISCARD_CONFLICTED`, or the
  terminal rebase's own message), and one whose snapshot fails is refused too
  (`UndoRecorder::begin` returns the reply; the worker answers it and runs nothing). The stored
  operation's gate is checked first, so a gated command keeps the gate's reply.
- **No unrecorded steps (#1490).** Every recordable command whose before-snapshot fails is
  refused the same way ("Couldn't save the state for undo, so nothing was changed: …"), not only
  the discards: run unrecorded, it would leave the step before it as the newest, and the next
  Undo would take that one back. A command that ran but whose after-snapshot failed (or whose
  entry couldn't be written while another holder kept the lock) is kept as
  `UndoRecorder::not_recorded` and reported in `UndoState.notRecorded` (an id per occurrence; the
  UI warns once). Each entry has an `id` (hex nanoseconds, unique in the history; absent in
  entries saved before, then `UndoState.undoId` is absent too). `undo_last` takes the `expected`
  id: another newest step answers `Superseded` and restores nothing. A success toast's Undo
  records the newest id once its operation settled and compares it with the id from before the
  operation's busy period (`useUndoRedoActions`): unchanged means no step was recorded, and the
  Undo says so instead of undoing; otherwise it sends that id, as the toolbar's Undo sends the
  id it shows.
- **Size limit** (#1065): a `Full` snapshot stores no file over `SNAPSHOT_FILE_LIMIT` (50 MiB);
  it leaves the file out of the worktree tree and notes its stat data (size, mtime, inode, git
  mode) in `RepoSnapshot::skipped`, persisted in `undo.json` as an optional `skipped` map. Stored
  files stream from the handle `worktree_guard::open_leaf_beneath` opened into a `blob_writer`,
  so none is held in memory; a skipped one is not read at all. `restore` treats a file skipped
  alike on both sides as unchanged (never checked or written, like any unchanged file); one
  only the target skipped must already match its noted stat data, else `UndoError::NotSaved`
  (`UndoOutcome::FileNotSaved`, nothing written); one only the expected side skipped is checked
  by its stat data instead of its contents, then written or removed as usual. The commands that
  destroy work-tree content with no other way back (policy `busy=Discard`: discards, restoring
  a file version, applying a commit's change or a patch, stashing lines (#1320), a hard reset)
  snapshot with
  `FullUncapped`: every file they can change is stored whatever its size or number, and since
  #1104 only those (`DiscardPlan::whole`, `undo::capture_keeping`: the named files and
  everything below named folders, matched ignoring case; a patch's paths from
  `patch::touched_paths`; every file for Reset hard or an unparseable patch); the other files
  fall under `Full`'s limits, the count taking only those. Every other work-tree command leaves dirty and
  untracked files as they are (git refuses to overwrite them), so for those a skipped file only
  ever needs to stay put.
- **Untracked count limit** (#1090): a `Full` snapshot with more than `SNAPSHOT_UNTRACKED_LIMIT`
  (10,000) untracked files stores none of them (an un-ignored build folder would otherwise be
  read and written as loose objects before and after every Switch or Pull). It notes each
  one's stat data like a skipped file, without reading it, in one JSON blob
  (`{"files":{"<path>":[size, mtime s, mtime ns, inode, mode]}}`) whose id is
  `RepoSnapshot::unsaved_untracked`, pinned by the anchor (`<n>-before-untracked`). One blob,
  not a map in `undo.json`: 50 entries of tens of thousands of files would make the file and
  the worker's memory hundreds of MB, while a blob costs an id and identical lists (before and
  after a command that leaves them alone, the usual case) are one object. `restore` reads
  these lists only when the two sides' ids differ and merges them with `skipped`, under the
  same rules; a target-only file that changed is `UndoError::NotSavedUntracked` ("notes.txt is
  one of more than 10,000 untracked files, so its contents weren't saved for undo, and it has
  changed since.", `UndoOutcome::FileNotSaved` too). Once over the limit every untracked file
  is left out, not only those past the 10,000th, so which ones are saved never depends on
  where a path sorts. A file left out on the expected side that already has the target's
  contents is not rewritten (`holds_blob`): a command that crosses the limit (a mixed reset
  untracking files) would otherwise give those files new stat data on undo and redo would
  refuse. `FullUncapped` has no count limit for the paths it names either: discarding a big
  untracked folder still saves every file in it.
- **Format version** (#1093): `undo.json` is version 2 since the snapshots can leave files
  out, and version 3 since they record intent-to-add paths (`intentToAdd`), branch settings
  (`branchConfig`) and work-tree entries without an index tree (`indexTree` absent); this build
  reads versions 1 to 3 and writes 3. Older builds read only their own versions and ignore any
  other file (and never overwrite it), so after a downgrade they start with an empty history
  instead of restoring snapshots they misread (left-out files they don't know about, which
  could delete such a file; intent-to-add entries as staged empty files).
- **Recording** (`repo-service::worker::undo`): the worker snapshots before/after each
  recordable command; failed/no-op commands record nothing; operations that stop on conflicts
  stay pending until completed (one entry) or aborted (none). Discards during the pause are
  work-tree entries of their own (above, #1147).
- **Branch from stash** (#1300) is two commands: `BranchFromStash` (recorded, `Full`: "Create
  branch <name> from stash") checks that the stash can apply at its base, creates the branch
  there and switches, then `WorkerHandle::branch_from_stash` sends an unrecorded `PopStash`.
  The undo stack doesn't cover stashes, so an entry covering the pop would on Undo put the work
  tree back without the stash's changes after the stash was dropped. With the pop outside it,
  Undo after a pop that changed files finds the work tree changed and refuses; nothing is lost.
- **Command policy** (`repo-service::worker::policy`, #485): one function, `policy::of`, states
  for every worker `Command` the undo entry it records (label and snapshot scope), whether it
  takes the state lock, is refused while that lock stays busy (and with which text), has its
  reply held until `finish`, is refused while a rebase or sequence is stored (`policy::Gate`:
  always, only on the protected branch, or only a stash save), and aborts a paused operation.
  It names every variant (no catch-all), so a new command doesn't compile until it has a
  policy, and it builds each policy from a few constructors (`recorded`, `locked`,
  `continuing`, `aborting`, `free`) so the pairings can't drift: whatever is recorded or ends a
  paused operation holds its reply, and whatever holds its reply takes the lock. The worker
  loop, `undo` and `gate` only read it; the typed reply they answer or hold is reached through
  `policy::reply_of`, which also names every variant. `worker/policy_tests.rs` pins every
  command's policy in one table.
- **Pending entry**: the paused operation's label and pre-operation snapshot are stored in
  `undo.json` as `pending` (optional, added within version 1: older builds ignore it and drop
  it on their next save), pinned by the undo anchor like the stacks. It carries the marker of the
  operation it belongs to (`worker::gate::OperationProbe::marker`): `rebase <branch ref>
  <original tip> <onto>`, `sequence <kind> <original HEAD> <first commit> <count>`, `merge
  <HEAD> <MERGE_HEAD…> @<mtime>`, `cherry-pick <HEAD> <CHERRY_PICK_HEAD> @<mtime>`, `revert
  <HEAD> <REVERT_HEAD> @<mtime>`, `terminal <Rebase|Am> <branch> <onto> <orig-head>@<mtime>` for
  a terminal `git rebase` or `git am` (#264), else `git <state> <HEAD>`, each constant for the
  operation's whole life (the stored rebase and sequence come first because their
  `CHERRY_PICK_HEAD` changes per step). A terminal rebase moves HEAD at every step, so its marker
  is built from its own files instead: branch and onto as `repo::terminal_rebase` reads them,
  `orig-head`, and the mtime of a file git writes once when the rebase starts and never during
  it (`rebase-merge/orig-head`, `rebase-apply/last`; `git am` writes no `orig-head`, `onto` or
  `head-name`, so its marker is the kind and that mtime). A pending entry so survives the rebase's
  steps, and is still dropped when the rebase ends outside the app or is aborted and started
  again (a new mtime). Nothing in the app ends a terminal rebase (every command that could is
  refused), so such an entry is always dropped in the end, never recorded. A terminal `git bisect` alone (libgit2's `Bisect`) has no marker, as `Clean`
  (#250): commands are recorded and Undo/Redo run during it (`undo::restore` checks
  `repo::no_operation`), and its marker no longer changes with every `git bisect good/bad`.
  `@<mtime>` is the state file's modification time in nanoseconds (omitted when it
  can't be read): git writes `MERGE_HEAD`/`CHERRY_PICK_HEAD`/`REVERT_HEAD` once per operation and
  nothing rewrites them during the pause, so a merge or pick aborted outside the app and started
  again with the same heads gets a new marker, and both processes stat the same file (#172). On
  file systems with 1–2 s mtime resolution an abort and identical restart within one tick still
  collide. (No released build stored a pending entry: 0.3.0 kept it in memory, so there is no
  entry in an older marker format to migrate.) Before every command the recorder re-reads
  `undo.json` and drops a pending entry whose marker isn't the current one (`None` included), so
  an operation finished after an app restart, a closed tab, a crashed worker or in the other app
  (Tauri vs. VSCode) is still one entry, and an operation aborted or replaced outside the app
  never records under the old label. When that drop can't take the lock (the other app holds
  it), the recorder remembers the stale entry, and the `finish` after the command drops it if it
  is still pending instead of recording it as finished by that command (#175).
- **State lock** (`worker/state_lock.rs`, #172): every write to `undo.json` happens under an
  advisory lock on `<gitdir>/browsitory/state.lock` (std's `File::try_lock`: `flock` on
  Linux/macOS, `LockFileEx` on Windows), after a forced reload (`UndoStore::reload`, not the
  mtime check, which misses a second write in the same tick), and re-checks its decision there,
  so two processes (the Tauri app and the VSCode sidecar, or two VSCode windows' sidecars) or
  two workers never lose an entry. It is also what makes one repository's commands run one at a
  time across processes (#233): the registry, the gates and the sidecar's lanes are per
  process, so the lock is the only thing two windows share. The worker holds it from before
  `settle` until `finish` for every command whose policy has `locks_state`:

  | Takes the lock | Why |
  |---|---|
  | everything recorded, `RebaseContinue`, `RebaseCommitPart`, `AbortRebase`, `ContinueSequence`, `AbortSequence`, `AbortMerge`, Undo, Redo, Clear undo history | no other holder ever sees "the operation ended, but its entry isn't recorded yet" and drops it as stale, and nothing the other window does lands inside the entry |
  | stash save, worktree add (#174) | they record nothing, but the gate refuses them while a rebase or sequence is stored; under the lock that check and the change can't interleave with the other window starting one |
  | stash apply and pop (gated too), stash drop (#233) | their check of which stash sits at the index (`ensure_stash_at`) and libgit2's apply and drop by index run under it, so a pop or drop in the other window meanwhile can't make them apply or drop the next stash |
  | conflict resolution: `ResolveConflict`, `ResolveWholeFile`, `MarkResolved`, `ResolveAddDeleteConflict` (#233) | `before` re-reads the index under the lock and the resolution writes it there, so the other window's resolution written meanwhile stays (libgit2's index write doesn't check that the file is still the one it read) |
  | a new root file, worktree remove and prune, submodule init and update (#233), Add submodule and the Submodules section's Sync, Initialize all and Update all (#1258, #1262) | local writes the undo stack doesn't cover, kept out of the other window's operations |

  Reads never take it, and neither do transfers (fetch, push, remote deletes: a fetch holding
  it would hold the other window's commits for the length of a download), remote, upstream,
  identity and credential settings (libgit2 re-reads the config file under `config.lock`, so
  they can't lose another window's change) and forge calls. Two fetches at once meet on git's
  own ref lock files: one fails as `LockHeld` (#1248), and the refs it didn't update are the
  other one's to update. Worktree add releases the lock before its checkout (#198): under
  the lock it does what `git worktree add --no-checkout` does (`worktree::begin_worktree`: the
  checks, the new branch, the worktree's entry, folder and HEAD), so the other app already sees
  the branch held; the new folder's files are then written after `finish`, without the lock
  (`BegunWorktree::check_out`, run by `WorkerLoop::run_step` once `after` has released it). They
  are outside this worktree and its index, so nothing the other app records reads or writes
  them, and a large add no longer makes its locked commands wait out `LOCK_WAIT`. A failed
  checkout rolls back unlocked (the new branch included); only a command the other app records
  in that instant could see the branch come and go. Stash save keeps the lock through its
  checkout: that resets the shared work tree and index, which the other app's recorded commands
  write too, and changes made between its reading the files and its reset would be lost. Its
  hold grows with what it stashes, not with the repository (#1243): Stash all with untracked
  files no longer goes through `stash_save2`, which read every tracked file (see "git2 API
  gotchas"), and its reset checks out only the stashed paths. Measured on Linux (NVMe), whole
  `save_stash`: 150,000 files with 10 changed 4.5 s → 0.5 s; 50,000 with 2,000 changed 1.9 s →
  0.7 s; 100 changed 4 MB files 3.3 s → 2.3 s; 20,000 files all changed 3.4 s → 4.0 s (the
  path-limited stash's per-file checks cost more than libgit2's). About half of a large stash is
  its reset, which has to stay under the lock; the other half, writing the stash's objects,
  could only leave it with a check under the lock that nothing changed since.
  Commands that don't take the lock never wait: `settle`/`finish` take it only when about to
  write, and skip the write while it's held (a later command repeats it). The guard is
  dropped before the held replies are released.

  A locked command that can't get the lock within `LOCK_WAIT` (10 s; a long holder such as a
  pull, a commit hook or a pinentry dialog in the other app) is refused with its policy's busy
  reply and doesn't run (`undo::reply_busy`, `policy::BusyReply`, #225, #485, #233): Undo/Redo
  reply "Another Browsitory window is changing this repository's undo history. Try again in a
  moment."; the commands that destroy work-tree content with no other way back (discard hunk,
  lines, file or all unstaged, restoring a file, applying a commit's change or a patch, a hard
  reset) "Another Browsitory window is changing this repository's undo history. Try again in a
  moment, so this change can be undone."; every other locked command "Another Browsitory window
  (VSCode or the desktop app) is busy with this repository. Try again when it finishes."
  (`REPO_BUSY`). Until #233 those ran without the lock and unrecorded (D6-A of #172), which put
  them inside the holder's operation: a commit made in one window while the other's commit
  waited in its `pre-commit` hook went into that commit's undo entry, so its Undo moved the
  branch back past both, and the unlocked index and ref writes raced the holder's. After one
  full `LOCK_WAIT` in vain, later locked commands wait only `CONTENDED_WAIT` (1 s) before they
  are refused, until one takes the lock again (`state_lock::Contention`), so the worker's queue
  waits long once, not once per click, while a brief hold (the other app staging a file) is
  still waited out (#175). (#197's burst window, in which queued commands tried the lock only
  once, served the commands that ran unrecorded; with none left it went.) The lock is an OS lock
  on a handle, so a process that exits or is
  killed, or a worker thread that panics, releases it; the file is never deleted (that would
  let the next opener lock a new inode). The guard unlocks explicitly on drop (#175): a child
  that any thread forks (a hook, a signer, git) holds a copy of every descriptor until it
  execs, and a `flock` lock is released only by an explicit unlock or the last close, so closing
  our descriptor alone could leave the lock held for that instant. (Open-file-description locks
  would not help: they are inherited across `fork` the same way.) The lock is held across a
  commit's signing and a pull's transfer by design: the other app waits (and, after
  `LOCK_WAIT`, refuses) rather than interleave with them. Where locks aren't supported
  (some network file systems) the worker logs once and runs unlocked, as before. Each linked
  worktree has its own lock, like its own `undo.json`. While `undo.json` was written by a newer
  version (never overwritten) the in-memory stacks are the session's history and aren't
  reloaded; after any other failed save the next locked write reloads the file first, so a
  stale copy never overwrites the other window's entries. On NFS, Linux emulates `flock` with
  per-process `fcntl` locks, so only separate processes exclude each other there. `undo.json`,
  `sequence.json` and `rebase.json` are written by `atomic_file::write_atomically` (temp file
  `<name>.<pid>.<n>.tmp`, unique per write in a process, `sync_all`, rename).
- **Storage**: `<gitdir>/browsitory/undo.json` per worktree (50 entries); objects pinned by
  `refs/browsitory/undo/main` (main worktree) or `refs/browsitory/undo/wt/<name>` (linked
  worktree), an anchor commit visible in `git log --all`, plus
  `refs/browsitory/undo-keep/main/<n>` / `refs/browsitory/undo-keep/wt/<name>/<n>` refs for
  non-commit objects such as tag objects.
- **Clear undo history (#1123)**: the anchor's tree holds the snapshots (uncommitted,
  untracked and discarded file contents) and its parents deleted and rewritten history, so
  anything that copies every ref (`git push --mirror`, `git bundle --all`, `git clone
  --mirror`) carries them; the owner chose documentation and a command over another storage
  format. `ClearUndoHistory` (palette "Clear undo history…", with a confirmation) runs under the
  state lock like Undo (`UNDO_BUSY` when another holder keeps it), saves empty stacks (the
  pending entry of a paused operation too), which deletes the open worktree's anchor and keep
  refs, and refuses an `undo.json` written by a newer version. Other worktrees keep theirs.
  Noted in the operation log as "Clear undo history".
- **Known cost**: commands that touch the working tree hash every dirty/untracked file up to
  the size limit into the object database (before and after the command), so many or large
  untracked files make those commands slower and grow `.git` until gc after the entry ages out.
  Discards and a hard reset store files over the limit too. Over the untracked count limit a
  snapshot still opens and stats each untracked file (no read) and writes one list blob; the
  discard-type commands still read every file.

## Commit signing

- `git-core::signing::create_commit` is the only way `git-core` creates a user-facing commit
  (commit, amend, cherry-pick, revert, rebase step and squash collapse).
  - It writes the object with `repo.commit(None, …)`, or when `commit.gpgSign` is set, with
    `commit_create_buffer` → signer → `commit_signed`.
  - It then moves HEAD with `reference_matching` against the expected current target, writing
    libgit2's own reflog message (`commit: …`, `commit (initial): …`, `commit (merge): …`,
    `commit (amend): …`), with git's operation where it names one (#1406): `cherry-pick: …` and
    `revert: …` for a step's commit, `commit (cherry-pick): …` for a commit concluding a
    cherry-pick (the commit box while `CHERRY_PICK_HEAD` is there, Continue of a pick
    sequence). Fold writes `git commit --amend`'s `commit (amend): <subject>` and
    `git commit --fixup`'s `commit: fixup! <subject>`; a new branch (also a worktree's)
    `branch: Created from <start point>` (`branch::create_branch_at`; a full `refs/heads/` or
    `refs/remotes/` start point is shortened to what one types for git), where libgit2 writes
    the commit's id. Compared with git in `tests/operation_reflog.rs`. The subject in these
    messages (and in a rebase step's `rebase (<action>): …`) is the message's first line, as git
    cuts it (`message_text::first_line`, #1414), not libgit2's summary, which joins the first
    paragraph's lines; `fixup! <subject>` is the fixup commit's own first line, so it keeps
    git's joined `%s` (`tests/reflog_first_line.rs`).
  - The signer runs before any ref moves, so on failure HEAD and refs never move. Config errors
    (unsupported `gpg.format`, missing SSH key) are checked first and touch nothing, including for
    cherry-pick/revert, which validate before staging. A signer-program failure during
    cherry-pick/revert leaves the pick in progress (`CHERRY_PICK_HEAD`/`REVERT_HEAD`, staged
    result) to commit again or abort, as git does. A rebase retry after a failed squash collapse
    re-baselines the drift check first, so Continue can be retried. The undo anchor commit
    deliberately bypasses signing.
- Signers are external programs run exactly as git runs them: `gpg --status-fd=2 -bsau <key>`
  and `ssh-keygen -Y sign -n git -f <key>` (`-U` for a literal key), with the buffer on stdin,
  no TTY, and no console window on Windows. They run through `process::run_captured_split`
  (stdout and stderr kept apart, the program in a new session and process group so a kill
  takes its children too) and block the repo's worker thread while pinentry waits, at most
  `SIGN_TIMEOUT` (120 s) → `SignError::TimedOut`. A signature over 1 MiB is an error, never
  truncated. Commit and amend pass the operation's cancel check (`SignOptions`) and report a
  `"signing"` pseudo-hook to the hook reporter, so the commit box shows "Waiting for the signing
  program…" with the hooks' Cancel (`SignError::Cancelled`). Cherry-pick and revert steps do the
  same through their hook options, and so do rebase steps (#151): `rebase::start_rebase_with`
  and `rebase_continue_with` take `HookOptions` (a rebase runs only `pre-rebase` and
  `post-rewrite`, see "Git hooks"), and the worker reports the signer under `HookSource::Pick`
  with a `rebase-<n>` operation id, so `HookRunStrip` offers Cancel. A cancelled step is an error like a timed-out
  one: `start_rebase` rolls back, Continue keeps the step paused to try again. Verification is bounded by `VERIFY_TIMEOUT` (30 s), after which
  the signature shows the error status.
  - Signers start in a new session (`setsid`, #126), so they have no controlling terminal even
    when Browsitory was started from one: a signer that would prompt on `/dev/tty` (ssh-keygen
    with an encrypted key and no agent) fails at once (or falls back to `SSH_ASKPASS`), as on a
    desktop launch; pinentry (gpg-agent) is a separate process and unaffected. Signers are not
    put in a Windows job object (a job kill on a timeout would also end a `gpg-agent` that gpg
    auto-started).
- The programs (`gpg.openpgp.program` over `gpg.program`, `gpg.ssh.program`) and
  `gpg.ssh.allowedSignersFile` come from the user's own config levels only (system, XDG,
  global; `tools::trusted_string`, the filter diff and merge tools use), for signing and
  verifying alike (#1121): a repository's `.git/config` arrives with an archive or a shared
  drive, and the verifier runs as soon as a signed commit is selected. A program set only in
  the repository's config never runs: `signing_config` fails with
  `SignError::RepositoryProgramIgnored` (so commit, cherry-pick and rebase refuse before they
  touch anything), and `verify_commit` returns the `Error` status with that message as
  `detail`. An allowed signers file set only there is ignored, and a valid SSH signature shows
  `GoodUntrusted` with a `detail` that says why. `commit.gpgSign`, `gpg.format` and
  `user.signingKey` still count from every level: they only choose between gpg and ssh-keygen
  and the user's key. Tests put such settings in a global-level file of the test repository
  (`tests/common::user_config`; the worker tests' `set_user_config`, which `Worker::spawn`
  adds under `#[cfg(test)]`).
- `merge.verifySignatures` (#1440): `merge::start_merge` (before its autostash, so also for a
  fast-forward, a squash and an unborn branch, not when up to date), `merge_preview` (its
  `refusal` first) and a pull's fast-forward (`remote::pull_fetched`, also when the pull would
  rebase, as git's `merge --ff-only`) call `signing::refuse_unverified_merge` when
  `merge::verifies_signatures` (the last `--[no-]verify-signatures` in the current branch's
  `mergeOptions`, else the setting): `verify_commit`'s `Good` passes, anything else is
  `UnverifiedCommit` with git's message; an SSH signature without a trusted
  `gpg.ssh.allowedSignersFile` counts as none, as in git.
- `verify_commit` picks the format from the signature armor, not from config:
  - gpg: `--status-fd` lines map to `SignatureStatus`.
  - ssh: `find-principals` + `verify` against `gpg.ssh.allowedSignersFile`, falling back to
    `check-novalidate` (→ `GoodUntrusted`).
  - Unsigned commits never spawn a process; there is no cache.
- Tags (#1298): `create_tag` writes an annotated tag through `signing::create_tag_with`, which
  signs it when `tag.gpgSign` or `tag.forceSignAnnotated` is set (`tag_signing_config`, the
  commit signer's settings otherwise): it builds git's tag text, ends the message with a newline,
  appends the detached signature and writes the object, then the ref (never forced), bounded by
  `SIGN_TIMEOUT` without a Cancel. A lightweight tag stays unsigned. `verify_tag` (read command
  `get_tag_signature`) splits the tag object at the last line that opens a signature, as git's
  `parse_signed_buffer`, and checks it with the same verifiers (`verify_payload`); libgit2 keeps
  the signature in the tag's message, so `list_tags` cuts it off there.
- Tag order (#1351): `list_tags` returns the tags in `git tag -l` order (`tag_sort.rs`): by
  refname, or by `tag.sort` when all its values are `refname`, `v:refname`/`version:refname`,
  `creatordate` or `taggerdate` (each optionally `-`; several values make the last one primary,
  ties fall back to the refname, unreversed, as in ref-filter). Version order is a port of git's
  `versioncmp` with `versionsort.suffix` (else `versionsort.prereleaseSuffix`), comparing full
  refnames. Each `TagInfo` carries `creator_timestamp` (git's `creatordate`) and `version_rank`
  (its place in `--sort=v:refname` order), so the Tags panel's Name / Version / Date choice
  (`lib/tagSort.ts`, kept per repository in web storage) sorts in the frontend without a config
  read. `tests/tag_sort.rs` compares every order with the git CLI.
- Tests use real `gpg`/`ssh-keygen` with throwaway keys. Without them they skip locally and
  fail on CI (`test_support::require_tool`, see "Testing strategy"); the gpg tests run on Unix
  only.
  `tests/signing_gpg.rs` is its own binary because it sets `GNUPGHOME` once per process.

## Commit search

- `git-core::search` parses the query once (`parse_query`) into a boolean expression
  (`SearchExpr`: AND of adjacent terms, `or`, `not`/`-`, parentheses, #450) and pages a
  `TOPOLOGICAL | TIME` revwalk (`search_commits`): within every AND/OR, cheap filters first,
  first-parent diff filters (`path:`, `contents:`) last. Parsing lives only in the backend; an
  invalid query is `ErrorKind::InvalidSearchQuery`, which the search field shows. `branch:`
  sets the start points, so it must be a single top-level AND term; `line:` is a set computed
  once per page and tested per commit, so it composes under `not`/`or`; `contents:` stays
  scoped to the top-level AND `path:` and `file:` terms (`file:` paths through a second diff
  with `disable_pathspec_match`, its lines kept only for deltas at exactly those paths).
  `file:` (#1257) is a plain path compared by tree entries on both sides (added, removed, a
  different blob or normalized mode; a folder counts as no file), as `git diff-tree -r` lists
  it; `tree:` (#1257) tests the commit's own tree: a plain path by `Tree::get_path`, any other
  pattern by walking the tree with `git2::Pathspec::matches_path` on each file, remembering
  per page whether each folder (tree id and path) holds a match, so the next commit reads only
  the folders it changed. A page ends at 100 matches, after 20,000 scanned commits, or after a
  250 ms time budget (`PageLimits::time`, checked after each commit so a page always makes
  progress; it starts once the walk stands at the cursor, so sorting the history and skipping
  to the cursor, paid again on every page, don't use it up, #834) — so a commit/stage queued on the single in-order repo worker never waits behind
  thousands of `path:`/`contents:` tree diffs; a time-boxed page just returns `next_cursor`
  and the frontend's paging round continues.
- The total match count (#776): `count_search_matches` walks like a page (same cursor,
  `PreparedWalk::scan` shared with `search_commits`) but only counts, building no
  `GraphCommit`. The worker's `CountSearchMatches` runs one chunk under the page's time and scan
  limits (no match limit) and claims the search generation like a page, so a newer page, count
  or `cancel_search` cancels it and it cancels a page in flight. `useCommitSearch` starts the
  count after a search's first round leaves pages unread (a round that read every page knows
  the total already), asks for the next chunk only while no round is paging, asks for a chunk
  again when one of its rounds cancelled it, and gives up quietly otherwise; a new query, a
  re-run or close drops it (close also cancels it). `useSearchMatches` then shows the total
  instead of "100+".
- The graph and a search without a `branch:` term walk the same start points,
  `graph::GraphSelection::start_oids`: the selected local branches (`local: None`, nothing
  saved, is every local branch; `Some([])` none) plus the selected remote branches (`remote`,
  `<remote>/<branch>` names pushed as `refs/remotes/…`; empty, also for a never-saved remote
  selection, walks none, so the default graph has no remote-only commits, #385). Missing names
  are skipped (#97). A detached HEAD is always a start point too, whatever the selection (#467):
  its commits may be on no branch (a commit after checking out a commit or tag, a submodule's
  checkout, a terminal rebase), and it is what the user is on. An attached HEAD adds nothing (its
  branch is walked when selected). The search cursor's fingerprint covers it, as it covers every
  start oid. The frontend marks the row with a HEAD badge from `HeadInfo` (`headId` +
  `detachedAt`); `GraphCommit` carries no HEAD flag. File history already walks from HEAD.
  The selection is one `selection` parameter (`GraphSelectionDto`, `{ local, remote }`, #498) of
  `get_commit_graph`, `locate_commit` and `search_commits` on both transports; `remote` has no
  default, so a caller can't drop it by leaving it out. The saved-selection setters name their
  list `local` / `remote` the same way.
- Exactly one branch in the graph selection, local and remote together (what "Isolate branch"
  sets), makes both `graph::graph_log` and `search_commits` (without a `branch:` term) walk
  first parents only (`GraphSelection::walks_first_parent`, #380): the branch's own commits and
  merges, not the merged side branches. `local: None` never counts as one. Merges keep every
  `parent_ids` entry; the frontend's `assignLanes` gives a merge parent that isn't in the list
  no lane (`hiddenParentIds`, drawn as a short stub) instead of a lane running to the bottom.
  No selection or several branches walk every ancestor. "Isolate branch" saves both selections
  (`isolateGraphBranch`): on a remote branch, local `[]` and remote `[name]`; on a local branch,
  local `[name]`, and remote `[]` only when a non-empty remote selection was saved (a
  never-saved one walks nothing and keeps every remote badge).
- "Collapse merges" (#617) is the optional `firstParent` of `GraphSelectionDto` (absent is
  `false`, sent only when on), saved per repository in `config.toml`'s `graph_collapse_merges`
  path list (`get/set_graph_collapse_merges`). With it, `graph_log` and `locate_commit` walk
  first parents from every start point; `search_commits` ignores it (it still narrows only for
  one isolated branch, `isolates_one_branch`), so a search finds commits inside collapsed merges.
  In any first-parent walk each merge row carries `mergedCount`, the size of `first..other`
  (every other parent of an octopus merge together), counted with one hide/push revwalk per
  merge row of the page; `get_merged_commits(mergeId, limit)` lists that range
  `TOPOLOGICAL | TIME` (a worker read). `CommitLocation.merge` (`{ mergeId, mergePosition,
  offset }`) names the merge row that holds a target the walk doesn't reach: along a tip's
  first-parent line the commits reaching the target come first, so a binary search with
  `graph_descendant_of` finds the last one, the merge. The frontend keeps the walk's rows
  (`graphRows`) and the expanded merges (`expandedMerges`, reloaded by `refresh()` while the
  merge is still a merge row) apart and lists `withExpandedMerges(rows, expansions)` as
  `commits`, so selection, keys, menus, history entries and the lines-changed badges see expanded
  commits as ordinary rows and never a collapsed one. `assignLanes(commits, merged)` gives a
  spliced commit whose first parent isn't listed a stub instead of a lane to the bottom. "Go to"
  loads the graph through `mergePosition`, then expands the merge to at least `offset + 1`.
- The graph's order (#1255) is the optional `order` of `GraphSelectionDto` (`"Default"`,
  `"CommitDate"`, `"AuthorDate"`; absent is `"Default"`, and `toGraphSelection` sends it only
  when it isn't), so the graph, `locate_commit` and `search_commits` walk the same order. It is a
  per-machine preference (`lib/graphPreferences.ts`, `localStorage`, Preferences → Graph), not a
  per-repository setting; `useAppState` puts it in the history key and reads the history again
  when it changes. `Default` is libgit2's `TOPOLOGICAL | TIME` walk, the order the graph always
  had. The two date orders are `graph::date_order`, git's `limit_list` plus
  `sort_in_topological_order` (the path `git log --date-order` / `--author-date-order` takes
  without a commit-graph file): collect the walk newest commit date first, count each commit's
  children among it (every parent, also those a first-parent walk didn't follow), then list a
  commit once its children are, newest first by the order's date. Both priority queues break ties
  by insertion order as git's `prio_queue` does, which libgit2's sort doesn't, so the date orders
  match the git CLI also for equal timestamps (`tests/graph_order.rs` compares them). It reads
  each commit once with `find_commit` (libgit2's sorted revwalk parses less), so only the date
  orders pay that. The order is part of the `WalkCache` key and of the cursor fingerprint (the
  default order's fingerprint is unchanged). Each `GraphCommit` carries `authorTimestamp` next to
  `timestamp` (the commit date) for the date column's choice.
- Stashes in the graph (#1254) come from the stash list, not from a walk: `StashEntry.baseId`
  is the stash commit's first parent, and the frontend's `withStashRows`
  (`lib/graphStashRows.ts`, through `useGraphStashRows` with the Preferences → Graph switch) puts
  a row for each stash right above that commit when it is among the rows, its only parent that
  commit. So paging, branch selections, Isolate and Collapse merges decide whether a stash shows
  (its commit must be a loaded row), and the walk and its caches never see stash commits.
  `layoutLanes(…, stashes)` claims the commit's lane before the stash's, so the stash sits beside
  the commit's line and joins it; above the first commit row the commit's lane runs through, so
  the Uncommitted changes row still links to it. `CommitGraph` takes the rows and the
  `stashRows` map: a stash row selects like a commit (the stash view shows it) but never joins
  a multi-selection, history edits and rebase plans see only the commit rows, `]` skips it, and
  its menu has the Stashes panel's actions (`stashActions`).
- Going back to the default clears a saved selection (`clear_graph_branch_selection`,
  `clear_graph_remote_branch_selection`, #402) instead of saving today's branch names, which
  would hide branches created later and, with one local branch, walk first parents only. The
  setters take a list, never `null`, so only these calls clear. "Show all branches"
  (`showAllGraphBranches`) clears both in one mutation. A dot click that turns every local
  branch on, and deleting a branch when every remaining one would be selected, clear the local
  one only (`coversEveryBranch` in `frontend/src/lib/graphSelection.ts`).
- The cursor is `<offset>:<fingerprint of the start oids and first-parent mode>` (the two
  things that decide the walk, so a changed remote selection changes it too); resuming
  re-walks and skips `offset` (polling cancel every 1,024 skipped commits), and any moved start
  point is `StaleCursor` instead of a duplicate or a gap.
- The graph pages the same way (#685): `get_commit_graph(limit, selection, cursor)` answers a
  `GraphPage` (`commits`, `nextCursor`, `stale`) from `graph::graph_page`, with the same cursor
  format (`graph::walk_fingerprint`). A cursor of another walk answers `stale: true` with no
  commits rather than an error, and the frontend reads the history again from the start.
  `useAppState.loadMoreHistory` appends the next page in the tab's read queue (after a running
  refresh, never alongside one). The worker keeps each walk's order and the ref badges in a
  `graph::WalkCache` (#835), so later pages, "Go to" and search pages slice the cached order.
  A refresh that reads the history again sends the rows it has as `loaded` (the `walk` and
  `badges` version of their pages and how many there are, #835); when the cache still holds
  that walk and those badges, `graph::graph_refresh_cached` answers only the rows new to the
  client plus a `refresh` layout (`New` rows from `commits`, `Kept` runs of the loaded rows) and
  the new badges of kept rows whose refs changed; rows a reset or a deleted branch took out of
  the walk drop out. `lib/graphRefresh.ts` rebuilds the rows. Otherwise (another worker, the
  Refresh command, a page whose badges differ from the rows before it) it reads as many rows as
  are loaded (`graphLimit`). `CommitGraph` renders only the rows in view
  (`components/useVirtualRows.ts`: one row height, measured from the first row; padding on the
  list for the others; `aria-setsize`/`aria-posinset` on the rows) and asks for the next page
  when the rows in view come within `LOAD_AHEAD_ROWS` of the last one. Without layout (a hidden
  tab, jsdom) every row renders. The command palette's listbox, its own scroller with group
  headings of another height between the options, windows the same way with
  `components/useWindowedListbox.ts` (#864): its top level lists a few commands per branch.
- Branch colours (#673): `useCommitGraphLayout` computes the lanes once per commit list in
  `RepoWorkspace`, for `CommitGraph` and for the sidebar: a branch's swatch, and the stripe on
  its badges, is the colour of the lane its tip's row sits on (`laneColors.branchLaneColors`); a
  branch whose tip isn't a loaded row has a neutral swatch. Lane colours follow the layout, so
  they can change when history changes.
- A refresh after any mutation (or a graph branch selection change) deliberately restarts an
  open search from page 1 rather than resuming its cursor.
- An open search highlights its matches in the graph by default (#687): `CommitGraph`'s
  `searchMatches` dims the other rows, `useSearchMatches` counts them ("3 of 100+") and steps
  through them in walk order (the graph's), reading the search's next round past the last loaded
  match, and Go to (`goToRevision(id, label, { keepSearch: true })`) shows each one: loading
  history, expanding a collapsed merge or explaining why the graph has no row. The search
  bar's **List** (`searchViewPreference.ts`, per machine) shows `CommitSearchResults`, the
  matches alone, instead.
- One in-flight search per repo: `WorkerHandle::search_commits` bumps a shared
  `SearchGeneration` (`Arc<AtomicU64>`) before queueing, and the running walk polls it, so a
  newer search or `cancel_search` stops an older one without going through the command queue
  (same reasoning as `CancelRegistry`).

## Cherry-pick sequences

- `git-core::pick` is a pure state machine: `cherry_pick_many`/`revert_many`/`continue_sequence`
  take and return a `SequenceState` (`SequenceRun { outcome, state }`, `state: Some` = "keep
  this", `None` = "no sequence any more"); `git-core` never stores this state itself:
  `repo-service` does, using the file formats in `rebase_file.rs`/`sequence_file.rs`. Those
  formats and `Serialize` on the few enums the wire DTOs carry (see "Wire DTOs") are
  `git-core`'s only serde.
- git's own terminal sequences (`git cherry-pick A B C`, `git revert A B`) keep their remaining
  list in `.git/sequencer/todo`. Wherever Browsitory finishes or clears a pick after a commit
  (the Commit button's `commit_with` and its leftover handling, a single `cherry_pick`/`revert`
  and its empty or failed step, Continue's step and its skips, a squash `start_merge`), it uses
  `commit::clear_commit_state`, git's post-commit cleanup, not libgit2's `cleanup_state` (which
  deletes every `state_files` entry: the merge and pick files, `BISECT_LOG`, `rebase-*` and
  `sequencer/`). It removes `MERGE_HEAD`, `MERGE_MODE`, `MERGE_MSG`, `AUTO_MERGE`,
  `CHERRY_PICK_HEAD` and `REVERT_HEAD` (as `git commit` does), and removes `sequencer/` only when a pick was finished and its todo has at most
  one line left (git's `have_finished_the_last_pick`), so `git cherry-pick --continue` carries on
  after a step committed in Browsitory (#241, D2-A). A missing or unreadable todo keeps the
  folder. It never touches `BISECT_LOG`, `rebase-*` or `SQUASH_MSG`, so, as with
  `git commit`, a commit no longer ends a `git bisect` started in a terminal.
  `merge::abort_merge` uses the same `clear_commit_state`, like git's `remove_branch_state`
  after `git reset --merge` (#249): it keeps `BISECT_LOG` and `rebase-*`, and keeps
  `sequencer/` for `git cherry-pick --continue` unless the aborted step was the list's last
  pick. It re-reads the index first (the worker's long-lived handle may predate a terminal
  merge). During a terminal rebase or `git am` it always refuses (`MergeError::TerminalRebase`,
  changing nothing): the conflicts and `MERGE_MSG` are the rebase's step, and so are the
  `MERGE_HEAD` git writes for a `--rebase-merges` merge step and the `CHERRY_PICK_HEAD` of an
  empty pick (`rebase -i`). Aborting those would make `git rebase --continue` drop the merged
  side branch. A merge started by hand during the rebase looks the same, so it is ended with
  `git merge --abort` in the terminal (#263). `pick::abort_sequence`'s leftover case and the rebase use `clear_operation_files`,
  which never touches `sequencer/`. A state file Abort can't remove is
  `MergeError::StateFiles` ("Couldn't remove git's merge state: …").
- **Terminal sequences** (#258, #253). `pick::terminal_sequence` reads git's files itself,
  since libgit2 calls a sequence between steps `Clean`: `Some` while `sequencer/todo` exists
  (per worktree). `kind` comes from the todo's first command (`pick`/`p`, `revert`/`r`, as
  `git status`), else `REVERT_HEAD`; `paused_on_conflict` = a pick head exists; `started_at` =
  `sequencer/head`; `rewinds` = HEAD equals `sequencer/abort-safety` and differs from
  `started_at` (git's `rollback_is_safe`; a manual `git commit` doesn't update `abort-safety`,
  so a step committed by hand turns rewinding off); `commits_to_remove` counts
  `started_at..HEAD` (capped at 1000). `head_info` reports it as `HeadInfo.terminal_sequence`.
  - Refusals (D5-A): while one is paused between steps, `check_ready` (every single and
    several-commit cherry-pick/revert), `continue_sequence` (before any step) and
    `rebase::start_rebase` refuse with `PickError::TerminalSequence` /
    `RebaseError::TerminalSequence` ("A cherry-pick started in a terminal isn't finished. …").
    git allows a single pick and a rebase there; refusing them keeps every paused pick in the
    repository the terminal's own step, so Abort can't mistake one for it. Merge, commit,
    amend, reset, checkout, stash and undo stay allowed and keep the list (#249).
  - Abort (D7-A): `pick::abort_terminal_sequence(repo, confirmed)` is `git cherry-pick
    --abort`. Like git it checks everything before writing anything, so a refusal leaves the
    paused step, its conflicts, the resolution in the work tree and the list byte-identical:
    another operation paused there (a merge) is `OperationInProgress`; damaged sequencer files
    (`TerminalSequence::damage`, in git's order: `head` missing or not a full id,
    `abort-safety` present but unparsable, the start commit missing when it would rewind) are
    `SequencerDamaged` (git refuses these too; the message points at `git cherry-pick --quit`;
    a missing `abort-safety` is "not safe", as git: no rewind, list removed); `confirmed`
    (`ConfirmedAbort`: HEAD, start, `rewinds`, `commits_to_remove` and `paused_on_conflict` as
    the UI showed them, so a step that paused after a between-steps confirmation isn't
    discarded without the dialog's warning) must still match, else `TerminalSequenceChanged`;
    the step's reset is planned by `merge::plan_operation_reset` (below); and a rewind is
    checked by `check_rewind`: the linked-folder guard, then every path that differs between
    HEAD and the start must be unchanged in the index and work tree (`status_file` empty; an
    untracked or ignored file in the way counts), except the step's own touched paths, which
    its reset puts back first; else `RewindBlocked(path)`. A path that is a folder in the work
    tree and in HEAD (a step replaced file `d` with `d/x`; `status_file` errors on a folder)
    blocks only if a status scan of the folder finds a changed, untracked or ignored entry. Only then: the step is reset keeping `sequencer/`
    (`merge::abort_step_keeping_list`), `rewind_to(started_at)` (shared with `abort_sequence`:
    SAFE `checkout_tree`, move the branch, or for a detached HEAD `reference("HEAD", …)` so the
    reflog says `reset: moving to <id>` as git's `reset --merge`), and `sequencer/` is removed.
    `commits_to_remove` counts up to `COMMITS_TO_REMOVE_CAP` + 1 (the UI says "more than
    1000"). Aborting only the step and keeping the list is not offered: `git cherry-pick
    --continue` would then take the aborted step as done and silently skip it.
  - `merge::plan_operation_reset` (used by `abort_merge` too) refuses, before writing, a touched
    path that is not a conflict and whose work-tree file differs from its staged version
    (a later edit, a type change such as a symlink, or an untracked file where the operation
    staged a deletion): `MergeError::WouldDiscard`, git's "Entry '…' not uptodate. Cannot
    merge." A conflicted path's work-tree file is the step's resolution and is discarded, as
    with git.
  - Routing: the worker's `AbortSequence` aborts the stored sequence if there is one, else the
    terminal one. `AbortMerge` without a stored sequence refuses a terminal sequence's step or
    list ("This cherry-pick was started in a terminal. Try Abort again to see what it will
    undo.", nothing changed); a merge paused during it is aborted as usual. git-core's
    `merge::abort_merge` itself keeps `git reset --merge`'s behaviour. The frontend sends every
    Abort of a terminal sequence (strip, commit box, palette) to `abortSequence` with
    `confirmed` (HEAD id and the fields shown), after a confirmation when it `rewinds` and
    removes commits; the worker refuses a terminal abort without one. Not undoable; the commits
    stay in the reflog.
- `repo-service`'s `SequenceStore` (`worker/sequence_store.rs`, a `StateFile` over the
  `sequence_file` codec, like `RebaseStore`) persists it as
  `<gitdir>/browsitory/sequence.json` (per worktree, versioned, temp file + `sync_all` + rename,
  like `undo.json`), written only when a sequence stops and deleted when it completes or is
  aborted. On load it must parse, have a known version (3; 2 has no `recordOrigin`, and a version 1 file loads as an error
  stop with an unknown original ref), and name commits that exist in the repository; anything
  else is logged once and treated as absent, never fatal. The format and these checks are
  `git_core::sequence_file` (`encode`/`decode`), so the other worktrees load the file exactly
  as its own worktree does (#293, `repo::HoldRule` below).
- Whether the stored state still matches the repository is checked when it is used, so a stale
  sequence stays visible and abortable: Continue requires git's paused pick (`CHERRY_PICK_HEAD` /
  `REVERT_HEAD`) to be the sequence's current commit, and HEAD to be where the stop left it;
  otherwise `OperationInProgress` / `HeadMoved`. With git state clean and HEAD unchanged (an
  error stop, or `git cherry-pick --abort` from a terminal) Continue retries the step. Only a
  conflict stop (`stoppedOnConflict`) accepts HEAD one commit further as the step finished by
  hand, and only if git's pick state is gone and the commit is recognisably the step (for a
  cherry-pick `pick::commit_matches_pick`: same author name/email/time, the step's message, and
  every path the step changes cleanly changed too; "This reverts commit <id>" for a revert). The index
  is re-read before use, so a terminal `git add` is seen. Abort aborts its own paused step (or
  the step's conflicts if `CHERRY_PICK_HEAD` was deleted), rewinds only when HEAD still names
  the ref the sequence started on (`originalRef`) and is still at the stop point and git has
  nothing else in progress, and otherwise just forgets the sequence (`rewound: false`). A
  renamed branch counts as that ref, as git's `cherry-pick --abort` rewinds it (#293): HEAD is
  at the stop point, `originalRef` no longer exists, and HEAD's branch's reflog records the
  renames from `originalRef` ("Branch: renamed <old> to <new>", written by `git branch -m` and
  libgit2, maybe in steps) at `originalHead` or a commit after it, so written during the
  sequence (a step's `post-commit` hook may rename too). An older rename from that name, or a
  branch switched to after `originalRef` was deleted, has no such entries and isn't rewound; nor
  is a rename whose reflog is gone. This reads reflog messages, which anyone can write (`git
  update-ref -m`), so it is a heuristic: a forged rename entry at such a commit would count.
- A stored sequence counts as "in progress" for undo (one pending entry, dropped on abort),
  blocks picks, merge, rebase, commit/amend, reset, checkout, branch switch, pull, stash
  apply/pop and reflog restore in the worker (`gate::gate_during_operation`, reading each
  command's `policy::Gate`), and, like a
  rebase, protects its branch (`gate::GateScope`, #171): deleting or renaming the branch named
  by `originalRef`, or adding a worktree on it, and stash save are refused while it is stored
  (a renamed branch would make Abort answer `rewound: false`; a stash would carry the paused
  step's index away). A detached or unknown `originalRef` protects no branch. It is reported
  as `HeadInfo.sequence`. The undo entry is labelled with the number of commits applied. `AbortMerge` aborts the
  whole sequence when one is stored, so a stale frontend can't strand the file.
- Empty steps are skipped (git stops for `--skip`), without hooks; so is a step that the
  continued step's `pre-commit` put back to HEAD's tree. The step Continue commits
  (the resolved, paused one) runs `git cherry-pick --continue`'s commit hooks through the commit
  path's helpers (`commit::run_commit_hooks` with `pre-commit` and source `merge`, then
  `create_commit_reporting` with the signing pseudo-hook and cancel, then `post-commit`), #133.
  A failing hook is `SequenceOutcome::HookFailed { hook, output, progress }` with the state
  returned unchanged and git's paused state (`CHERRY_PICK_HEAD`/`REVERT_HEAD`, the resolved
  index) untouched, so `sequence.json` still describes the paused step and Continue (with
  `no_verify` from "Continue without hooks") or Abort work as before; a cancelled hook is
  `PickError::Hook`, also with the state kept. The worker holds the #173 state lock across the
  hooks, as for any Continue.
- Steps applied cleanly (a single `cherry_pick`/`revert`, every step of `cherry_pick_many`/
  `revert_many`, and the steps Continue applies after the paused one) run what git's sequencer
  runs for a commit it creates (#183, D5-A; checked against `git cherry-pick A B C` in a twin
  repo): `commit::run_message_hook` (`prepare-commit-msg <COMMIT_EDITMSG> message`, the file
  written only when the hook is installed, no `pre-commit`/`commit-msg`), then
  `create_commit_reporting`, then `post-commit` while `CHERRY_PICK_HEAD` and `MERGE_MSG` are still
  there, as in git's `try_to_commit` (the parity tests log what each hook sees; a revert has
  `MERGE_MSG` only in git, and libgit2's `REVERT_HEAD` is not compared), and only then the state
  is cleared. git 2.53 passes no `GIT_REFLOG_ACTION` to these hooks, so Browsitory sets none.
  A failing (or message-emptying)
  `prepare-commit-msg` is `StepResult::HookFailed`: nothing is committed, git's pick state and the
  staged step stay, a single pick returns `PickOutcome::HookFailed` and a sequence stops as
  `SequenceOutcome::HookFailed` with `stopped_on_conflict` set, so Continue commits it through
  `finish_paused` (the full commit hooks) or the user commits it by hand. A cancel during
  `prepare-commit-msg` is `PickError::Hook` with the step paused likewise. D9-A: `run` checks the
  cancel flag before each step, so a Cancel during a step's `post-commit` (or between hooks)
  keeps that commit and stops the sequence after it as `SequenceOutcome::Stopped { kept,
  progress }`, not an error (state kept with `expected_head` at the kept commit); the UI shows
  "Stopped after "<summary>"; its commit was kept. Continue to resume." and Continue resumes
  with the next step. The hooks report on the pick's own operation
  (`pick-<n>`, `HookSource::Pick`) and the later steps of a Continue on its `continue-<n>`
  (`HookSource::Commit`, so they show on the sequence panel).
- A clean step and `finish_paused` treat a `cleanup_state` failure after the commit landed like
  `commit_with` does (`commit::cleanup_after_commit`: logged, `post-commit` still runs, the step
  counts and `next`/`expected_head` move past it, D7-A, #216). The next step then usually fails
  to write its own pick state and the sequence stops there; Continue first clears a leftover pick
  state that names the previous step while HEAD is still `expected_head`
  (`is_leftover_of_committed_step`; never after a conflict stop, whose pick state is the paused
  step), then goes on. Abort of a stored sequence (`abort_sequence`) clears such a leftover the
  same way, then rewinds to the start only while HEAD is still `expected_head`, which `run` sets
  to each step's base before the step and to the kept commit when it stops after one, so a step
  whose commit landed but whose state stayed behind is rewound with the rest. `start` drops
  repeated commit ids (keeping the first), so no two steps share an id and a pick state always
  names exactly one step.

## Bisect

`git_core::bisect` (#1278) runs `git bisect` without the git CLI (libgit2 has no bisect API) and
keeps git's own state, so a bisect moves between the app and a terminal either way: the files
`BISECT_START`, `BISECT_NAMES`, `BISECT_TERMS`, `BISECT_LOG`, `BISECT_EXPECTED_REV` and
`BISECT_ANCESTORS_OK` in `repo.path()` and the refs `refs/bisect/<bad>`, `<good>-<id>` and
`skip-<id>` (per worktree in git and libgit2), written in git's form and order. `start` is
`git bisect start <bad> [<good>]`, `mark` is `git bisect <good|bad|skip> <id>` in the session's
terms (custom terms work), `reset` is `git bisect reset` (switch back to the branch, or the commit
of a detached start, then git's `bisect_clean_state`).

- The commit to test is chosen by a port of git's `bisect.c`: candidates from a time-sorted walk
  of bad minus the goods, reversed; `do_find_bisection`'s weights and early "approximately
  halfway" return; `best_bisection`; with skipped commits `best_bisection_sorted` (distance, then
  id) and `managed_skipped`/`skip_away` with git's pseudo-random index; the goods-are-ancestors
  check with its merge base to test and its errors; "both good and bad"; the first bad commit or
  "only skipped commits left". `tests/bisect_app.rs` compares every step with `git bisect` on a
  twin (files, log, refs, HEAD, git's printed progress) for every first bad commit of a linear
  history and one with merges, with skips, and hands bisects between the app and the CLI.
  Candidates with equal commit times may come in another order than git's walk, and then a
  different (equally valid) commit can be chosen.
- Checkouts go through `branch::checkout_commit` (detached, its guards); `reset` through
  `branch::switch_branch`. Deliberate difference: a start or mark checks out before it writes
  anything, so a checkout refused over local changes (`BisectError::LocalChanges`) leaves the
  bisect as it was; git records the mark first and leaves the checkout to `git bisect next`.
  The errors git reports after recording a mark (bad merge base, goods not ancestors, both good
  and bad) record it too; a failed start removes its state, as git's does.
- Refused before writing: a start while a bisect runs, without a work tree or commit, or while
  a merge, pick, revert, rebase or `git am` is paused; mark/reset without a bisect; marks in a
  bisect started with `--first-parent`, `--no-checkout` or paths (`BisectInfo.terminal_only`;
  reset still works and skips the checkout for `--no-checkout`, as git does).
- `HeadInfo.bisect` (`bisect::info`) reads the terms, marks and files and runs the same choice
  without writing: `first_bad`, `possible_first_bad`, and `progress` (git's "N revisions left to
  test after this (roughly M steps)") while HEAD is the commit to test. Worker commands
  `BisectStart`, `BisectMark`, `BisectReset` take the state lock, record no undo entry (the
  bisect's refs and files lie outside the snapshots) and are refused while a stored rebase or
  sequence is paused; each runs `post-checkout` when HEAD moved, as `git checkout` does inside
  `git bisect`.

## Interactive rebase

- Pull (`remote::pull_after_fetch`, #1152) refuses only what it would overwrite, as `git pull`:
  no cleanliness check up front (it refused any change or untracked file, and in a sparse
  checkout always, since libgit2's status lists the missing files as deleted). Up to date,
  diverged and no-fast-forward come back whatever the local changes (the merge or rebase picked
  next checks its own way). The fast-forward's safe checkout keeps every other change, staged
  or not, and refuses a change to a file it writes or an untracked file in its way; that
  refusal is `RemoteError::DirtyWorktree { paths }` (wire kind `DirtyWorktree`), naming the
  files `branch::changes_in_the_way` finds, or `CheckoutConflict` when none is (an ignored file
  in the way). Undo records the pull as a `Full` snapshot, so local changes come back with it.
- `git-core::rebase` is Browsitory's own state machine; it does not use libgit2's `git2::Rebase`
  or write git's `.git/rebase-merge`. `start_rebase` first refuses any operation in progress,
  naming it (#265): a terminal rebase or `git am` (`RebaseError::TerminalRebase`, #263), a
  paused merge, cherry-pick or revert (`RebaseError::OperationPaused`: "A merge is in progress.
  Commit or abort it before starting a rebase."; a merge resolved to HEAD's side used to get
  through), a cherry-pick or revert started in a terminal and paused between steps
  (`RebaseError::TerminalSequence`, #258); a terminal bisect is none (#250). Then the plan, then
  tracked local changes
  (`RebaseError::LocalChanges`, #170: any staged change, or an unstaged change to a tracked file,
  including a skip-worktree file whose content (after git's filters) differs from the index,
  which libgit2's status hides; untracked and ignored files, submodules and a sparse checkout's
  missing skip-worktree files don't count, as with `git rebase`), because its
  rollback after a failed first step and Abort force-check-out the whole branch tree; from a clean
  tracked tree they can only discard what the rebase itself wrote (or edits made during a pause,
  as `git rebase --abort` does). It then checks out `onto` and detaches HEAD; each
  step is `repo.cherrypick` on the detached HEAD, committed by `land_current_step` (which then
  clears `CHERRY_PICK_HEAD`); squash/fixup groups collapse when the group ends; `finish` moves
  the branch and reattaches HEAD. The branch ref is untouched until `finish`.
- **A failed start** (#1539) rolls back to the branch (`check_out_original_branch`, then
  `reattach_original_branch`) only while no
  `finish` ran (`cursor < plan.len()`), the branch is still at `original_tip`, HEAD is detached
  at `expected_head` and every commit from there to `onto` is the rebase's own
  (`rebase::rolls_back`). Otherwise the rollback's forced checkout would land on a moved branch:
  a `finish` can fail after it moved the branch (another git process holds `HEAD.lock` when it
  reattaches HEAD), and a commit someone else (a hook, a terminal) made on the detached HEAD
  meanwhile would drop out, also one a later step landed on (#1546). With HEAD moved the kept
  rebase is `Diverged(HeadMoved)`: Continue refuses (git's builds on the commit) and Abort
  leaves HEAD there; where a step landed on it, Continue goes on and keeps it. The start
  then returns `RebaseError::StillPaused { error, state }` instead, the stop `Error`; the worker
  keeps `state` like a paused rebase and replies `error`, and the failed start keeps its own
  Undo label (its entry waits for Continue or Abort). git's rebase likewise stays in progress
  when its last ref update fails. A fold sets `fold_base` on that state; a pull's rebase passes
  it on.
- **A rollback that fails too** (#1542; another git process holds `HEAD.lock`, a file can't be
  written) also returns `StillPaused`, its `error` a `RebaseError::RollbackFailed` with both
  reasons, so HEAD is never left detached without a stored rebase. The checkout runs before HEAD
  is reattached, so the index and work tree may hold the branch's tree by then:
  `check_out_step` forgets git's paused pick and puts them at HEAD again, and Continue applies
  the failed step anew. (git doesn't: after an Abort that failed the same way its `--continue`
  commits the branch's tree as the step.) A failed Abort does the same when HEAD can't be
  reattached. If even that fails, Continue refuses what is left (`ChangesInTheWay`, below) and
  Abort can be tried again. A start that can't detach HEAD, or a rebase that keeps merges and
  can't move the branch, is still on the branch: `put_back_heads_tree` puts its files back. A
  fold rolled back to the branch whose fixup commit can't be taken off says that the changes are
  in it.
- **Reflog** (#1330): HEAD moves with git's messages, never libgit2's `set_head`/
  `set_head_detached` (`checkout: moving from …`, which `@{-1}` reads): `rebase (start): checkout
  <onto as given>`, each step's commit `rebase (<action>): <subject>` (a collapsed group with
  the last member's action; the group's intermediate commits write one entry more than git's
  amends, a reword one less), `rebase (finish): returning to <branch>` and, on the branch,
  `rebase (finish): <branch> onto <onto id>`; Abort and the start's rollback `rebase (abort):
  returning to <branch>`. Split parts stay `commit:` entries, as `git commit` at an edit stop.
- **`rebase.updateRefs`** (#1333): `start_rebase` records `RebaseState::update_refs`: the local
  branches at the plan's commits, except the rebased branch, those a worktree holds
  (`branches_held` under `MoveOrDelete`, git's `branch_checked_out`) and those at commits
  `leave_out_upstream` dropped (not in git's todo). Each gets the plan entry after which git's
  `update-ref` line would run (`update_steps`): git writes the line after its commit in history
  order, and reordering moves lines around it. The entries in history order (the heaviest
  increasing run, squash/fixup weighing less, so a fixup moved up counts as moved) stay put;
  a line runs after the last of them at or before its commit, plus the moved entries that
  directly follow (as `--autosquash` inserts a fixup before the target's `update-ref`).
  `record_update_refs` gives a branch HEAD once its step is done, inside an open group only while
  HEAD is the group's first commit (equal to git's), else at the joined commit. `finish` moves
  each with `reference_matching` from its starting commit, reflog `rewritten during rebase`; one
  moved meanwhile is left (git leaves it and stops with an error). Abort moves none. Another
  worktree's stored rebase holds them like a terminal rebase's `update-refs`.
- **Commits already upstream** (#1150), as `git rebase` leaves them out: `start_rebase` turns
  each `Pick` entry whose patch id (libgit2's `git_diff_patchid` of the commit against its first
  parent) equals that of a commit reachable from `onto` but not from the branch tip into `Drop`
  (`leave_out_upstream`, git's `--no-reapply-cherry-picks`), so a commit cherry-picked to the
  main branch or rebased there by a "Rebase and merge" pull request is left out before it can
  conflict with later upstream changes. A `Pick` leading a squash/fixup group keeps its pick;
  merge commits and empty commits have no patch id, as in git. Only upstream commits touching
  exactly the paths of one of the plan's get their patch id computed (the tree comparison is
  cheap, the patch id reads every blob). Then a step whose applied result adds nothing to HEAD
  is left out (`adds_nothing`, git's `--empty=drop`), also on Continue after a conflict
  resolved to nothing, as `git rebase --continue` drops it; a commit empty from the start is
  kept, as git keeps it, and an Edit step still stops (nothing staged on Continue ends it,
  #884). A squash/fixup group whose steps all added nothing leaves no commit. Pull with rebase
  is such a rebase, so commits that reached the upstream in another form (a squash merge makes
  them empty) no longer come back as empty duplicates to push. Twinned with `git rebase` in
  `tests/rebase_upstream.rs`.
- **Pull with rebase** (#1326, `pull_rebase`, the `PullRebase` command): the plan is not the
  planner's first-parent `commits_since` (which keeps a merge commit in, and `validate_plan`
  refuses it) but what `git pull --rebase` replays (`git rebase --onto <upstream> <fork point>`):
  the commits reachable from HEAD and not from the upstream or its fork point, merges left out,
  in the order of git's `rev-list --reverse --topo-order` (reimplemented: of a merge's parents
  the first one's line is replayed first). The fork point is `git merge-base --fork-point`
  (#1400, reimplemented: of the commits the upstream's reflog names, the one that is the only
  best common ancestor of HEAD and all of them), so after a force-push of the upstream the old
  upstream commits the branch still has are not replayed; both rebases use it. The committer of
  `rebase_merges` follows git's identity rules (`identity::committer`, #1372). `pull.rebase=
  merges` (`PullStrategy::RebaseMerges`, from git config only) is `git rebase --rebase-merges`
  for a pull: since the rebase engine replays a line of picks and can't pause inside a merge,
  `rebase_merges` builds the whole new history in memory (picks with `cherrypick_commit`, each
  merge merged again from its replayed parents with its message and author, cherry-picked and
  emptied commits left out, signed as a rebase signs), then checks out the new tip and moves the
  branch. A step that conflicts, a merge of a commit the upstream already has, or an octopus
  merge refuses the pull with nothing changed. Twinned with `git rebase`,
  `git rebase --rebase-merges` and (after a force-push) `git pull --rebase[=merges]` in
  `tests/pull_rebase.rs`.
- **Autostash** (#1332, `autostash`): with `rebase.autoStash` (a rebase, `rebase_merges`, a
  fast-forward pull that rebases) or `merge.autoStash` (a merge, a fast-forward pull), when
  nothing is paused and tracked files have changes, the operation stashes them first like
  `git stash create` + `reset --hard` (a stash commit outside the list; untracked files stay)
  and keeps its id in a file while it is paused: `MERGE_AUTOSTASH` (git's, so a terminal
  `git commit` or `git merge --abort` finds it) or `browsitory/rebase-autostash`. Putting it
  back stores it as "autostash" and pops it without `--index`, as git's `apply_autostash`; a
  conflict or refusal leaves it in the list. A merge puts it back when it doesn't pause, else
  in `cleanup_after_commit` and `abort_merge`; a rebase when it is done (start or Continue),
  refused, rolled back or aborted (an Abort that can't go back to the branch only moves it into
  the list). Twinned with git in `tests/autostash.rs`.
- **Messages that aren't UTF-8** (#1149, `message_text`): a rebase step's message, a group
  leader's, a cherry-pick's, a revert's subject and a fold's are read as git reads a message for
  a new commit: decoded by the commit's `encoding` header (ISO-8859-1 and Windows-1252; UTF-8
  without one), then any byte that still isn't UTF-8 read as Latin-1 (git's `verify_utf8`). The
  new commit is written in UTF-8 without the header, as git does with the default
  `i18n.commitEncoding`. Another encoding gets the Latin-1 reading (git converts it with
  iconv). After a paused cherry-pick or rebase step, libgit2's `MERGE_MSG` (the raw message) is
  written again in UTF-8 (with git's conflict list), as git writes it, for the commit box and
  `git commit`; `merge_message`
  reads the file's bytes, since git2's `Repository::message` panics on a byte that isn't UTF-8.
  Every subject and message shown or written from a commit reads it the same way (#1203): the
  graph, the commit header, the rebase planner, the reflog, a stopped or terminal sequence, a
  path-limited stash's message, a squash merge's `SQUASH_MSG`, a file/folder conflict's label
  and Export as patch. A reflog message holds whatever bytes its writer gave (git writes the
  subject as committed), so the reflog and the stash list read it as UTF-8 with the Latin-1
  fallback; the stash list reads `refs/stash`'s reflog itself, since git2's `stash_foreach`
  panics on such a message. libgit2's own stash names HEAD's subject as stored, so a stash on
  such a HEAD gets git's UTF-8 message in its reflog entry afterwards (the stash commit keeps
  libgit2's). Twinned with git in `tests/message_encoding.rs`.
  Such a commit stores its author and committer lines in the same encoding, and git re-encodes
  the whole commit (`logmsg_reencode`), so their names and emails are read the same way (#1214,
  `message_text::name`/`email`/`author`): in the graph, the commit details, blame, the rebase
  planner, recent authors, an `author:`/`committer:` search, `SQUASH_MSG` and Export as patch.
  A commit made from one (a rebase step, a cherry-pick, a fold, an amend, the commit box
  concluding a pick) gets the author in UTF-8 with its time, as git writes it; an author
  already in UTF-8 is copied unchanged. Recognising a step committed outside the app compares
  the authors so decoded. A reflog entry's committer is read with the Latin-1 fallback, like its
  message. Twinned with git in `tests/author_encoding.rs`.
- **Export as patch's mail headers** (#1228). libgit2's `git_email` writes the author's name
  and the subject raw. `patch::commits_patch` replaces its `From:` and `Subject:` lines with
  what git's `pretty.c` writes (`patch_mail::from_header`, `subject_headers`): a non-ASCII name
  or subject, or one holding `=?` or an ESC (git's `non_ascii` counts ESC), as
  `=?UTF-8?q?…?=` encoded words split before 76 columns (`add_rfc2047`; a name keeps only
  RFC 2047's `phrase` characters unencoded), a name with an RFC 822 special quoted, other long
  lines folded at 78 columns (`strbuf_add_wrapped_text`), the MIME headers when the message
  isn't ASCII (ESC included), `[PATCH 01/10]` numbers padded to the
  series' width, a blank line between two mails (`--stdout`) and the signature after `-- `
  (libgit2 writes `--`). The output is always UTF-8 (git would use `i18n.logOutputEncoding`).
  Apply as commits reads all of it back (`patch_mail::parse`, quoted names unescaped).
  Compared byte for byte with `git format-patch --stdout` in `tests/patch_mail_headers.rs`.
  `patch_mail::parse` also reads in-body `From:`/`Subject:`/`Date:` lines as `mailinfo`'s
  `check_inbody_header` (#1362; `tests/patch_inbody_headers.rs` against `git am`), and ends the
  message at `patchbreak`'s lines (`diff -`, `Index: `, `---` with only blanks after it,
  `--- <file>`). The `Date:` header is read by `git_date::parse`, as `git am` hands it to git's
  `parse_date` (#1374); a mail with one it can't read is refused, before any mail of the file is
  applied, as `git am` stops with `invalid date format` (`PatchError::InvalidDate`, #1410). A
  mail without `Date:` is dated now, as by `git am` (`tests/patch_mail_date.rs`).
- To git a paused Browsitory rebase is a cherry-pick on a detached HEAD: an edit or conflict
  stop is `CherryPick` with `CHERRY_PICK_HEAD` = the step (plus `MERGE_MSG` and, for a conflict,
  the conflicted index); an error stop (a step refused, e.g. a local edit in the way) is `Clean`.
  `git status` suggests `git cherry-pick --continue/--abort`; `git rebase --continue` says no
  rebase is in progress.
- **Terminal rebases** (#263). `repo::terminal_rebase` reports a `git rebase` or `git am` run
  in a terminal and not finished, per worktree: `rebase-merge/` is always a rebase,
  `rebase-apply/` is `git am` when it holds `applying` and a rebase otherwise (git's
  `wt_status_check_rebase`). It reads the branch (`head-name`, short name, empty when detached),
  `onto`, and the step (`msgnum`/`end`, or `next`/`last`); `git am` has no branch or onto.
  `head_info` reports it as `HeadInfo.terminal_rebase`. Browsitory's own rebase never writes
  these folders, so it is never taken for one.
  - Refusals: `repo::check_no_terminal_rebase` returns `TerminalRebaseInProgress` ("A rebase
    started in a terminal isn't finished. Continue it there with git rebase --continue, or abort
    it with git rebase --abort."; "A git am …" for `git am`), carried transparently by
    `PickError`, `RebaseError`, `ResetError`, `CommitError` and `MergeError`. It is checked by
    every pick and revert (`check_ready`), `continue_sequence`, `abort_terminal_sequence`,
    `start_rebase`, `rebase_continue`, `reset_to`, `amend_head`, Abort merge (see
    `abort_merge`) and `start_merge` while git's `MERGE_HEAD` exists (a `--rebase-merges` merge
    step). These all refused before as "an operation in progress" without naming it,
    except Abort merge, which reset the rebase's conflicted step and removed its `MERGE_MSG`
    (since #249 it no longer deleted `rebase-merge/`, so `git rebase --abort` still worked).
    Commit, staging and conflict resolution stay allowed, as `git commit` and `git add` are.
  - Commit behaves like `git commit` at the rebase's step (`commit::merging_now`,
    `picking_now`): with git's `MERGE_HEAD` (a merge step) it makes the merge commit with
    `MERGE_HEAD` as second parent and clears the merge's files, so `git rebase --continue` keeps
    the side branch; with `CHERRY_PICK_HEAD` (an empty pick) it keeps the picked commit's author
    and clears the pick's files. The resulting state files and rebased history are twinned with
    the git CLI. git writes that `MERGE_HEAD` without a final newline, which libgit2's
    `mergehead_foreach` rejects, so `commit::merge_heads` reads the file itself.
  - The rebased branch (`head-name` in any worktree's `rebase-merge/` or `rebase-apply/`) can't
    be deleted, renamed or checked out in a new worktree (`repo::BranchBeingRebased`, "topic is
    being rebased by a rebase started in a terminal. …"), from this or any other worktree, nor
    switched to from another worktree (`check_branch_not_rebased_elsewhere`), as git refuses.
    Undo refuses to move it, or to put HEAD on it from another worktree (`repo::HoldRule`
    below). HEAD is detached during the rebase, so libgit2's own checked-out checks don't see
    it.
  - Reflog restore (`reflog::restore_reflog_entry`, #287) refuses to move a branch that is
    being rebased in any worktree (`BranchBeingRebased`) or that a worktree holds
    (`repo::BranchHeld`, "branch 'topic' is checked out in another worktree at '<folder>'"). The
    first is `check_branch_not_rebased`; the second is `repo::branch_held` (#291), which Undo,
    Switch, branch delete and rename, and worktree add use too. It reads every worktree's git
    folder, like git's `get_worktrees` (a linked worktree whose `gitdir` file is gone isn't
    listed, as in git): the branch its `HEAD` is on, a terminal rebase's `head-name` and
    `rebase-merge/update-refs`, the branch a bisect started from (`BISECT_START`, while
    `BISECT_LOG` exists), and, for other worktrees whose HEAD is detached, Browsitory's own
    paused rebase (`rebase_file::decode`, the same check the owning worktree's `RebaseStore`
    loads with; this worktree's own is the worker's gate's). For other worktrees whose HEAD is
    on that branch, it also reads Browsitory's own paused cherry-pick or revert sequence
    (`sequence_file::decode`, the owning `SequenceStore`'s check; its `originalRef` branch,
    `BranchUse::Sequence`, "branch 'topic' has a paused cherry-pick in another worktree at
    '<folder>'", #293). A sequence runs on its branch, so HEAD stays attached during the pause.
    Once HEAD left that branch, the sequence no longer touches it: Abort doesn't rewind it, and
    Continue, which checks only the commit HEAD is on, goes on on HEAD's new branch. So it then
    holds nothing (the owning window's gate still protects `originalRef`). Which of these count
    follows the git command the action stands for (`repo::HoldRule`): Restore and branch delete
    follow `branch_checked_out` (`branch -f`/`-D`: all of them, in every worktree, this one too
    except its HEAD branch, whether or not HEAD is detached); Switch and worktree add follow
    `find_shared_symref` (HEAD, and a rebase's or bisect's branch only while that worktree's
    HEAD is detached; Switch skips this worktree, worktree add doesn't; update-refs don't
    count); rename follows `reject_rebase_or_bisect_branch` (rebase and bisect in worktrees
    whose HEAD is detached, this one too). A stored sequence counts under every rule. Undo uses
    the first rule for the refs it moves or deletes and Switch's for the branch it puts HEAD on,
    and returns the refusal as `UndoOutcome::BranchHeld` (the entry stays). Each case is twinned
    with the git CLI. A worktree whose folder is gone, or no longer has its `.git` file, still
    counts (locked on an unmounted drive, or not pruned yet); the refusal then says to run `git
    worktree prune`, or that the worktree is locked. Unlike git, rename, Switch and worktree add
    stay refused while a terminal rebase in another worktree (for rename and worktree add, any
    worktree) rebases the branch, whether or not HEAD is detached there
    (`check_branch_not_rebased`, #263). git counts a terminal `git cherry-pick`/`git revert`
    sequence in another worktree only through that worktree's HEAD, so `branch -f`/`-D`,
    `switch` and `worktree add` refuse its branch and `branch -m` renames it (HEAD moves along,
    and `cherry-pick --abort` still rewinds it: git records commits, not the name); Browsitory
    follows git for a terminal sequence. For its own sequence, rename is refused too, unlike
    git, as the owning window's gate refuses it: the stored sequence keeps the old name, which
    that gate protects, and Abort finds a renamed branch only through its reflog
    (`pick::abort_sequence`, below). The branch checked out in this worktree is still moved
    (ref only; the work tree and index stay), though `git branch -f` refuses that one: moving
    HEAD's branch back is what Restore is for. Moving this worktree's HEAD (detached, or its
    branch by `HEAD` or by name) has Reset's guards: refused during a terminal rebase
    (`TerminalRebaseInProgress`) or a paused merge, cherry-pick, revert or rebase
    (`ReflogError::OperationInProgress`, Reset's wording). The move is a compare-and-swap
    (`reference_matching` on the target read just before), so a ref moved meanwhile is left
    alone (`ReflogError::ReferenceMoved`).
  - No in-app Abort: `git rebase --abort` also restores an autostash, `--update-refs` branches
    and the apply backend's state, which Browsitory can't do exactly; the strip says to continue
    or abort in the terminal.
- `RebaseState` is plain public data (`plan`, `cursor`, `original_branch_ref`, `original_tip`,
  `onto`, `group_start_parent`, `expected_head`, `stop: Conflict | Edit | Error`). `Conflict`/
  `Edit` mean the step at `cursor` is applied to the index; `Error` means it isn't.
  `cursor == plan.len()` after a failed `finish`. A `finish` that failed after moving the
  branch left it at `expected_head` (HEAD): `moved_by_finish` makes Continue's retry, health and
  Abort take that as the rebase's own move, not as `BranchMoved` (#1539).
- **Persistence**: `repo-service`'s `RebaseStore` (`worker/rebase_store.rs`) writes
  `<gitdir>/browsitory/rebase.json` (per worktree, `version` 4, camelCase, temp file +
  `sync_all` + rename) when a start or Continue pauses or fails, deletes it on `Done` and after a
  successful Abort, and is read on every use (no cache), so a restarted or respawned worker and
  the other app see the same rebase. On load the plan must be non-empty with `cursor <=
  plan.len()` and not on a `Drop`, the branch a valid `refs/heads/` name, every id a commit in
  the repository and a `Reword` message non-empty; anything else is logged once and treated as
  absent. Versioning follows `sequence.json`: an additive change bumps the version and keeps
  reading the older one. When saving fails the worker keeps the state in memory for the session
  (`gate::RebaseMemory::fallback`, preferred over the file until the next successful save or clear) and
  reports the failure with the outcome.
- **Health** (`rebase_health`, reported as `HeadInfo.rebase.health`; the first failing check
  decides): the branch is gone (`BranchMissing`); it isn't at `original_tip` (`BranchMoved`),
  unless a failed `finish` left it at `expected_head`;
  git has an operation other than this rebase's own pick paused (`OtherOperation`); HEAD isn't
  detached at `expected_head` and isn't the step committed by hand (`HeadMoved`). Otherwise
  `Paused`. A diverged rebase stays stored and visible ("interrupted"); only Abort is offered.
  A `git bisect` started in a terminal is not another operation: every state check of the
  rebase (`resume_kind`, `rebase_health`, `is_step_committed_by_hand`, `abort_rebase`) uses
  `repo::no_operation`, so a rebase run during a bisect pauses, continues and aborts as without
  one. Landing a step, `finish` and Abort clear only the pick's own files
  (`commit::clear_operation_files`), so the bisect, and a terminal rebase's or cherry-pick's
  state, survive (#249, #250).
- **Fold staged changes** (`fold::fold_staged_into`, #883): after the start checks (and nothing
  staged, or unstaged changes to tracked files, refuse) it amends the latest commit, or commits
  the index as `fixup! <summary>` on the branch and rebases from the target's parent with that
  commit as a `Fixup` right after the target. `RebaseState::fold_base` (`foldBase` in
  `rebase.json`, format version 2) is the tip before the fold: Abort and a failed start that
  rolls back move the branch back there (a soft reset), so the changes are staged again.
- **Split a commit** (#884): `rebase_commit_part` commits the index at an Edit step's stop as a
  part (the edited commit's author, no hooks, signed like a step), moves `expected_head` to it
  and counts it in `RebaseState::split_parts` (`splitParts` in `rebase.json`, format version 3;
  `RebaseInfo.split_parts` while editing; version 4 adds `updateRefs`, #1333). The pick's `CHERRY_PICK_HEAD` stays, so the stop is
  still this rebase's own paused pick. Continue then lands what is staged as the last part, or,
  with nothing staged, ends the step without a commit: after parts, no last part; without
  any, the commit is dropped (owner decision: nothing of it is left). Refused at a commit
  that squash/fixup steps fold into (they would fold the parts back together).
- **An edit stop's rest** (#884, owner decision: no silent carry-over): `edit_rest` lists the
  unstaged changes to tracked files and the untracked files at paths the edited commit changes.
  Continue at an edit stop refuses with `RestLeft` (`ErrorKind::RestLeft`; `get_edit_rest`
  names the files) unless `rebase_continue_with_rest` gets `EditRest::Commit` (`stage_paths`,
  then land) or `Discard` (`discard_all_unstaged`, as Discard does).
- **Continue** (`rebase_continue`; `rebase_continue_with_message` passes a message for the step
  it lands from the index, refusing an empty one, which is how Edit commit… recommits under an
  edited message, #882):

  | Situation | Action |
  |---|---|
  | `cursor == plan.len()` | HEAD at `expected_head`, git clean: retry `finish` |
  | own paused pick, HEAD at `expected_head` | commit the index as the step (under Continue's message when given, #882), go on |
  | clean, HEAD at `expected_head` | re-apply the step (error stop, or `--abort` outside); with uncommitted changes to tracked files refuse (`ChangesInTheWay`, #1542): they would be committed with the step (git refuses unstaged ones and commits staged ones as the step) |
  | clean, conflict/edit stop, HEAD = the step committed by hand | adopt it (a `Reword` gets its planned message; a group still collapses), go on |
  | another pick/merge/revert paused | `OperationInProgress` |
  | anything else | `HeadMoved` |

  "Committed by hand" is `pick::commit_matches_pick`: one parent, `expected_head`; the picked
  commit's author name/email/time; its message (or a `Reword`'s planned message; comment lines
  and trailing whitespace ignored); and every path that applying the step onto `expected_head`
  changes cleanly is changed by the commit too (conflicted paths may be resolved any way, and an
  edit stop may change more). Author and time alone would accept another plan commit by the same
  author. A `Reword` whose pick landed before its amend failed has its pick as the last entry of
  `rewritten`; re-applying it only amends that commit (`finish_reword`, #1542; git would keep
  the old message). Refusals leave the state untouched; a later error
  marks the stop `Error` unless the step is still applied and paused. `finish` moves the branch
  with `reference_matching` against `original_tip` and refuses `BranchMoved`/`BranchMissing`
  instead of overwriting a branch that moved during the pause. A branch already at HEAD is left
  as it is: the retry of a `finish` that moved it, then failed (#1539; `git rebase --continue`
  fails there with "could not update refs/heads/…").
- **Abort** (`abort_rebase` → `RebaseAbort { restored }`): with HEAD at `expected_head` (or at
  the step committed by hand, which health reports as `Paused`), the
  branch still at `original_tip` and nothing else paused, it force-checks-out the branch, then
  reattaches HEAD (checkout first, so a refused checkout leaves HEAD where the rebase can still
  abort) — `restored: true`. A branch a failed `finish` left at `expected_head` is first moved
  back to `original_tip` (`reference_matching` against `expected_head`, reflog `rebase (abort):
  returning to <branch>`), as `git rebase --abort` resets it (#1539). A fold's Abort then puts
  the autostash back and takes the `fixup!` commit off the branch; when that fails (the branch is
  locked), HEAD is on the branch with the branch still at `original_tip`, which the next Abort
  recognizes (`is_half_aborted_fold`) and finishes (#1545). A branch moved or committed on since
  isn't that state. Otherwise (diverged) HEAD and refs stay where they are —
  `restored: false`: with HEAD still at `expected_head` the paused step is undone like `git
  cherry-pick --abort`; with HEAD moved only git's pick state is forgotten, so work staged on
  the other branch survives. The worker forgets the state only when Abort succeeded.
- **Writes in the worker**: a refused Continue (state unchanged) writes nothing, and neither does
  a failed Continue that finds HEAD moved by another writer (its commit lost HEAD's
  compare-and-swap), so one app never puts back a state the other app moved on from. A file that can't be deleted
  when the rebase ends is remembered as ended for the session (`gate::RebaseMemory::forgotten`),
  so it doesn't keep gating the repository.
- A stored rebase blocks the same commands as a sequence (`gate::gate_during_operation`, also
  after an error stop where git sees nothing in progress; both also refuse creating a branch,
  which checks it out), plus deleting or renaming the rebased branch or adding a worktree on it
  (it isn't checked out, so git would allow it) and stash save, counts as in progress for undo, and
  is reported as `HeadInfo.rebase { branch, onto, currentStep, totalSteps, health }`, which the
  frontend reads on every refresh (there is no separate progress call).

## Git hooks

- Hooks from git config (#1402): `git-core::hook_config` reads `hook.<name>.command`/`.event`/
  `.enabled` and `hook.<event>.enabled` from `repo.config()`'s entries (libgit2 lists them
  system → global → local, git's order) as git's `hook.c` does: an event read again moves its
  hook last, an empty event clears the hook's events, and a valueless `hook.*` key, a hook named
  after an event, or an enabled hook with an event but no command is git's fatal error, for every
  event. `run_hook` runs those first, each as `sh -c '<command> "$@"' '<command>' <args>` (Git
  for Windows' `sh.exe` on Windows) with the same input, then the hooks-folder hook; all run
  (serially: no `hook.jobs`), the outcome fails when one did, their output is joined, and a
  timeout ends the run. `hooks::will_run` (folder or config) decides whether a hook counts as
  installed (`installed_hooks`, the message file, `pre-push`'s phase).
- `git-core::hooks` finds a hook in `core.hooksPath` (relative to the worktree root) or
  `<common dir>/hooks` and runs it through `git-core::process::run_captured`, a generic
  captured-run helper, with cwd = worktree root and `GIT_DIR`/`GIT_WORK_TREE`/`GIT_INDEX_FILE`/
  `GIT_PREFIX` removed from the environment (git sets none of them for hooks; a pinned `GIT_DIR`
  breaks hooks that `cd` into a subdirectory; commit hooks get `GIT_INDEX_FILE` back): stdout and stderr share one `std::io::pipe` (true `2>&1` order), the last
  64 KiB are kept (ANSI escapes and `\r` redraws stripped), the child is polled every 20 ms for
  exit, cancel and a 10-minute deadline, and it is always reaped. On Unix it starts a new
  session (`pre_exec` → `setsid`, #126; not combined with `process_group(0)`, which std applies
  first and which makes `setsid` fail with `EPERM`): it leads its own process group, and
  timeout/cancel `killpg(pid, SIGKILL)` that group (the pid can't have been reused, the child
  isn't reaped yet), so its children die too. It also has no controlling terminal, so a hook
  that opens `/dev/tty` fails at once with `ENXIO` instead of being stopped by `SIGTTIN` when the
  app was started from a shell. After exit the pipe gets a 2 s drain grace in case an escaped
  grandchild holds it open (the hook's result is not held up longer than that). Windows runs
  hooks through Git for Windows' `sh.exe`, started with `CREATE_SUSPENDED`, assigned to an
  unnamed job object and only then resumed (`process/job_windows.rs`, hand-written kernel32
  FFI, #122, #180), so nothing the hook starts directly or through its descendants can escape
  the job. Out of reach: processes a broker starts on the hook's behalf (COM/DCOM activation,
  Task Scheduler, WMI, a service), which belong to the broker's tree, and the fallback below
  when the job can't be created or assigned. std closes the primary thread's handle, so
  `resume` finds the process's threads with a Toolhelp32 snapshot (retried a few times;
  `OpenThread` + `ResumeThread`, skipping a thread that fails); a hook of which no thread could
  be resumed is killed at once instead of waiting out the time limit. Timeout/cancel `TerminateJobObject` and then kill the child, so
  programs the hook started die too. There is no `KILL_ON_JOB_CLOSE` (D6-A): a hook that exits
  normally keeps its background processes, as on Unix. If creating or assigning the job fails,
  the hook still runs and only the child is killed.
- Gate hooks live in `git-core`: `commit`/`amend_head` (`pre-commit` → reload the index only if
  it ran → `prepare-commit-msg` → `commit-msg` via `<git dir>/COMMIT_EDITMSG` → commit →
  `post-commit`), `commit_with(.., CommitHookSet::CleanMerge { head, merge_heads }, ..)` (#124:
  while exactly that merge is staged, `pre-merge-commit` in place of `pre-commit` and no
  `post-commit`, as `git merge` runs them; the message hooks get `<git dir>/MERGE_MSG`
  (`MessageFile::MergeMsg`, #183, D6-A), as with `git merge`), the picks and `continue_sequence`
  (see "Cherry-pick sequences") and `push_refs`'s `push_negotiation` callback (`pre-push` with git's stdin,
  after the ref advertisement and the lease check, before any pack data). Every push
  (`push_branch` and its `push_current_branch` wrapper, force push, tags,
  `delete_remote_branch`, `delete_remote_tag`) funnels through `push_refs`, so all of them run
  `pre-push`.
  `patch::apply_patch_with(.., PatchApply::Commits, hooks)` (#747) runs `git am`'s hooks per
  mail: `applypatch-msg <git dir>/COMMIT_EDITMSG` before the mail is applied (re-read after),
  `pre-applypatch` once it is in the index (the index is re-read if it ran), then the commit;
  `no_verify` skips both. A rejection is `PatchError::HookFailed { hook, output, subject }`
  (`PatchApplyOutcome::HookFailed` on the wire) and takes the whole series back like a mail that
  doesn't apply. `post-applypatch` runs once per commit only after the whole series landed (the
  owner's choice for #747; `git am` runs it after each commit), result ignored. The worker
  reports them under `HookSource::Patch` on an `apply-<n>` operation (`HookRunStrip`, Cancel).
  The rebase hooks (#1360) also live in `git-core`: `rebase::run_pre_rebase` runs
  `pre-rebase <upstream>` in `start_rebase_with` after its own refusals (and the autostash) and
  before `ORIG_HEAD` or any checkout, with the `onto` as given (pull's rebase,
  `pull_rebase::start_pull_rebase`, and `rebase_merges` pass the upstream's commit id, as
  `git pull` does); a failure, or a hook that can't start, is `RebaseError::HookFailed`, which
  the worker sends as `ErrorKind::HookFailed` with the output as the message
  (`ErrorDto::from_rebase_error`), and `no_verify` (`noVerify` on StartRebase, PullRebase and
  FoldStaged) skips it. Fold runs it after committing the fixup, which a refusal takes back.
  `RebaseState::rewritten` collects `(old, new)` as steps land (`after_landed`: a squash/fixup
  group maps every member to the group's commit; a step that added nothing isn't listed; a
  split maps the commit to its last part), persisted in rebase.json (version 5), and `finish`
  runs `hooks::run_post_rewrite(.., "rebase", ..)` once the branch moved, before the autostash
  comes back; `rebase_merges` lists its commits in git's `--rebase-merges` todo order
  (`todo_order`). `rewrite_head` (amend, Reword of HEAD) and Fold into HEAD run
  `post-rewrite amend` after `post-commit`. As git's sequencer (#1368), a rebase runs
  `post-checkout <tip> <onto> 1` once `start_clean_rebase` detached at its base
  (`hooks::run_post_checkout`, also with `no_verify`), and `land_current_step` runs
  `post-commit` after each commit, including the step Continue lands. A `Reword` reached
  without a pause is committed as picked and then amended with its message, and each
  squash/fixup member amends the group's commit so far (a commit on `group_start_parent` with
  the leader's author and `group_message`): both through `land_amend`, which moves HEAD and runs
  `post-commit` and `post-rewrite amend <before> <after>`, so the reflog has git's entries too.
  `after_landed` then keeps that last amend as the group's commit (`is_group_commit`) and only
  collapses a chain committed by hand. An edit stop keeps its step uncommitted (#882, #884), so
  it is one commit at Continue where git picks at the stop and amends (owner decision, pinned
  by `an_edit_stop_commits_its_step_once_at_continue`). `rebase_merges` builds its commits in
  memory, so it runs `post-checkout`, a `post-commit` per commit made and `post-rewrite` once
  the branch moved. git also runs `prepare-commit-msg` for each commit and `pre-commit`/
  `commit-msg` for a reword's amend; Browsitory's rebase doesn't (#1444). All of these report
  under the rebase's `HookSource::Pick` operation; the post hooks' results are ignored. Right
  before the hook, `run_post_rewrite` copies the rewritten commits' notes as git does there
  (`notes::copy_for_rewrite`, #1439: the refs `notes.rewriteRef` names, globs expanded, only
  under `refs/notes/`; `notes.rewrite.<amend|rebase>`; `notes.rewriteMode`; one notes commit
  per ref with git's message), so every rewrite that runs the hook (also a squash's or reword's
  `post-rewrite amend`) copies them, best-effort, inside the operation's undo step.
  Otherwise `post-checkout`/`post-merge` run in the `repo-service` worker after successful
  commands only, so undo restores and other git-core internals never trigger them. Add worktree runs
  `post-checkout <zero id> <new HEAD> 1` in the new worktree after its checkout
  (`worker::worktree::check_out`, on a `switch-<n>` operation, #1360); a merge into an unborn
  branch runs no `post-merge`, as git (#1361). Each runs on its
  command's own operation, before the cancel id is released and before the reply
  (`worker::hooks::run_post_hook_reported` / `run_post_hook_on`, #178, #185): a clean merge's
  commit runs `post-merge 0` on `commit-<n>`; a branch switch and a commit checkout run
  `post-checkout` on `switch-<n>` / `checkout-<n>`; a fast-forward or squash `StartMerge` runs
  `post-merge 0|1` on `merge-<n>`. Each reports `Started`/`Finished`, `cancelTransfer(id)` stops
  it, and its result (cancel included) never changes the command's outcome; `no_verify` doesn't
  skip it. A pull that fast-forwarded sends `TransferEvent::Progress { phase: RunningHook }` on
  its own transfer operation (only when `post-merge` is installed) and runs `post-merge 0` with
  the pull's cancel check, before `Completed`; the toolbar's transfer progress (`RepoActivity`) labels `RunningHook` by
  operation (`Pull` → `post-merge`, else `pre-push`).
- `HookEvent::{Started, Finished}` carry `source: HookSource` (`Commit` for commit, amend and
  Continue; `Checkout`, `Merge`, `Pick`, `Patch`), sent as `source` in both transports' `hook-progress` /
  `hookProgress` payloads (#185). The frontend keeps it in `state.hookRun`: a `Commit` hook shows
  in the commit box and sequence panel (`HookStatus`), any other in the non-modal `HookRunStrip`
  ("Hook status", role `status`) under `OperationStatusStrip`, with Cancel (D8-A). `RepoClient`
  method signatures don't change; the transports create the event channel per command.
- `commit_with` re-reads the merge after the pre hook and again after the message hooks (#183):
  if the state is no longer `Merge`, or HEAD or `MERGE_HEAD` changed (a merge aborted and
  restarted in a terminal during `pre-merge-commit`), it returns `CommitError::MergeChanged` and
  commits nothing; the first check comes before the message file is written, so a restarted
  merge's own `MERGE_MSG` is kept. Once the commit landed, `commit::clear_commit_state` (see
  "Cherry-pick sequences") and `clear_squash_message` failures are logged (`commit::cleanup_after_commit`) and the result is
  still `Ok` (D7-A): post hooks run, the worker forgets the clean merge, the frontend clears the
  message, and the leftover merge/pick state stays visible in the operation strip, where Abort
  clears it harmlessly (worktree and index equal the new HEAD). A later commit that finds such a
  leftover merge (every `MERGE_HEAD` already in HEAD's history) clears it first and commits as an
  ordinary single-parent commit, so no second merge commit is made. Otherwise the parents are
  reduced as `git commit` does (`reduce_heads`, #227): HEAD and the `MERGE_HEAD` commits without
  repeats and without any commit another of them has in its history (so a mixed octopus
  `MERGE_HEAD` keeps its other parents, and a HEAD the merged commit contains is dropped too),
  unless `MERGE_MODE` says `no-ff`. libgit2 always writes `no-ff` there; `start_merge` rewrites it
  as `git merge` does (`no-ff` only for `FastForward::Never`, else empty); if it still can't be cleared,
  `CommitError::LeftoverMergeState` refuses the commit. A leftover cherry-pick is handled the
  same way (#226, D3-A): when HEAD is the pick's own commit (`pick::commit_carries_pick` with
  `Coverage::Exact`: one parent, the picked commit's author with its time, and exactly the
  pick's result on every path it changes cleanly onto HEAD's parent, at least one; the message
  isn't compared, since `prepare-commit-msg` may have rewritten it), the commit clears the
  leftover first and is authored by the user, not by the picked commit's author. Both
  leftovers are cleared with `clear_commit_state`, so a terminal sequence's `.git/sequencer`
  and the rest of its todo stay, as after `git commit` (#241). If it can't be cleared, `CommitError::LeftoverPickState` refuses the
  commit. A paused pick's HEAD is the commit the pick applies to; it matches only if it has the
  picked author to the second and the pick's exact content on every cleanly changed path. The
  usual way that happens is a duplicate pick: `git cherry-pick X` run again in a terminal once
  HEAD is X's pick stops as empty and leaves `CHERRY_PICK_HEAD`. That is deliberately treated
  as a leftover too: clearing it is the outcome of `git cherry-pick --skip`, and a sequence's
  todo stays, so `git cherry-pick --continue` goes on with the next step (tested with the git
  CLI). Not recognised, so the commit takes the picked author
  as before: a pick with no clean change, a merge commit picked with a mainline (the parent used
  isn't recorded), and any error while checking (it never blocks a commit). A leftover revert
  is handled the same way (#232): HEAD is the revert's own commit when it has one parent, a
  message that still says "This reverts commit <full id of REVERT_HEAD>", and exactly the
  revert's result on every path the revert changes cleanly onto HEAD's parent, at least one
  (`pick::commit_carries_revert`). The author can't tell (a revert is authored by the user), so
  the message line stands in for it; a commit that undoes the same change by hand is not taken
  for the revert. The commit then clears the leftover, so `prepare-commit-msg` gets `message`,
  not `merge`; if it can't, `CommitError::LeftoverRevertState`. Not recognised: a revert of a
  merge commit, and a message hook that removed the line.
- Stale vs. live operation state (#240): git itself never calls `MERGE_HEAD`,
  `CHERRY_PICK_HEAD` or `REVERT_HEAD` stale. While one exists, `git status` shows the operation
  in progress, `git commit` pre-fills `MERGE_MSG` (hook source `merge`) and finishes it, and
  `git commit --amend` refuses for a merge or cherry-pick (it amends with a `REVERT_HEAD` and
  removes it). Browsitory calls the state a leftover only when HEAD already carries the
  operation's change by the three checks above (`commit::leftover_operation`): a history walk
  for a merge, heuristics for a pick (author, time and content) and a revert (message line and
  content). The index must have no conflict stages: a paused operation with conflicts is never a
  leftover, even when HEAD was moved onto `MERGE_HEAD` in a terminal, so nothing is cleared
  before the commit or amend could succeed. Any other state is an operation in progress and
  treated as git treats it. A leftover is never removed on its own: it
  is reported as `HeadInfo.operation_leftover` (the strip says "… already applied" and that its
  changes are already in the last commit, and keeps Abort; disabled actions give the same
  reason; the commit box isn't pre-filled with `MERGE_MSG`, and amend is offered), and it is
  cleared by Abort, by the next commit (above) or by `amend_head`, which clears it with
  `clear_commit_state` before amending (the same `Leftover…State` errors if it can't). An amend
  during an operation in progress is still `OperationInProgress`, also for a revert, where git
  would amend. `head_info` lists no `pre-merge-commit` for a leftover merge: the next commit is
  an ordinary one. Cost: `head_info` runs the check on every refresh, but only while git shows
  a merge, cherry-pick or revert. The pick check compares author and time, and the revert check
  the message line, before it does an in-memory pick or revert onto HEAD's parent.
- A pull drops its cancel flag (`TransferOp::clear`) before `post-merge`, so a Cancel pressed
  during the fetch that came too late to stop the pull doesn't kill the hook at once; only a
  Cancel pressed while `post-merge` runs stops it.
- Clean merges (#124, D1-A/D2-A): Browsitory never creates the merge commit in `start_merge`; a
  clean non-fast-forward merge (`MergeOutcome::Merged`) is staged and committed from the commit
  box. The worker remembers such a merge in memory (`worker/merge.rs` `CleanMerge`: HEAD and the
  `MERGE_HEAD` commits) and, while the repository still shows exactly that merge, commits it with
  `CleanMerge::hook_set()` (the same HEAD and heads, which `commit_with` checks again before and
  after the hooks) and runs `post-merge 0` after the commit (not when the merge is
  staged), and only when `commit_with` reports `Committed::merge_hooks` (the merge was still in
  progress at commit time, not aborted by another window or a terminal in between). The memory is cleared by any other `StartMerge` result, by `AbortMerge` and by a
  successful commit; a failed or cancelled commit keeps it, so "Commit without hooks" is
  `git merge --no-verify`. After a restart, or for a merge started by the other window or
  outside Browsitory, there is none and the commit runs `git commit`'s hooks, which is what git
  does for `merge --no-commit` + `commit`. A merge that had conflicts always runs the commit
  hooks, as in git. The same fallback applies when Undo takes back a clean merge's commit (the
  merge is staged again, but the memory was cleared by the commit). The worker's
  `GetHeadInfo` lists only the pre-hook the commit will run in `commitHooks` (`pre-merge-commit`
  while the remembered merge matches, else `pre-commit`), so **Skip hooks** and its tooltip
  name the right hook.
- A hook failure crosses IPC as data: `CommitOutcome::HookFailed` for commit/amend, and
  `TransferErrorKind::HookFailed` + `hookOutput` for pushes. Hook output is the only process
  output forwarded over IPC; remote sideband text still is not.
- Progress: `HookReporter` → `HookEvent` → `hook-progress` / `hookProgress` for commit, amend
  and sequence Continue; `TransferPhase::RunningHook` for pushes. Commit/amend/Continue get
  `commit-<n>`/`amend-<n>`/`continue-<n>` ids in `CancelRegistry`, so `cancelTransfer` stops a
  running hook. Hooks block the repo worker like
  signing does.
- Commit trailers (`Co-authored-by` from the commit box) are appended by the worker with
  `git_core::commit::append_trailers` *before* `commit`/`amend_head`, so `prepare-commit-msg` and
  `commit-msg` see them, as with `git commit --trailer`.
- Sign off (#1299): `Commit`/`AmendCommit` carry `sign_off`, and the worker then adds the
  committer's `Signed-off-by` (`git_core::commit::append_signoff`, from `repo.signature()`) after
  the trailers, before the hooks, as `git commit -s`; Reword… never. Its trailer block is git's
  (`git interpret-trailers`: all trailers, or a sign-off or cherry-pick line and at least a
  quarter trailers) and it is skipped only when the block already ends with that line, so it can
  differ from `append_trailers`' stricter block for co-authors. The frontend keeps the choice
  per repository in `localStorage` (`lib/signOff.ts`) and the commit and amend actions read it
  when they send, so every way to commit (the box, Commit and push, the palette, a retry
  without hooks) honours it; the client sends `signOff` only when set.
- Commit all and commit with no changes (#1349): `Command::Commit` carries
  `git_core::commit::CommitOptions { all, allow_empty }` (`commit_configured`). Without
  `allow_empty`, a commit whose tree is HEAD's (the empty tree on an unborn branch) is refused
  after `pre-commit` and before the message hooks, as `git commit` does, with git's reason
  (`NothingToCommit`); concluding a merge, cherry-pick or revert is exempt. `all` stages the
  tracked changes (`stage::stage_tracked`, `git add -u`) inside the same command, so staging and
  commit are one undo step, and writes the index file back (`stage::IndexSnapshot`) when the
  commit fails, as `git commit -a` keeps its temporary index only on success. After any commit
  that concludes nothing, a leftover `MERGE_MSG` is removed, as git does. The frontend computes
  Commit all from the status (unstaged tracked changes, nothing staged) and a per-machine
  preference (`lib/commitOptions.ts`); the client sends `all`/`allowEmpty` only when set.
- Cherry-pick options (#1350): `PickOptions { record_origin }` on `CherryPick` and
  `CherryPickMany` (`cherry_pick_with`, `cherry_pick_many_with`) adds git's `-x` line
  (`commit::append_origin`, trailer block found as for the sign-off) to the committed message,
  to the `MERGE_MSG` of a paused pick (which also takes git's `# Conflicts:` heading) and, via
  `SequenceState::record_origin` (`sequence.json` version 3, `recordOrigin`), to Continue's
  commits. Browsitory's sequences don't write git's `.git/sequencer`, so there is no
  `opts/record-origin` to keep. `ApplyWithoutCommit` (`pick::apply_without_commit`) is `-n`: the
  commits' changes are merged in memory, each onto the tree of the ones before, then written by
  a safe checkout of the combined (or the conflicting step's) index after the pick's checks and
  libgit2's own local-change check (its checkout skips a changed file when conflicts are
  allowed). It leaves no `CHERRY_PICK_HEAD`/`REVERT_HEAD`, only `MERGE_MSG`; the frontend keeps a
  `MERGE_MSG` without a paused operation as `preparedMessage`, which fills the commit box but
  blocks nothing, and Undo of the entry ("… without committing") removes it.

## Worktree writes and symlinks

libgit2's *forced* checkouts (and plain `std::fs` writes) follow a symlink that replaced a
tracked file, or a tracked folder on the way to one, so they could write or delete outside the
repository (#114). `git-core::worktree_guard` owns every rule about this:

- Every forced checkout calls `worktree_guard::prepare_forced_checkout` immediately before
  libgit2 runs: it `scan`s the checkout's source (target tree or index) **and** the current HEAD
  tree and index (a forced checkout also deletes what those track and the target lacks), limited
  to the checkout's literal paths, and `clear_hazards` removes each link found (only the link,
  never its target, never recursively; a Windows directory link with `remove_dir`). A link that
  no tracked path goes through is the user's and is left alone; a source entry that is itself a
  symlink is not a hazard. Call sites: `reset_to(Hard)`, `discard_file`, undo/redo
  `checkout_from_index`, `abort_merge` (merge, cherry-pick, revert, sequences),
  `resolve_whole_file`, `check_out_known_tree` (abort rebase and its rollback).
- With `core.ignorecase` on, `prepare_forced_checkout` first refuses (`worktree_guard::CasePair`,
  writing nothing) when the checkout's target, HEAD or the index holds a case pair (`A` and `a`,
  compared as libgit2's ignore-case index does: whole paths, ASCII case only) that the checkout
  selects: any pair for a whole-tree checkout, a pair one of the literal paths selects otherwise
  (#403). libgit2 1.9 keeps only one of such a pair in its index, and depending on directory
  order deletes the other's file, even when both are named as paths
  (`tests/case_pair_checkout.rs` pins this; the stash's own form of it is `StashError::CasePair`,
  #392). Seen: `reset_to(Hard)` deleted `d/f` of `D/f`/`d/f`, rebase abort dropped it from the
  index too, and `discard_file("x/B")` left `x/b` twice in the index. A path-limited checkout of
  other paths keeps the pair and goes ahead. `start_rebase` runs the same check (onto, HEAD and
  index) before it writes anything. Undo/redo routes around it: a pair member is never one of
  `checkout_from_index`'s paths but a raw write.
- Merge-like steps refuse a case pair they bring in (#522): with `core.ignorecase` on,
  `worktree_guard::refuse_case_pair_brought_in` (`CasePairBroughtIn`, writing nothing) refuses
  a result that holds a pair HEAD's tree doesn't. libgit2's in-memory merge holds both names,
  but its ignore-case index takes `a` for `A`'s entry: the commit made from it kept one name
  (`a` without `A`, or `A` not recorded) and left the other's file untracked. It runs next to
  `find_file_folder_conflict` on each in-memory result: a rebase step (`advance`; the step
  stops as an error, so Continue retries and Abort works, or `start_rebase` rolls back), a
  cherry-pick or revert step (`pick::step`, single or in a sequence), a merge or squash
  (`merge_commits`), a stash apply's `merge_trees` (with `--index` both), and the tree a
  fast-forward merge or pull checks out (libgit2's safe checkout kept one name in the index and
  didn't write the other's file). Only the result is compared with HEAD, not their union: a
  case-only rename (`A` in HEAD, only `a` in the result) holds no pair, and libgit2 commits it
  correctly. A pair HEAD already holds is refused by a merge or squash up front (#512,
  `merge::refuse_case_pair_held`, `CasePair`): libgit2's merge checkout fails on it with a raw
  "1 conflict prevents checkout" even when the merge touches neither name. A fast-forward, a
  cherry-pick, a revert, a switch and a checkout keep both names and go ahead
  (`tests/case_pair_held.rs`). A clone refuses one the same way (#512): with `core.ignorecase`
  on for the new repository (a global setting on a case-sensitive file system),
  `clone::checkout_clone` runs `refuse_case_pair` on the fetched tree before its forced
  checkout, and the clone is removed (`CloneError::CasePair`).
- Cost of the case-pair check (#512, `worktree_guard`'s ignored `case_pair_cost`, release build,
  100,000 files): a whole-tree check walks the target, HEAD's tree (once when it is the target)
  and the index, about 0.19 s. A path-limited one (discarding a file) collects only the names
  its paths select (`selected_case_pairs`: the index filtered, tree walks that skip every folder
  neither on the way to nor below a selected path), about 0.01 s instead of 0.18 s.
- Switches and checkouts refuse a case pair they bring in the same way (#532): `switch_branch`,
  `checkout_commit` (a commit, tag or remote branch) and `create_branch` (before the branch is
  created) run `refuse_case_pair_brought_in` on the target tree against HEAD's tree, after the
  linked-folder check. libgit2's safe checkout kept one name in the index and didn't write the
  other's file, so the next commit recorded a deletion. `create_worktree` runs it with no base
  (the new worktree's index starts empty), so any pair in the tree is refused. Refused rather
  than written around (as undo and aborts do): on the case-insensitive drives
  `core.ignorecase` exists for, both files can't exist at once anyway. Reflog restore moves
  only a ref and checks nothing out.
- A submodule update refuses one too (#534): `check_submodule_tree` runs
  `refuse_case_pair_brought_in` in the submodule, on the target commit's tree against the
  submodule's HEAD tree, with the submodule's own `core.ignorecase` (a global one applies to a
  fresh clone). A fresh clone, or one whose checkout was refused (empty work tree, HEAD already
  at the target), has no base: any pair is refused, and the clone stays with an empty work tree.
- Aborts never refuse a case pair (#511): a pick outside Browsitory (or one before #522) can
  bring one in that no up-front check sees (libgit2's merge then records one name in the index
  and writes the other's file, so the pair is split between HEAD, the index and the disk).
  `check_out_known_tree`
  (rebase abort) and `abort_merge`'s reset collect `worktree_guard::case_pairs_for_abort` (target,
  HEAD, index, and the names on disk below the folders they name), leave every name of a pair
  out of the forced checkout (a path-limited checkout of the other paths) and put them back with
  `restore_case_pairs`: the target's blob written raw, or the file removed. A name only on disk
  is removed only when its content is a blob the repository holds, else it is the user's and
  stays. The index is then written from the target tree (rebase) or HEAD (`abort_merge`).
  `plan_operation_reset` compares a pair name's file with its own index entry instead of
  libgit2's diff, which under the fold reports the other name's file as a change
  (`WouldDiscard`). A name the index lost to the other spelling is compared with HEAD's blob
  and the blobs of its other spellings, so an edit to it is refused rather than overwritten
  (#543). A sequence abort's rewind (`pick::rewind_to`, a safe checkout of the
  original commit) failed after such a step had landed ("1 conflict prevents checkout": HEAD
  holds the other name, and the original name's file is on disk); with pairs it checks out the
  other paths safely, writes the pair with `restore_case_pairs` and the index from the original
  tree (as `git reset --merge`), and refuses (`RewindBlocked`) first when a pair name's file
  holds neither HEAD's nor the original's content (#522).
- "Stash all" cannot clear links in between libgit2's record and reset, so with a hazard it goes
  through the path-limited stash (batch 4c) with every changed path: a file link is stashed and
  then replaced, a folder link is refused (`BeyondSymlink`).
- All of Browsitory's own raw work-tree I/O goes through `worktree_guard` (#149):
  `write_beneath` / `remove_beneath` (conflict resolution, abort merge's removal of added
  files, discarding an untracked file), `read_beneath` + `write_beneath` for **Ignore**'s
  `.gitignore` append, `clear_hazards`, `open_beneath` (image preview), and for undo/redo and the
  path-limited stash `read_beneath` (snapshots and checks; never below a symlinked folder, never
  a FIFO), `replace_beneath` (restore writes, each file replaced whole; a symlinked folder on
  the way is removed and recreated, never written through) and `remove_and_prune_beneath`
  (deletions and the folders they empty). `undo.rs` keeps only its mode logic.
- Those functions walk the path one component at a time and hold every folder on the way, so a
  folder swapped for a link at any moment can't redirect them. Unix
  (`worktree_guard/beneath_unix.rs`): `openat` with `O_NOFOLLOW | O_DIRECTORY` from the previous
  folder's descriptor, and the leaf acted on through its parent's descriptor (`unlinkat`,
  `openat(O_NOFOLLOW | O_NONBLOCK)` + `fstat`, `symlinkat`, `readlinkat`, `fchmod`). A write
  never truncates a FIFO or device; an existing file keeps its mode. Windows
  (`worktree_guard/beneath_windows.rs`): the work tree root is opened by path; every component
  below it and every leaf is opened (or created) by its single name relative to the held folder
  above it (`NtCreateFile` with `RootDirectory`, `nt_open`, #163, #193), *as itself*
  (`FILE_OPEN_REPARSE_POINT`), and folders are held without `FILE_SHARE_DELETE`, which pins
  them against rename and delete until the act is done; the handle's attributes and reparse tag
  (`GetFileInformationByHandleEx`) decide. A name surrogate (symbolic link, junction, WSL link)
  is refused, or removed itself where the caller clears links, and never contacted (a junction
  to a UNC share included); a link's target is read from its own handle
  (`FSCTL_GET_REPARSE_POINT`, as `read_link` would give it). Another reparse point
  (OneDrive/Cloud Files placeholder) is walked through as a folder, or as a file read and
  written through a second, normal handle (so the file system filter sees it), opened by its
  file ID (`FILE_OPEN_BY_FILE_ID`, so a link swapped in under the name isn't followed; by name
  only where the file system has no opens by ID: FAT/exFAT, which have no links, and SMB
  shares) and accepted only with the same file ID. Known limit (#228): that by-name open of a
  file reopened through the filter follows a symbolic link swapped in under the name
  meanwhile; the file ID check refuses the handle, so nothing is read or written through it,
  but the link's target, possibly remote (local-to-remote links are allowed by default), has
  been opened. Leaves are opened for reading with no more
  access than attributes, so a file whose ACL denies writing still reads; acts that may delete
  ask for `DELETE` and, where the ACL allows it, `FILE_WRITE_ATTRIBUTES`. A write classifies
  the leaf for reading and probes it for writing, but its rename replaces the old file, which
  needs `DELETE` on it (or `FILE_DELETE_CHILD` on the folder): a file whose ACL lets the user
  write but not delete it is no longer written (#239, see below). A reopen by ID must also still sit in the held parent (it may
  have been renamed out meanwhile). An *empty* held folder can still be turned into a junction
  in place; on a local NTFS/ReFS volume a relative open below it then fails with
  `ERROR_CANT_RESOLVE_FILENAME`, reported as "a folder of the working tree changed", so
  nothing is opened, created or contacted in the junction's target. On an SMB share the
  redirector resolves a relative name by path on the server, so every component and leaf must
  also sit in the held parent (`GetFinalPathNameByHandleW` of both), and a new file is deleted
  again through its handle if misplaced. A file with hard links has one final path, which may
  be any of its names (and is, after a reopen by ID): one in another folder then looked moved,
  so writing or reading such a tracked file failed with "a folder of the working tree changed"
  (#260). When the final path is elsewhere and the file has more than one name
  (`GetFileInformationByHandle`), its names are listed (`NtQueryInformationFile`,
  `FileHardLinkInformation`, parsed by `reparse::hard_links`), and one of them must be the leaf
  (ignoring case) in the held parent, the folder compared by its file index on the same volume
  (`name_in_parent`); a write then also takes the name's spelling from that entry. That still
  proves the handle is the file named so in the held folder; a folder never has hard links, so
  folders keep the final-path check alone, and where the names can't be listed (FAT/exFAT,
  which have no hard links, many SMB shares) the leaf is refused as before. A write's rename is resolved by path on the server
  too, so afterwards the file's final path is compared with the work tree root's: only when it
  positively lies outside the work tree is the file deleted through its handle and the write
  reported as "a folder of the working tree changed". By then the name it landed on outside
  has already been replaced, and that deletion removes it: the outside file is lost, as with
  any write the server redirected. When a path can't be read, or the file is inside the work
  tree (a sync tool may have moved it on at once), it is kept and the write succeeds, so the
  user's content is never deleted on a doubt (`settle_after_rename`). There the race is only
  narrowed. Leaves are deleted
  through their own handle (`FileDispositionInfoEx` with POSIX semantics, so the name is gone
  once our handle closes even while a scanner or indexer keeps the file open, #168, and with
  `IGNORE_READONLY_ATTRIBUTE`, so a read-only file is deleted as by std's `remove_file` and
  git, #194). Windows 10 1607–1803 don't know that flag (`ERROR_INVALID_PARAMETER`), so there
  POSIX semantics alone are tried, which refuse a read-only file with `ERROR_ACCESS_DENIED`.
  On access denied, and where the file system has no POSIX deletes (FAT/exFAT, some shares),
  it falls back to `FileDispositionInfo`, as std's `remove_dir_all` does; when that is denied
  on a read-only file, the attribute is cleared through the same handle (`FileBasicInfo`,
  settable attributes only) and the delete tried again, and the attribute is restored if it
  still fails (not possible when the ACL denies `FILE_WRITE_ATTRIBUTES`). Tests turn a held
  folder into a junction in place (`FSCTL_SET_REPARSE_POINT`) during a write, a read and a
  folder creation (#164, #193), and use a work tree through the admin share
  `\\localhost\C$\…` (SMB). On CI the windows-latest job also mounts FAT32, exFAT and ReFS
  VHDs (`scripts/ci-windows-test-volumes.ps1`, #228) for the by-name and classic fallbacks
  and ReFS's attribute bits. Hand-declared `kernel32` and `ntdll` imports, no new dependency. A
  `Step` seam in both walkers makes the races deterministic in tests; on Windows it also marks
  the moment between classifying a leaf and reopening it (`Step::Classified`, #228).
- `write_beneath` replaces the file whole and never truncates it first (#239). It writes a new
  temporary file `.{name}.browsitory-{pid}-{n}.tmp` (at most 64 bytes or UTF-16 units of the
  name) in the held parent, flushes it (`sync_all`) and renames it over the name in that same
  held folder; on any failure the temporary file is removed and the old file stays as it was.
  Unix: `fstatat` without following decides first: a folder, FIFO, socket or device is an
  error and is never opened; a regular file must open `O_WRONLY | O_NOFOLLOW | O_NONBLOCK`
  (no create, no truncate; the #209 read-only check runs on `EACCES`), and its mode
  (`& 0o7777`) is copied to the temporary file with `fchmod`. The temporary file is created
  `O_CREAT | O_EXCL | O_NOFOLLOW` (another name on `EEXIST`), then `renameat(parent, tmp,
  parent, name)` and a best-effort `fsync` of the parent. On a case-insensitive volume the
  name is the existing entry's own spelling (a `readdir` of the held parent: the exact name,
  else the single entry equal ignoring case, `fold_name`). Windows: the leaf is classified as
  before; an existing file must reopen for reading and writing by its file ID (read-only →
  #209), its settable attributes (`FileBasicInfo`; ReFS's no-scrub-data among them, #228,
  while an integrity stream comes from the folder) are copied to the temporary file, and its
  on-disk name comes from `GetFinalPathNameByHandleW` when that equals the leaf ignoring case
  (else the leaf as given: a short 8.3 name, or another name of a hardlinked file in the same
  folder), or for a hardlinked file whose final path is in another folder from its name entry
  in the held parent (#260, see above). The
  temporary file is created with
  `nt_open(FILE_CREATE)` in the held parent (checked with `in_parent`) and renamed through its
  own handle with `NtSetInformationFile(FileRenameInformationEx, REPLACE_IF_EXISTS |
  POSIX_SEMANTICS)` whose `RootDirectory` is the held parent, so the new name is resolved
  against that handle, never a path; POSIX semantics replace a file a scanner or the indexer
  keeps open with delete sharing. Where the class or flag is refused (`ERROR_INVALID_PARAMETER`,
  `ERROR_NOT_SUPPORTED`, `ERROR_INVALID_FUNCTION`: older Windows, FAT, some shares) the
  classic `FileRenameInformation` with `ReplaceIfExists` follows. A file another program holds
  open without sharing delete (some editors) can't be replaced: a sharing violation, or access
  denied while an open of it for deleting is refused as a sharing violation, becomes
  `worktree_guard::FileInUse` (`ResourceBusy`, tested with `is_in_use`), after three tries
  100 ms apart (a backup or sync tool that held it for a moment), as is a sharing violation
  of the probe for writing. Nothing is changed, and the temporary file is deleted through its
  handle. Conflict resolution and **Ignore** report it as `MergeError::FileInUse` /
  `StageError::FileInUse`: "'f.txt' is open in another program. Close it, then try again."
  What a replace doesn't keep: ACLs, extended attributes, alternate data streams, Windows
  encryption (EFS) and compression of the file itself (the new file takes the folder's), the
  owner (Unix: a group-writable file owned by someone else becomes the user's, as with git's
  checkout), and hardlinks (the other names keep the old content). Writing now also needs
  permission to create files in the folder, and on Windows permission to delete the old file
  (`DELETE` on it or `FILE_DELETE_CHILD` on the folder); without it the system's access
  denied is reported. A crash between creating and renaming the temporary file leaves
  it behind as an untracked file.
- libgit2's own checkouts hit the same held file on Windows and report it only as an OS error
  (#268, #303). On windows-latest it reads, for a file the checkout writes over and for one it
  deletes alike: "could not remove 'C:/Users/runneradmin/AppData/Local/Temp/.tmpJhLclX/z.txt':
  The process cannot access the file because it is being used by another process." The
  reason is in the system's language, and libgit2 words other failures differently (`failed
  remove - '<p>' is locked`, `could not find '<p>' to remove`, ...). So `worktree_guard` reads
  no wording: every `'` after an opening `'<work tree>/` (with or without a `\\?\` prefix) ends
  a candidate path below the work tree (no `..`, `.`, empty part or `:`), and the longest
  candidate the probe finds held is the file. The probe goes through the walker: it opens the file for
  deleting, sharing everything, and closes it at once; a sharing violation means another
  program holds it. Every other platform, and anything else, keeps libgit2's error. Checkouts
  of a path list (`held_open_after_checkout`: undo/redo from the index, discard, taking a
  whole side of a conflict) report the walker's `FileInUse` message; they also check each
  listed path when the message quotes none. Whole-tree checkouts (`held_open`, a `map_err`
  for any error type with `From<HeldOpen>`) report `HeldOpen { path, during }`, whose message
  says the files before it may already be written and how to finish: "'f.txt' is open in
  another program. Some files were already switched. Close it, then try again to finish." It
  covers branch switch and commit checkout, hard reset, merge fast-forward, rebase abort
  ("… put back. Close it, then abort again to finish."), clone ("Close it, then try again.":
  the clone's folder is removed, kind `FileInUse`) and submodule update. Each of these
  finishes when tried again: a forced checkout rewrites everything, and a safe one against a
  tree accepts a file already at its target.
- Operations whose retry would refuse or skip the files a stopped checkout already wrote roll
  them back instead (#321, `partial_checkout`), on every platform, when a checkout stops
  before it touched a file (Windows held file, read-only file or folder) or while it wrote one
  (a full disk, an I/O error; #329). libgit2 writes the index on disk only once a checkout has
  finished; until then only its in-memory copy holds the entries of the files written.
  `Written::record` registers two libgit2 callbacks on the checkout:
  - progress: each path the checkout wrote or removed, reported once done, so never the file
    it stopped at;
  - notify (`UPDATED`, called while libgit2 plans the checkout, before it writes anything):
    each path it means to write, with its `symlink_metadata` (size, mtime, kind) and how many
    of its folders exist. libgit2 opens a file with `O_TRUNC`, so a write that fails part-way
    leaves it truncated; a planned path that was never reported done but no longer matches
    its metadata is the file it stopped while writing, and is rolled back with the rest. A
    planned path it never reached (on Windows the held file itself) is left alone.

  The same two callbacks give a planned file with other hard links a name of its own before
  libgit2 writes anything (#420, see "Hardlinks" below); `Written::record` installs them
  through `hardlink::install`, so the two uses share one notify and one progress callback.
  Such a file is copied in the progress callback's "0 of n" baseline, after the notify calls
  recorded its metadata, so its planned entry is taken again right after the copy
  (`Written::restamp`): the copy's new mtime is not a write of the checkout's, and a file the
  checkout never reached is still left alone.

  Callers that check out a merge result with conflicts (cherry-pick, revert, rebase steps) also
  call `Written::expect_conflicts` with that index before the checkout: it lists, beside each
  conflict path, the entries named `<name>~*` and `<name>.lock`. libgit2 writes conflicts
  last; it writes a side of a file/folder or rename conflict as `<name>~<label>`
  (`f.txt~HEAD`, never over an existing entry) and reports only the conflict's path, and when
  writing a conflict's merged content fails it leaves its temporary `<name>.lock`, which would
  make the retry fail. Such an entry that is new after the stop is removed too. (A Windows
  held file or a read-only folder stops a checkout earlier: libgit2 removes every conflicted
  file before writing anything.)
  - Cherry-pick and revert (each step of a sequence too), rebase start (onto's checkout,
    before HEAD is detached) and each rebase step (#329), pull fast-forward, and stash apply
    and pop (both of the stash's checkouts, untracked files first): `roll_back` re-reads the
    index from disk and puts each written path back as it has it. A path the index has is
    checked out from it (forced, just those paths, after `prepare_forced_checkout` removed
    links in the way, so filters apply and nothing is written through a link); a path it lacks
    (a file the checkout created, a conflict's side file) is removed with
    `remove_and_prune_beneath_keeping`, unless the index has files below it. Pruning stops at
    the folders that were there before the checkout, so an empty folder the user had stays
    (#329). Every path is tried even after one fails (tracked files first, then created ones,
    then tracked ones again if a created one was in the way); the first error is reported.
    These are safe checkouts from that index (each refuses a staged change first), which write
    over a tracked file only when it matches the index, so no uncommitted change to a tracked
    file is lost, and unrelated edits stay. An ignored file in the way of a file the checkout
    creates is written over by libgit2 (git also treats ignored files as expendable), so the
    rollback removes it rather than bringing it back, by design; an ignored file at a path the
    checkout hadn't reached yet stays as it was. The message is #302's plain one,
    `HeldDuring::RolledBack`: "'f.txt' is open in another program. Close it, then try
    again." Other errors (read-only, full disk) keep libgit2's message. A pop keeps the stash.
  - A rebase step (`advance`, at start or on Continue) whose pick's checkout stops is rolled
    back like a cherry-pick, and its `CHERRY_PICK_HEAD`/`MERGE_MSG` removed: HEAD stays at the
    last step that landed (`expected_head`), the stop is `RebaseStop::Error`, and Continue
    applies the step again. During `start_rebase` the rollback to the branch
    (`check_out_original_branch`) then starts from that clean tree; a held (or read-only) file
    the step stopped at is the same there as on the branch (the checkout of `onto`, or an
    earlier step, would have stopped at it first), so that checkout doesn't write it again.
  - Merge abort (also the cherry-pick and revert aborts, and a rebase abort that undoes its
    paused step) runs its forced checkout of HEAD's touched paths *before* it resets the
    index, so a stop leaves the index with what is still to abort. `roll_forward` then
    finishes the paths reached (the file it stopped while writing, and the files the abort
    removed itself, too): their work-tree files
    are checked out from HEAD again without touching the index (libgit2's forced checkout of a
    tree drops every conflict of the index, also outside its path list), then each one's
    index entry is set to HEAD's, conflicts included. `MERGE_HEAD` and the other state files
    stay, and aborting again finishes: `HeldDuring::Abort`, "… Some files were already put
    back. Close it, then abort again to finish.", or the plain message when nothing was put
    back yet. A file the operation added that can't be removed (Windows: held open) doesn't
    stop the rest of the abort; it is named the same way and stays for the next abort.
  - Rebase abort back to the branch (`check_out_original_branch`, a forced checkout of the whole
    tree) needs no rollback: aborting again rewrites everything. `Written` only decides the
    message: "… Some files were already put back. …" (`HeldDuring::RebaseAbort`) once the
    checkout wrote something, the plain one before.
  - When a rollback itself fails, libgit2's error is reported unchanged.
- **Staged changes at paths a checkout changes** (#1548; `git_core::staged_changes`). libgit2's
  safe checkout compares only the work-tree file, with HEAD's and the target's blob: a change
  that is only staged, or a staged deletion, was gone without a word. `StagedChanges::over`
  judges the index entry of each path where HEAD and the target differ by git's rules
  (`twoway_merge`): HEAD's version leaves the file to libgit2, the target's version is kept with
  its file whatever that holds, anything else refuses. A staged deletion of a file the target
  deletes too refuses while the file is there untracked, and keeps an ignored one ("Stop
  tracking"). `BeforeCheckout::of` asks it first, so the switch, detached checkout (bisect),
  fast-forward merge and pull, the unborn branch and a sequence abort's rewind all refuse before
  anything is written, with the error they give for an edited file (`LocalChanges`,
  `DirtyWorktree`, else libgit2's `Checkout`/`Conflict` with the file named); a submodule update
  asks it too. For the kept paths `BeforeCheckout::check_out` checks out the target's tree with
  HEAD's entries at those paths, which libgit2 then sees no change at. Names compare exactly, not
  as an index that ignores case looks them up, so a staged case-only rename keeps its file. A
  rebase, merge, cherry-pick, revert and stash apply already refuse staged changes. Stash and
  switch leaves the stash in the list when a change is only in its staged part and doesn't fit
  the new branch (`stash::has_change_only_staged`): applying it unstaged would drop it.
  `tests/staged_change_checkout.rs` compares every state of a path with the git CLI.
- **A file and a folder of one name in a checkout** (#1551; `Swaps` in
  `git_core::staged_changes`, part of `StagedChanges::over`, so with the same callers). HEAD, the
  target, the index and the work tree can each have a file `p` or files in `p/`, and libgit2's
  safe checkout goes wrong at several of these. The rules, all judged before anything is written:
  - Index: an entry that isn't HEAD's in a folder the target has a file for, or that is a file
    where the target has files in a folder, refuses. An index can't have both, and git drops the
    entry or leaves both. A staged folder in place of a file the target only deletes comes along
    (git drops it).
  - A folder on disk in place of HEAD's file, with a folder in the target: libgit2 removes it
    with everything in it, untracked files too, and writes the target's files. Allowed only when
    each file in it has the target's content; when all of the target's are there and staged,
    they are kept and nothing is written.
  - A folder on disk where the target has a file: any file in it that isn't HEAD's refuses,
    ignored ones too. libgit2 deletes HEAD's files and then stops with an error.
  - A file on disk in place of a folder the target changes something in refuses, and so does a
    folder with files in place of a file the target deletes (its index entry would stay).
  - Nothing on disk at `p` (the user deleted it, staged or not): libgit2 leaves the target's file
    out and its deletion staged when HEAD has a folder there, and fails when the target has one.
    `StagedChanges::make_room` makes an empty folder there first, over which it does as git; it
    also removes empty folders where a file is written. `Room` puts both back when the checkout
    fails, `BeforeCheckout` when the ref update does.
  - A submodule the target has a folder for: libgit2 removes its work tree. Allowed while it has
    no changed, untracked or ignored file and neither its repository nor one of its own
    submodules' is in it.

  A submodule update lets libgit2 check out the target's own tree, so it also refuses ignored
  files beside a kept folder (`refuse_replacing`). `partial_checkout::roll_back` removes a file
  written in place of a folder before that folder's files come back.
  `tests/file_folder_checkout.rs` runs every combination of `p`, `p/x` and `p/y` in HEAD, target,
  index and work tree, with and without `core.ignorecase` and ignored files, next to the git CLI.
- **A submodule only one side of a checkout has** (#1557; `git_core::kept_submodules`). git
  takes a submodule the target lacks out of the index and removes its folder only when it is
  empty; one the target adds takes over whatever folder is there. libgit2 deletes the folder with
  the repository and ignored files in it when the submodule is clean, refuses otherwise, and
  refuses to add one over a folder. A forced checkout deletes the folder whatever it holds, and
  replaces it when it adds one; the checkouts that let conflicts pass (cherry-pick, revert,
  rebase step) keep a changed submodule in the index, and so in the commit. `Submodules` holds
  the paths libgit2 is kept from, and `finish` sets their index entries and removes empty folders
  (or makes one, where the target has a submodule and nothing is there):
  - `BeforeCheckout` (switch, detached checkout, bisect, fast-forward, unborn branch, sequence
    abort, and the first checkout of a rebase and of `pull --rebase`) checks out the target's
    tree with HEAD's state at these paths. When HEAD can't be moved, the index file goes back and
    an empty folder that went is made again.
  - `MergeCheckout`, for a merge, squash, cherry-pick, revert and rebase step, limits libgit2's
    checkout to every other path (literal pathspecs), as it can't be given another tree. A folder
    that isn't there is made before it, as libgit2 takes that for a local deletion.
  - `around_forced`, for the hard reset and the aborts of a rebase and a merge, leaves out every
    submodule of HEAD, the index and the target, changed or not.
  - A submodule update does the same for the submodule's own submodules.

  Where the result of a merge has a file or a folder in a submodule's place, `MergeCheckout::of`
  refuses unless the folder is empty, or a folder comes and nothing is lost, as above.
  `submodule.recurse` makes no difference: git then removes the submodule's files and puts them
  back later; here the folder stays. `tests/submodule_folder_kept.rs` runs every operation there
  and back over nine states of the submodule, its repository in the folder and in
  `.git/modules`, next to the git CLI.
- **Merges where a folder becomes a file** (#1556). libgit2 deletes HEAD's files in the folder and
  then can't write the file while anything else is in there ("Is a directory"); a merge was left
  half-written. `MergeCheckout::of` refuses, naming the files, while the folder holds a file HEAD
  doesn't have (ignored ones too, as for a switch), and removes empty folders before the
  checkout, as git does. `tests/empty_folder_merge.rs`.
- **A checkout whose ref update then fails** (#1544; `git_core::before_checkout`). A switch,
  a detached checkout (bisect uses both), the fast-forward of a merge or pull (into an unborn
  branch too) and the rewind of an aborted cherry-pick/revert sequence check the target out
  first and move HEAD or the branch after it. git leaves the target's files behind when that
  last step fails; Browsitory puts everything back:
  - `check_unlocked` takes and releases the ref's lock before the checkout, so the usual cause,
    another git process holding it, stops the operation with nothing written. The lock isn't
    held during the checkout: a crash would leave it behind. `reset_to`, `undo::restore` (every
    ref it changes) and a submodule update make the same check, and nothing more.
  - `BeforeCheckout` covers the rest (a lock taken during the checkout, a reflog that can't be
    written). It keeps the index file's bytes and finds, with a status limited to the paths
    that differ between HEAD and the target, those with a local change. The checkout is safe,
    but still goes over a file that holds the target's content (an unstaged edit equal to it)
    and over an ignored file, so these are copied to a scratch folder in `<gitdir>/browsitory/` once the checkout is planned and sure
    to run (`Written::before_first_write`): a refused one copies nothing. `put_back` writes the
    index file back, then `roll_back` checks the clean written paths out from it and removes the
    created ones, then the copies return. In a sparse checkout the marked paths the target
    changes count as changed locally, so their missing files stay missing.
  - When that fails too, the error is `FilesNotPutBack`: both reasons (its `source` is the ref's
    error, so a held lock is still recognized), and the scratch folder, which is then kept with
    the copies that aren't back (and the index file, if that couldn't be written).
    `stash_and_switch` whose stash no longer applies then says so (`BranchError::StashKept`).
- `replace_beneath` (undo/redo restores) goes through the same temporary file + rename (#251):
  both walkers share `swap_in` with `write_beneath` (Unix `swap_in_file` / `swap_in`: create,
  fill, `sync_all`, `renameat`, `unlinkat` of the temporary entry on any error, best-effort
  `fsync` of the folder; Windows `swap_in`: `create_temp`, fill, `sync_all`, the rename with the
  in-use retry and `on_wait`, `delete_by_handle` of the temporary file on error,
  `settle_after_rename`). A failed restore leaves the old file or link as it was. Unlike a
  write, a restore keeps nothing of the old file (D1-A): the mode comes from the restored entry
  (Unix: the umask's, exec bits set or cleared), Windows attributes are reset, and a read-only
  file is replaced (Windows: `FILE_RENAME_FLAG_IGNORE_READONLY_ATTRIBUTE` on the POSIX rename;
  where that flag is refused (1709–1803) the POSIX rename without it, and where POSIX renames
  are refused the classic one; such a rename that is denied clears the target's read-only
  attribute and tries once more, putting it back if that fails). Like the classic delete's
  (#194), that clear acts on the file, so a hardlinked file's other names lose the attribute
  too, and keep it lost once the rename replaced this name. It keeps the spelling of the name on
  disk. Unix: a link is made under a temporary name with `symlinkat` and renamed over the
  target; a FIFO, socket or device is replaced by the rename without being opened; an empty
  folder is removed first (`AT_REMOVEDIR`), a full one is an error. Windows: a link or an empty
  folder is deleted through its handle only once the new file is complete, just before the
  rename; the file is not probed for writing, so a file held without sharing delete (read-only
  or not) fails the rename and, after the retry, is `UndoError::FileInUse` ("'f.txt' is open in
  another program. Close it, then try again."). Atomic per file only: a restore of several
  files that fails part-way keeps the files already restored. Trying again finishes it:
  `WorktreeChange::verify` counts a path already at its target (content, mode and kind; absent
  when the target deletes it; or a folder when the target deletes the file there but has files
  below it, which `apply` then leaves) as unchanged, not as "changed since the operation", and
  `restore` accepts an index already equal to the target's (a stop in `checkout_from_index`,
  after the index was written). Every other path is still checked against the snapshot, so an
  edit made since the stop is still refused.
- `write_beneath` refuses an existing read-only file and leaves it as it is (#209): nothing is
  written and the read-only state is kept. Unix: an `EACCES` open of a regular file the user
  owns without owner write permission (`fstatat`, `st_uid == geteuid()`, no `S_IWUSR`). Windows:
  an access-denied reopen for writing of a file whose classifying handle has
  `FILE_ATTRIBUTE_READONLY`. Either way the error is `worktree_guard::read_only_error()`
  (`PermissionDenied` wrapping `ReadOnlyFile`, tested with `is_read_only`), which conflict
  resolution and **Ignore** report as `MergeError::ReadOnlyFile` / `StageError::ReadOnlyFile`
  ("'f.txt' is read-only. Make it writable, then try again."). `resolve_whole_file` writes
  through a forced libgit2 checkout, which would replace a read-only file, so it first asks
  `is_read_only_beneath` (the same rule through the walker, without opening the file: Unix
  `fstatat` in the held parent, so a 0o000 file counts; Windows the attributes of a no-access
  handle, so an online-only OneDrive file isn't downloaded) and refuses before anything
  is written. Any other denied write (an ACL, another owner) keeps the system's error. Deletes
  still clear the read-only attribute (#194), so the side that deleted the file still deletes
  it, and `replace_beneath` replaces a read-only file (undo/redo restores, like git) through
  its rename, see above.
- A folder link that HEAD itself tracks is not a hazard for a forced checkout: libgit2 replaces
  a tracked link with the target's folder (a typechange) by unlinking it, never following it,
  even when the user retargeted it; removing it first made `reset --hard` fail ("null OID").
- Safe (non-forced) checkouts refuse to *modify* a file below a link but still *create* new
  ones through it, also through a link nothing tracks. So every safe operation first calls
  `refuse_linked_folders` with what it brings in, refusing with `LinkedFolder` ("'d' is a
  symbolic link where the repository has a folder. Remove or rename it first.", one error type
  every operation's error enum wraps) while a symlink stands where HEAD, the index or the
  incoming side has a folder. Tree checkouts (switch, checkout commit, merge fast-forward, pull
  fast-forward, rebase start, sequence rewind) pass the target tree (`Incoming::Checkout`); a
  folder link HEAD tracks is skipped there (libgit2 replaces it, or reports a conflict when it
  was changed). Merge-like operations pass their merged result (`Incoming::Merge`): merge and
  squash `merge_commits`, cherry-pick/revert steps and rebase steps `cherrypick_commit` /
  `revert_commit`, stash apply/pop the stash's trees. Nothing is skipped there: libgit2 merges
  `d/new.txt` without a conflict and writes it through a folder link HEAD tracks. Merge,
  cherry-pick, revert and rebase steps pass `Incoming::MergeAsConflict` instead (#155): a folder
  link HEAD tracks, that the result keeps unchanged and that still points where HEAD's does on
  disk, is skipped, because files below it are a file/folder collision these operations write as
  git's directory/file conflict ("directory in the way of d from HEAD; moving it to d~HEAD"):
  `file_folder::check_out_as_conflicts` moves the link to `d~HEAD` (stage 2) and its safe
  checkout unlinks `d` before it creates the folder, or, when the link and the folder's entries
  sort next to each other, libgit2 records the conflict itself (`d` at stage 2, the link written
  as `d~HEAD`). A retargeted link is a local change that the picks' checkout (allowing
  conflicts) would keep and write through, so it is still refused. The guard
  examines each folder once across all sources and never stats files (100k-file repo: ~0.24 s).
  A leaf typechange is refused by libgit2 itself. `tests/symlink_write_through.rs` pins every
  operation × {file link, folder link, a new file below a tracked or an untracked folder link, a
  committed folder link}, refusals included, so a future switch to a forced checkout is caught.
- Submodule update refuses when the submodule path or a folder above it is a symlink (libgit2
  would clone through it); nested updates check each nested path the same way. So do Add
  submodule (before libgit2's add setup writes anything) and the recursive Sync and Initialize
  all (before they open, or have libgit2's sync write, a checked-out submodule's repository).
- **Add submodule (#1258)** (`submodule::add_submodule`) is `git submodule add [-b]` in
  libgit2 steps: `Repository::submodule` (add setup: `.gitmodules`, `submodule.<name>.url`,
  `.git/modules/<path>` and the folder's `.git` file), `Submodule::clone` with a dry-run
  checkout and the caller's credential provider, the requested branch as a local branch
  tracking `origin/<branch>`, `check_submodule_tree` on the commit (as a fresh submodule's
  update), a forced checkout of the fresh work tree, `submodule.<name>.branch` in
  `.gitmodules`, `submodule.<name>.active` (git writes it; libgit2 doesn't), then
  `add_finalize`. Refused before any write: what `validate_clone_url` refuses, a local URL git
  wouldn't clone (see the `file` transport below; a relative URL once libgit2 resolved it), a path that isn't plain names or holds `.git`, a
  path the index has an entry at, above or below, an existing non-empty folder (git would adopt
  a repository there), and a leftover `.git/modules/<path>`. A failure after the setup restores
  `.gitmodules` (its bytes), the config keys, the index entries, the folder (an empty one given
  stays) and removes `.git/modules/<path>` with the folders it emptied. It records no undo
  entry: the clone and config lie outside the snapshots. Sync, Initialize all and Update all
  (#1262) walk the submodules and collect failures by path (`SubmoduleError::Failures`, the
  first failure as its source, so its kind reaches the reply); Sync skips uninitialized ones as
  git does, a `file://` URL included.
- **The `file` transport for submodules** (`submodule_transport`, git 2.38.1's fix for
  CVE-2022-39253). A local path, a `file://` URL, or a relative URL resolved against a remote
  that is a path, is cloned (Add, Update of a fresh submodule, a clone's submodules, the
  recursive preflight's fetch) only when the user's config (`Config::open_default`, never the
  superproject's: git's clone reads none) sets `protocol.file.allow`, else `protocol.allow`, to
  `always`; and fetched into a checked-out submodule (`download_target_from_origin`) only when
  the submodule's own config does. git runs both with `GIT_PROTOCOL_FROM_USER=0`, so its default
  `user` refuses. A pull's update with `submodule.recurse` (`update_recorded`) fetches into a
  checked-out submodule as the user (`Requester::User`), as `git pull`'s
  `fetch --recurse-submodules` does: `user` allows it, `never` refuses. An update that finds the
  recorded commit in the submodule transfers nothing and checks nothing, as git. Init and Sync
  never transfer and check nothing. `SubmoduleError::FileTransportNotAllowed` says git's
  "transport 'file' not allowed". Tests: `tests/submodule_file_transport.rs` (each against the
  git CLI, with a user config of the test's own); every other test binary that clones submodules
  from local paths uses `hermetic_git!(allow_file_transport)`.
- **Submodule update modes (#1356).** libgit2's `git_submodule_update` has no update modes,
  so `submodule_update_mode` reads `submodule.<name>.update` (the superproject's config, else the
  work tree's `.gitmodules`) before anything is fetched: `none` returns at once (Update all, a
  clone's submodules and nested updates skip it, never cloning it); `!command` and unknown values
  are `SubmoduleError::UpdateCommand`/`UnknownUpdateMode`, never run (libgit2 can't load any
  submodule when `.gitmodules` holds a command, so that load error is replaced by the refusal
  naming the setting). `guarded_update` leaves a checked-out submodule whose HEAD is the target
  alone in every mode (git compares the two first); for `rebase`/`merge` it does only what comes
  down to a fast-forward (`step`: HEAD already holds the target, or is behind it; a rebase over
  merges or `merge.ff = false` would take more) through the same guards and a safe checkout,
  then moves the branch (or a detached HEAD); more is `UpdateNeedsBranchWork`. A fresh clone is
  checked out for `rebase`/`merge`, as git's `just_cloned`.
- **`submodule.recurse` (#1403).** libgit2's checkout never moves a submodule's work tree, so
  `submodule_recurse` does what git 2.56 does with the setting. `switch_branch`,
  `checkout_commit` and `reset_to(Hard)` take a `Recursion::plan` before they write (the
  gitlinks a tree diff from HEAD to the target changes, of initialized, checked-out
  submodules); the switch and the checkout then refuse with `SubmoduleChanges` when such a
  submodule (or a nested one it would move) has staged changes, or changed or untracked files
  where its HEAD and target trees differ (git's dry run), before anything is written. After the
  superproject's checkout, `check_out` runs `submodule::check_out_recorded` (Update's guards with
  the mode forced to `checkout`: git's recursive checkout and `--checkout` ignore
  `submodule.<name>.update`) for each, then recurses with the submodule's own old and new
  trees; failures are collected by path into `SubmodulesNotUpdated` (the operation itself is
  done). `pull_after_fetch` runs `update_after_pull` (every initialized submodule, recursively)
  after `UpToDate` and `FastForwarded`, as `git pull` runs `git submodule update --recursive
  --checkout`, or with `rebase` (a pull that rebases) Update's `rebase` mode (a fast-forward of
  the submodule's branch or detached HEAD, else `UpdateNeedsBranchWork`), as `--rebase` (#1411).
  `start_merge` doesn't: `git merge` ignores `submodule.recurse`. After `Diverged` (#1411):
  `start_pull_rebase` and `rebase_merges` run `update_after_pull(rebase)` when they finish in one
  go (a rebase continued after a conflict doesn't, as `git rebase --continue` doesn't), and
  refuse first with `SubmoduleCommitsToRebase` when HEAD's commits since the upstream and its
  fork point add or change a gitlink (git's `submodule_touches_in_range`; a merge counts a
  gitlink differing from every parent), as `pull_fetched` does for a branch ahead. "Pull →
  Merge" (`MergeOptions::pull`): repo-service runs `merge::update_submodules_after_pull` after
  the post-merge of a fast-forward, and remembers the pull on its `CleanMerge`, so the commit
  concluding it does so after `post-merge`; a failure is that commit's error, the commit
  stands. A conflicted pull merge isn't a `CleanMerge`, so its commit moves nothing, as git. A
  hard reset keeps a submodule's local changes (the safe checkout) where git's forced one drops
  them.
  A command as `update` in `.gitmodules` makes git die in `status`, `submodule status` and
  `submodule update` alike (#1374), which `list_submodules` and every Update match.
- **`push.recurseSubmodules` (#1442).** `push_submodules` follows git 2.56's `transport_push`.
  `push_current_branch`, `force_push_current_branch` and `push_branch` read the setting before
  connecting (`mode`: the later of `push.recurseSubmodules` and `submodule.recurse` in config
  order decides, as git's single variable does; a bad value is refused) and pass a `Recursion`
  with the branch pushes they resolved (`BranchPush`: local branch, destination ref) in the
  `PushRequest`. `negotiate` runs it after `pre-push` and before anything is sent, with the
  negotiation's new ids as the tips: `unpushed` walks them minus `refs/remotes/<remote>/*`,
  takes the gitlinks each commit changes against every parent (combined-diff style, none for a
  root commit) and keeps the submodules that are checked out, have the commits reachable from
  a ref, have remote-tracking refs, and lack the commits on all of them (git's
  `submodule_needs_pushing`). `check` refuses (`SubmodulePushError::Unpushed`); `on-demand` and
  `only` check every submodule for the remote and branches first (`push-check`), then push the
  same `BranchPush`es in each (`remote::push_into_submodule`, never forced, its `pre-push` run,
  its own setting with `only` read as `on-demand`) with the superproject's reporter and
  provider, switched to the submodule remote's auth profile (`CredentialProvider::swap_profile`),
  then check again. A failure aborts the superproject's negotiation (`PushState::
  submodule_failure`); `only` aborts it as a success (`superproject_left`) and sets no upstream.
  The nested push calls the reporter's `connected`/`writing` again, so the worker's phase goes
  back to `Transferring` while it connects; abandoning then is still safe, since the
  superproject's negotiation fails once `writing` answers `false`. The worker refuses the same
  cases before starting the transfer (`push_submodules::refusal`, from the remote-tracking refs)
  so the message reaches the UI; `pre-push` doesn't run then, where git runs it before refusing.
  Submodules are found by their path in each commit rather than by name through that commit's
  `.gitmodules`, which differs from git only for a submodule moved since.
- **Automatic maintenance (#1438).** libgit2 has no gc, so `git_core::maintenance` builds git's
  own `git maintenance run --auto --quiet` (without `--detach`, unknown before git 2.47), and
  only when `maintenance.auto` isn't false (an unreadable value runs nothing) and git is on
  `PATH`. The worker (`worker::maintenance`) starts it after the commands git 2.56 runs it after
  (commit and amend, fetch of any kind including a pull's and the background one, a merge that
  fast-forwards, applying patches as commits; not a cherry-pick, revert, rebase, stash or reset),
  when the operation log says the command succeeded (a pull stopped at diverged branches
  counts), once the reply went out, on a thread that waits for the child. Thresholds
  (`gc.auto`, `gc.autoPackLimit`, `maintenance.strategy`) are git's to apply. Without git
  nothing repacks and stderr says so once. In unit tests it runs only where the repository sets
  `maintenance.auto=true`.
- **Submodule credentials (#1287).** Every fetch of a submodule update (a fresh clone, a
  checked-out submodule's fetch of its target from `origin`, the recursive preflight's fetch from
  the configured URL, nested ones) asks the caller's provider through
  `update_submodule_with_credentials` / `update_all_submodules_with_credentials`; the plain
  `update_submodule` / `update_all_submodules` leave libgit2 without a callback. A clone's
  submodules use the clone's provider. `add_submodule` takes a `credentials_for` callback, called
  once with the URL the clone fetches from (a relative one resolved), so the caller can scope a
  typed token to it. The provider's marker errors (`MISSING_CREDENTIAL_ERROR`,
  `SSH_AGENT_FAILURE_ERROR`, `CREDENTIAL_STORE_FAILURE_ERROR`) become
  `SubmoduleError::MissingCredential`, `SshAgentFailure` and `CredentialStoreFailure` (its
  `From<git2::Error>`); the first two map to `ErrorKind::MissingCredential` and
  `CredentialStoreFailure` in the reply. The worker's `SubmoduleCredentials` (repo-service)
  authenticates like the remotes on the same host: an https URL gets the token saved for its
  scheme, host and port under the user name of a remote there with an HTTPS token profile (each
  checked-out submodule's `origin` first, then the superproject's remotes); anything else is
  `RemoteCredentialProvider` without a profile (the SSH agent for SSH). Add submodule with a
  typed token offers it as Clone does (`OneShotHttps`: once, to the resolved URL's origin);
  once added, the submodule's `origin` gets the HTTPS profile and the token is saved under the
  URL without user information, and the reply says whether saving failed.
- **Relative URLs against a backslash remote (#1290).** libgit2's
  `git_submodule_resolve_url` normalizes the relative URL's backslashes but not the remote's,
  then joins with `/` only: against `C:\Users\…\upstream`, `../child` came out as a URL whose
  `C:` read as an scp-like host ("failed to resolve address for C"). When the remote a relative
  URL resolves against (HEAD's branch's remote, else `origin`, as libgit2 picks it) is a local
  Windows path written with backslashes (a drive or a UNC path),
  `resolve_against_backslash_path` resolves the URL first (`/`-separated, `..` never past the
  drive or `//server/share`): libgit2's add setup gets the resolved URL, and `.gitmodules` the
  relative one, as git keeps it. Every other remote is left to libgit2. Initialize and Sync
  (#1304) let libgit2 write as before, then overwrite what it wrote with the same resolution:
  Initialize only when the config had no URL before (git's init keeps one), Sync into
  `submodule.<name>.url` and the checked-out submodule's remote (that of its HEAD's branch,
  else `origin`, as libgit2 picks it).
- `stage_file`, `stage_hunk` and `stage_lines` (and the discard variants) refuse a path below a
  symlinked folder like git ("'d/f' is beyond a symbolic link."): the index→workdir diff would
  read through the link. Staging the link itself replaces the folder's index entries (`git add
  -A`), after which such a path has nothing left to stage and `stage_file` returns `Ok` — so
  "Stage all", which stages each unstaged path in status order (`d` before `d/f`), stages the
  typechange.
- The forced-checkout path filter follows `core.ignorecase` like libgit2's pathspecs.
- Case-insensitive file systems (#156): a tree holding a link (or submodule) `D` and a folder
  `d/…` names one file twice on APFS/NTFS. libgit2 1.9 writes links after all other files in a
  checkout and, under `core.ignorecase`, removes what is in the way, so it silently drops `d/x`
  rather than write through `D` (spec `2026-10-28-security-followups-design.md` §1.1–1.3 has the
  macOS/Windows probe). `worktree_guard::find_case_collision` refuses such a source anyway: a
  pure pass over the index entries that folds names (NFD-normalized, as APFS/HFS+ compare
  names, so `é` as one or two code points is one name; without the HFS+ ignorable code points;
  each character lower-, upper- then lowercased, so `ẞ`, `ß` and `ss` meet; NFD again, so the
  fold is a fixed point for every scalar value, #166; NTFS doesn't normalize, so there it only
  refuses more) and compares folded
  link/gitlink paths with folded strict-prefix folders (and a link with a gitlink), both orders
  and exact duplicates, over all of an operation's incoming sources together; a file next to a
  folder is fine. It applies when `try_folds_case` (`core.ignorecase`, or always on
  macOS/Windows builds). A config it can't read, or a `core.ignorecase` that isn't a boolean,
  stops the operation with `CaseConfigUnreadable` ("Can't read core.ignorecase from the Git
  config: …"), not "case doesn't fold" (#225). `prepare_forced_checkout` reads the value
  strictly on every OS, before it removes any link, for every forced checkout, cleanups
  included (Abort, Reset hard, discards, undo): libgit2's checkout counts an invalid value as
  false, but its attribute and ignore parsing refuses it, so going on could remove the links
  and then stop half-way with HEAD unchanged. The user fixes the setting instead. Stash save,
  apply and pop read it strictly on every OS too, first, before any check or write (#369):
  stash save's forced reset removes the links it stashed without `prepare_forced_checkout`,
  and its path-limited route writes the stash commit and `refs/stash` before the reset, so a
  later refusal would leave a stash written and the worktree half reset. Drop only edits the
  stash list and doesn't read it. Worktree add also applies it when the destination folds case (#162): a worktree
  shares the main repository's config, whose `core.ignorecase` libgit2 probed where the main
  repository lives, so `worktree_guard::dir_folds_case` creates a hidden
  `.browsitory-case-probe-*` temp file in the nearest existing folder of the destination, looks
  it up with its ASCII case flipped and removes it (a failed probe leaves the config to
  decide). Only collisions an operation *brings in* are refused: `known_collisions` (every
  collision of HEAD's tree, plus `also_known`'s) are exempt with the identical `(link, folder)`
  spelling and an identical link entry, the same blob id and mode in every incoming source
  (#167; D9-A tightened toward D9-B: a retargeted link is a new link), so with HEAD holding `D` + `d/x` unrelated merges,
  cherry-picks, reverts, stash applies, pulls, rebases and a switch to a branch with the same pair
  work, while a second collision or a differently spelled one is still refused. Rebase Abort and
  its start rollback (`check_out_original_branch`) and a sequence's rewind pass the tree they
  return to as `also_known` (`*_known` variants, #161): it is a tree the user already had. The
  exemption is safe because the on-disk scan runs first and doesn't depend on it: on a
  case-insensitive file system `lstat("d")` answers with the link `D`, and the `tracked_as_link`
  skip compares exact case, so a write below `d/` through an on-disk `D` is refused
  (`LinkedFolder`) or the link cleared first (forced checkouts). `tests/case_insensitive_links.rs`
  has rows for operations on a HEAD that holds the pair.
  `refuse_linked_folders` checks each incoming source after its link scan, `prepare_forced_checkout` its target
  (path-limited), undo its target work tree before its raw writes, `worktree::create_worktree`
  the branch's tree before anything is created, clone the fresh HEAD tree (cloned with no
  checkout, then checked, then checked out forced with the same progress and cancel; a
  collision fails the clone and cleans up), and submodule update the target commit's tree (an
  initialized submodule before libgit2 updates it; a fresh one cloned without checkout, then
  checked, then checked out). `tests/case_insensitive_links.rs` re-runs every operation on a
  case-insensitive file system in CI (self-skipping elsewhere) and asserts nothing outside the
  repository changes; its raw libgit2 rows are a canary for a libgit2 upgrade.
- **Worktree add creates missing parents and rolls back (#200).** libgit2's `git_worktree_add`
  creates only the last folder of the destination, so `create_worktree` first creates the
  missing parent folders, top-down, as `git worktree add` does. A folder it can't create (a file
  in the way, no permission) is `WorktreeError::CreateFolder`, naming that folder. When a later
  step fails, the call removes what it created: the parent folders (deepest first, only while
  empty), the destination (only while empty), `<commondir>/worktrees/<name>` when it didn't exist
  before (libgit2 creates it before the destination and leaves it behind on failure, which
  blocked a retry with the same name), and the branch when this call created it.
- **A worktree add that fails after `gitdir` is rolled back too (#245).** libgit2 writes `.git`,
  `commondir` and `gitdir`, then HEAD, then checks out, and cleans up nothing when a later step
  fails (a full disk, a name the file system refuses such as `aux` or `a.` on Windows, a path
  that's too long). The entry is ours when this call created it and its `gitdir` is missing or
  names `<destination>/.git` (canonicalized); an entry naming another folder is left alone. For
  ours, in this order: when the destination's `.git` file points at our entry (libgit2 writes it
  only into the folder it just created), `roll_back_destination` removes each file, link and
  submodule path of the branch's tree through `remove_and_prune_beneath` (no link followed,
  emptied folders pruned), then the tree's folders deepest first while empty (a file the
  checkout never wrote stops the pruning of its folder), then `.git`, then the destination if it
  is empty; then the entry (`remove_dir_all`), which frees the branch; then the new branch; then
  the parent folders. Tree paths go to the walker as raw bytes on Unix, so a name that isn't
  UTF-8 (possible on Linux) is removed like any other (#262); on Windows a tree name is always
  UTF-8, and one that isn't is skipped. A raw name that isn't exactly one plain component
  (empty, `.`, `..`, holding `/` or NUL; git never writes these) is skipped too. Every libgit2 error of the add is
  `WorktreeError::AddFailed` ("Couldn't create the worktree: {reason}.", `reason` = libgit2's
  message); when anything is left in the destination (which didn't exist when the call
  started), it is kept and the error is `AddFailedFolderLeft`, naming the folder. git does it
  differently: it deletes the whole destination and keeps the `-b` branch. There is no forced remove for a
  half-made worktree left by an older version; the user deletes the folder, prunes and deletes
  the branch. Residual risk: another process that creates the same `worktrees/<name>` between the
  existence check and libgit2's mkdir, or an empty destination folder after it, can have that
  folder removed by the rollback; a process that writes a file at one of the tree's paths in the
  new folder during the add loses that file.
- Residual risk: a concurrent local process can swap a link in between `clear_hazards` (or a
  refusal check: `scan`, `refuse_linked_folders`, `has_symlinked_ancestor` in stage/stash,
  `refuse_linked_path`) and libgit2's own write; libgit2 has no `openat`-style checkout. The
  same threat class as #138 (a local writer racing the app). Browsitory's own raw reads, writes
  and deletes in the work tree all go through the walker (above); what is left outside it is
  stat-only checks (the refusal checks listed here, undo's `symlink_metadata` / `read_dir`
  checks) and the external diff/merge tool, which writes `MERGED` by path itself, as git's
  `mergetool` does.
- Hardlinks: a tracked file that is a hardlink to a file outside the repository (or in another
  folder of it) gets the new content under its work-tree name only, and the other name keeps
  its content, as with git, whose checkout and `git apply` unlink the name and create a new
  file. Browsitory's own writes (`write_beneath`, `replace_beneath`: Save resolution,
  **Ignore**, Undo/Redo of a work-tree-only change) replace the name (#239), on Windows too
  (#260). libgit2 writes a file it checks out in place (`O_TRUNC`, the shared file changes), so
  before it writes, `hardlink` gives each file it is about to write that has more than one
  name a name of its own (#420): `worktree_guard::separate_hard_link` reads it and writes it
  back through `write_beneath`'s path (a new file renamed over the name, content and mode or
  Windows attributes kept), so a folder swapped for a symlink or junction is still refused
  and nothing is written through it. The link count is an `lstat`'s `st_nlink` (Windows:
  `nNumberOfLinks` of a handle opened on the name itself, attributes only, not following a
  reparse point). Where:
  - every checkout Browsitory configures (`hardlink::on_checkout`, or `Written::record`, see
    "partial checkout" above): Discard file, branch switch and detached checkout, hard reset,
    merges (fast-forward, merge, squash, taking a side), cherry-pick, revert and rebase steps,
    rebase start, pull fast-forward, stash apply and pop and the path-limited stash's reset,
    aborts, Undo/Redo of a path the index holds, the rollbacks' own checkouts, submodule
    checkout and update. The files come from the notify callback (`UPDATED`, sent while
    libgit2 plans the checkout for each file it will write, forced overwrites included) and
    are separated when the progress callback reports the "0 of n" baseline (no path), which
    libgit2 sends once the checkout is planned and before it removes or writes anything; an
    operation that runs several checkouts with one builder (stash apply) gets a baseline per
    checkout. A checkout refused while planning (a local change in the way) separates nothing,
    as git changes nothing then. Only planned files are looked at, one `lstat` each; no extra
    walk of the tree.
  - Discard hunk and Discard lines (`stage::apply_selection`, `hardlink::before_apply`):
    libgit2's apply checks out its result with options of its own, so the patch's work-tree
    paths are separated before it, once a `check` apply shows the patch applies (a stale
    selection changes nothing, links included).
  - Stash of everything on `stash_save2` (without untracked files, or with a staged submodule
    change, #1243): its reset takes no checkout options, so the tracked changed paths (one
    status, the same `changed_paths` the path-limited route uses) are separated before it
    (`hardlink::before_writing`).
  - Conflicted files written with markers go through libgit2's lock file, renamed over the
    name, which replaces the name already.
  Best effort: a file the copy can't write (read-only, held open on Windows, beyond a link) is
  left to libgit2's write as before. A fresh clone and a new worktree write into folders with
  nothing of the user's and take no hook. The copy is held in memory (libgit2 holds the blob it
  writes there too) and isn't atomic with libgit2's write: a process writing the file in
  between loses that write, as it would to libgit2's. Reads (Undo's snapshot, Mark resolved,
  the image preview, staging, which libgit2 does by path) read the file through either name. A
  hardlink is indistinguishable from a regular file by path; it needs the user (or a local
  process) to have created it on the same filesystem.
- Running filter drivers (#1470, `filter_driver`): libgit2 runs only its built-in filters
  (CRLF/eol, `ident`), but it has a filter registry. `filter_driver::register` (from
  `repo::configure_libgit2`, `Drivers::load` and the checkout guards, once per process) puts one
  filter there, through libgit2's raw `git_filter_register` (git2 doesn't wrap it; the struct is
  `git2/sys/filter.h`'s, built without `GIT_DEPRECATE_HARD`), with the attributes `filter=*` at
  `GIT_FILTER_DRIVER_PRIORITY` (200): after CRLF and `ident` into the work tree, before them
  into the repository, git's order. Every libgit2 write then goes through it: checkouts (switch,
  reset, discard, merge, pick, rebase, stash apply, clone, worktree add, side files for external
  tools via `git_blob_filter`), `Index::add_path` and blobs written with a path hint
  (`blob_writer`, so `undo::filtered_blob` and Mark resolved too), the work-tree side of status
  and diffs, and `stash_save2`. Its `check` looks the driver up per file
  (`external_filter::runnable`) and passes the file through (`GIT_PASSTHROUGH`) unless the
  driver runs: drivers allowed (`set_filter_drivers_allowed`, false in VS Code's Restricted
  Mode: the sidecar's `set_workspace_trust` sets it, process-wide), no level of the
  repository's own config (`ConfigLevel::Local`/`Worktree`/`App`, or a file they include) sets
  the driver's `clean`, `smudge` or `process` at all, the user's levels (`tools::USER_LEVELS`,
  highest wins, last within a level) give one of them a non-empty command, and, for a Git LFS
  driver, the repository's own config sets no `lfs.extension.*` (git-lfs would run it). Its
  `stream` spools the content (`tempfile::SpooledTempFile`, 8 MiB in memory) and runs the driver
  at `close`, forwarding the output to libgit2's next stream: `process` wins (git's
  long-running protocol, version 2, `clean` and `smudge` capabilities, no `delay`; one process
  per command and work tree, kept in a pool and stopped after 1 s idle by a reaper thread that
  ends with the pool), else `clean`/`smudge` through `sh -c` (Git for Windows' `sh.exe`) with
  `%f` shell-quoted and `%%` as git expands them, both in the work tree's top folder without
  `REPO_PINNING_ENV` and with `GIT_LFS_SKIP_SMUDGE=1`. A failure (exit status, `status=error`,
  `abort`, which also drops that capability for the process, a broken protocol, which stops it)
  passes the input through with a `log::warn!`, as git does, unless `filter.<name>.required`:
  then `close` sets a libgit2 error (`GIT_ERROR_FILTER`) naming the path, direction, driver and
  the last lines of its stderr, and the operation fails. A required driver without a command for
  the direction fails the same way; a process without the capability passes the file through.
  Git LFS's smudge (a driver whose `process`, else `smudge`, is `git-lfs`) isn't run:
  `lfs_smudge` reads a canonical pointer (at most 1 KiB, the same parser as `annotate`) and
  writes the object from `<commondir>/lfs/objects/<oid[0:2]>/<oid[2:4]>/<oid>` when it has the
  pointer's size and SHA-256 (hashed while spooled); a missing object is first downloaded
  (`lfs::fetch_for_checkout`, below), else the pointer itself is written (the failure logged);
  `GIT_LFS_SKIP_SMUDGE` would make git-lfs write the pointer even of an object it has.
  `lfs.storage` isn't read. A cost
  libgit2 sets: hashing a stat-dirty work-tree file through a filter for status or a diff
  (`git_odb__hashfd_filtered`) reads the whole file into memory first, where git streams it; a
  large LFS file costs its size once per status that finds it stat-dirty (the index refresh
  then records its stat). Pinned
  by `crates/git-core/tests/filter_drivers.rs` (one user config for the binary; twins run the
  git CLI with it; a Perl ROT13 `process` filter; the Git LFS clean tests `require_tool`
  `git-lfs`) and `filter_drivers_restricted.rs`, plus the sidecar's
  `an_untrusted_workspace_runs_no_filter_driver`.
- Git LFS transfers (#1470, `git_core::lfs`): git-lfs's batch API with the `basic` adapter,
  native (no git-lfs run). Endpoint as git-lfs resolves it: `lfs.pushurl` (uploads), `lfs.url`,
  `remote.<name>.lfspushurl` (uploads), `remote.<name>.lfsurl`, from the repository's config
  (`remote_url_includes::config`, as for the remote's URL), then the work tree's `.lfsconfig`;
  else the remote's URL (push URL for uploads) + `.git/info/lfs`. An SSH remote runs
  `git-lfs-authenticate <path> <operation>` (`ssh_program::run_command`: the SSH program, or
  `ssh_exec`, which drives libssh2 directly because libgit2's subtransport only runs
  upload/receive-pack; libssh2's symbols come through `libgit2-sys`, no new crate), whose
  `href`/`header` answer is cached until `expires_in`. HTTP goes through a thread-local
  `LfsHost` that repo-service installs on the worker, transfer-helper and clone threads
  (`repo_service::lfs::ServiceLfsHost`: a blocking reqwest client per proxy/TLS setting,
  `no_proxy` unless one is given, `tls_certs_only` for `http.sslCAInfo`/`sslCAPath`); a
  thread without one transfers nothing. Each request carries git-lfs's activity timeout
  (`network::lfs_activity_timeout`, #1529): the user levels' best-matching
  `lfs.<url>.activitytimeout`, else `lfs.activitytimeout`, 30 s when unset, none below 1 s or
  for a non-number, as git-lfs's `lfshttp` reads it. The host gives it to reqwest's blocking
  per-request `timeout`, which bounds the wait for the answer's head and then each body read;
  an upload (a file body) gets none, since that wait includes sending the file. No total
  timeout: a large download may take long. Proxy and TLS come from `network`'s user-level readers
  (never the repository's config); `http.extraHeader` goes to the batch API. On 401 the
  remote's `CredentialProvider` wrapped in `credential_helper::WithHelpers` (on the clone
  thread, `ServiceLfsHost::for_clone` puts the token typed in the clone dialog first: offered
  once per transfer, only to the clone URL's `https` origin, kept in memory as the clone keeps
  it; #1529) is asked for
  `USER_PASS_PLAINTEXT` (read from libgit2's `git_credential_userpass_plaintext`), `accepted()`
  once the server takes it, kept per API URL for 5 minutes. Checkouts within
  `lfs::batch_checkouts` (#1529; repo-service wraps each state-locking worker command, holding
  its reply until the downloads are done, the transfer helper's closure, and the unlocked
  worktree-add checkout; git-core's `checkout_clone`) defer their downloads, as git-lfs's
  `delay` capability does: the smudge records the file and writes its pointer, and at the end
  the objects are asked for per repository, one batch request per 100, a failed object logged
  without stopping the rest. Each file that still holds the pointer it got is then replaced from
  the store (a temporary file renamed over it, its permissions kept), and an index entry that
  records that pointer gets the file's new size and stat data, as libgit2's checkout would
  (libgit2 and git take a size change for a modification without hashing). Downloads stream to
  `lfs/tmp`, hashed, and are renamed into the store only with the pointer's size and SHA-256.
  Pushes:
  `negotiate` (where git runs git-lfs's `pre-push`), when the user's config runs git-lfs, walks
  the pushed commits minus the remote's old tips and `refs/remotes/<remote>/*`, collects new
  canonical pointer blobs, refuses the push (`RemoteError::Lfs`) if an object isn't in the
  store, then batch-uploads (PUT, then `verify`). A credential failure surfaces as
  `RemoteError::Git` so the sign-in prompt follows. Pinned by `tests/lfs_transfer.rs` (an
  in-memory batch server, `test_support::LfsServer`; twins run git-lfs's `git switch` and
  `git lfs push` against it), `tests/lfs_ssh.rs` (sshd with a fake `git-lfs-authenticate`; an
  unknown host key runs nothing; a 1 MiB answer), `tests/lfs_ssh_agent.rs` (the agent's key),
  `tests/lfs_clone_batch.rs` (a clone's one batch request) and
  repo-service's `lfs` (a loopback HTTPS server with a test CA in
  `crates/repo-service/tests/fixtures/lfs-tls`) and `worker::tests::lfs`.
- External filter drivers Browsitory doesn't run (#1063, `external_filter`): a path whose
  `filter` attribute names a driver git would run (git-crypt, Git LFS) that isn't one of the
  running drivers above is refused with `ExternalFilter::Driver { path, driver }` by every
  operation that would pass it through a filter, before it writes anything: git-crypt's
  plaintext would be committed, LFS pointers written over the real files. A driver counts when
  its `filter.<name>.clean`, `.smudge` or `.process` is non-empty (the last value, all config
  levels, so a global `git lfs install` too) or `.required` is true (git fails without a
  command; an unreadable boolean counts as true), and `runnable` says no (`Drivers::load`).
  Writers that bypass libgit2's filters refuse a running driver too (`Drivers::load_all`,
  `refuse_paths_raw`): hunk and line staging and discarding, a stash of chosen paths or one
  leaving files out (the path-limited stash stores raw bytes and resets unfiltered), stash
  hunks and lines, saving a hunk resolution (`resolve_conflict`), resolving an add/delete
  conflict, a merge abort's reset of the touched paths, and patch apply and preview. The attribute comes from the work tree's
  `.gitattributes`, then the index's (`FILE_THEN_INDEX`); a link is never filtered, and a
  `filter=<name>` without driver config is ignored, as git ignores it. Without any driver
  configured (one config read) nothing else is looked up. Where:
  - checkouts: `hardlink::install`'s notify callback (so every checkout listed under
    "Hardlinks") looks up each file libgit2 plans to write and stops the checkout at the first
    filtered one, before anything is written. libgit2 then returns a positive code, which git2
    reports as `Ok`, so `install` returns a `FilterGuard` and each call site checks it right
    after the libgit2 call, before it moves HEAD or writes anything else. The attribute lookup
    uses a repository handle of its own (`stash_apply` borrows the caller's mutably).
  - libgit2's compound operations go on after a refused checkout (`git_merge` writes the index
    and `MERGE_HEAD`, `git_cherrypick` its state files, `git_stash_apply` runs its next
    checkout and writes the index), so their files are checked before they start:
    `refuse_merged` (the merged index against HEAD's tree: merge, squash, cherry-pick, revert,
    rebase step) and `refuse_filtered_stash` (the stash's work-tree and index trees against
    its base, its untracked files). Their guards stay as a backstop.
  - checked by path first: Stage (a file, not a link; an untracked folder's files), hunk and
    line staging and discarding, Mark resolved, taking a side, resolving an add/delete
    conflict, saving a hunk resolution, Stash (the changed paths, or the chosen ones, and the
    other side of a staged rename the path-limited stash takes along; also covers
    `stash_save2`'s reset, which takes no callbacks), an abort's reset of the touched paths, and
    patch apply and preview (the patch's added or changed files).
  Not refused: status and diffs (a git-crypt file can show as modified: raw bytes against the
  encrypted blob; see below), side files and the VSCode content provider (see "External tools"), a fresh
  clone and a new worktree (nothing of the user's to overwrite; files the driver would smudge
  stay as stored, as with git without the driver installed), Undo's snapshot (raw bytes,
  internal), unstaging. A checkout that itself brings in the `.gitattributes` adding a filter
  isn't refused for the files that become covered (new files, nothing overwritten).

  What the app shows (#1087): git decides whether a filtered file changed by running the clean
  filter on it. For a running driver libgit2 does the same through `filter_driver`; for any
  other Browsitory can't. `external_filter::annotate`, in the app's status reads
  (`status_refreshing_index`, `status_with_stamp`, `untracked_folder_files`; not
  `status::status`, which the write commands read), sets `StatusEntry.external_filter` (wire
  `externalFilter`) to the driver's name on an unstaged entry other than a deletion whose
  work-tree file (not a link) is filtered. It drops one case: a modified file under a driver
  whose `process` (else `clean`) command's first word is `git-lfs`, whose stage-0 blob is a
  canonical LFS pointer (`version https://git-lfs.github.com/spec/v1`, `oid sha256:<hex>`,
  `size <n>`, no extension lines, at most 1 KiB) and whose file has `n` bytes with that SHA-256
  (`sha2`, streamed): git-lfs's clean output would be exactly that blob (git runs the driver
  before CRLF and `ident`, which leave a pointer unchanged). Other drivers (git-crypt's keyed
  ciphertext) can't be decided without running them, so their files stay listed and marked;
  any error leaves an entry as it is. `HeadInfo.external_filters` (`externalFilters`) names the
  configured drivers that a `filter=<name>` of the tracked `.gitattributes` (work tree, else
  index), the top-level one, `info/attributes` or `core.attributesFile` uses (system-wide and
  default global attribute files aren't read). The Changes pane shows a dismissible notice for
  them, marks the rows, disables their Stage button and leaves them out of Stage all
  (`lib/stagePaths`); the refusals above are unchanged.

  The other bulk actions leave the marked rows out too (#1107, `lib/externalFilters`'
  `isLeftOut`, `leftOutNotice`), so one such file no longer makes them fail as a whole: Discard
  all… (and Discard n shown…) sends the other paths to `discard_all_unstaged` and its
  confirmation names the files left out; a selection's Stage and Discard act on the rest; the
  stash dialog and "Stash all changes" send `StashOptions.leave_out` (wire `leaveOut`, optional),
  and `save_stash` stashes everything (or the chosen paths) but those, through the path-limited
  stash. Only the paths named are left out: another changed file under a driver (a staged-only
  change, a file in an untracked folder listed as one entry) still refuses the stash.
  Stash and switch (#1232) picks the same files itself (`external_filter::unconvertible_changes`:
  the unstaged entries `annotate` marks) and leaves them out of its stash; the switch then
  carries them over as `git switch` carries an unstashed change. When the switch would
  overwrite one (`branch::changes_in_the_way`: HEAD's tree and the target's differ there), it
  refuses with that file's `ExternalFilter` error before anything is stashed (git would refuse
  the switch after the stash). The switch-conflict dialog (given the status) names the files
  left out, or disables Stash and switch with the same reason.

  `working-tree-encoding` (#1156) has the same effect and the same treatment: git keeps such a
  file as UTF-8 in the repository and converts it to the named encoding in the work tree, and
  libgit2 ignores the attribute (it would store raw UTF-16 and write UTF-8). `Drivers::load`
  also notes whether the attribute files (`attribute_files`: the same ones `named_drivers`
  reads) name an encoding git converts to: any value but an empty one and `UTF-8`/`UTF8` (any
  case, git's `is_encoding_utf8`); a bare `working-tree-encoding` (git fails on it) isn't
  counted. If so, `Drivers::refusal` looks the path's encoding up after its filter, so every
  refusal above covers it as `ExternalFilter::Encoding { path, encoding }`, `annotate` sets
  `StatusEntry.working_tree_encoding` (`workingTreeEncoding`), and
  `HeadInfo.working_tree_encodings` (`workingTreeEncodings`, `named_encodings`) feeds the same
  notice. The status can't tell whether such a file really changed (UTF-16 bytes against a UTF-8
  blob), so it stays listed and marked.
- Custom merge drivers (#1165, `merge_driver`): a path's `merge` attribute (or `merge.default`
  without one) can name a driver configured as `merge.<name>.driver`, a command. libgit2 knows
  only its built-in `text`, `binary` and `union` and merged every other file as text, so
  `merge=ours` silently took the other side's changes. Owner decision: Browsitory never runs the
  command; when both sides changed such a file it is a conflict for the user to resolve. The
  module registers a driver under libgit2's `*` wildcard in its process-wide registry
  (`git_merge_driver_register`, which git2 doesn't wrap, declared `extern "C"`), once per
  process, from `valueless_setting::refuse_for_merge` and `can_merge_in_memory` (which every
  merging command and in-memory merge calls first) and `repo::configure_libgit2`. libgit2
  calls it only for a file both sides changed differently whose driver name it doesn't know,
  as git calls a driver; it answers `GIT_EMERGECONFLICT` when `merge.<name>.driver` is set (any
  config level, any value; a config it can't read or a panic counts too) and `GIT_PASSTHROUGH`
  otherwise, so an unconfigured name merges as text, as in git. So every merge libgit2 makes
  for the app sees it: merge (a pull's too), squash, cherry-pick, revert, rebase step, stash
  apply and pop, and the merges in memory the checks compute. The index gets the three
  stages; the work tree our side (see `keep_ours` below). A driver configured under a built-in name
  (`merge.text.driver`) isn't caught: libgit2 uses its own, where git would run the command.
  `merge_driver::annotate`, in the app's status reads (`status_refreshing_index`,
  `status_with_stamp`), sets `StatusEntry.merge_driver` (wire `mergeDriver`) on a conflicted
  entry whose driver is configured; the Changes pane marks the row ("'ours' merge driver") and
  says above the conflict that the driver wasn't run (`lib/mergeDrivers`). Twinned with `git
  merge` for the built-in drivers in `tests/merge_driver.rs`.
- Our side for a file that isn't merged as text (#1204, `merge_driver::keep_ours`): libgit2's
  checkout writes every conflicted file as a text merge (`checkout_write_merge`), whatever its
  driver, so a `-merge` or `merge=binary` file whose sides didn't overlap looked merged and
  Mark resolved staged the text merge. git's binary driver leaves ours. After each operation
  stops with conflicts (`merge_outside_cone` for merge, squash and pull, `pick::apply_step_here`,
  `rebase::pick_step`, both stash apply routes, and `file_folder::check_out_as_conflicts` for the
  file/folder routes), `keep_ours` checks out stage 2 (`use_ours`, forced, only those paths,
  with `hardlink::on_checkout`'s callbacks, so through the filters) for each conflict with a
  regular file on both our and their side whose driver (`driver`: the attribute, else
  `merge.default`) is unset, `binary` or configured. The index keeps the three stages. Best
  effort: a failed checkout leaves libgit2's text merge, still conflicted. Attributes are read
  after the operation's checkout, as `annotate` reads them; git reads them before, which
  differs only when the merge changes the file's own attribute. Twinned with git in
  `tests/merge_driver.rs`.
- rerere (#1404, `rerere`): a port of git 2.56's `rerere.c`, so the git CLI and the app share
  `rr-cache` (in the common git folder) and the worktree's `MERGE_RR` byte for byte. On with
  `rerere.enabled`, or without it when `rr-cache` exists; an unreadable value is off (git
  refuses to run). `rerere::run` is git's `repo_rerere` and runs where git runs it: after a
  merge (also squash, pull and the file/folder route), cherry-pick, revert (also the steps of a
  sequence and `-n`), rebase step or stash apply stopped with conflicts, always after the
  outcome's list of conflicted files is taken (`rerere.autoUpdate` may resolve them all; the
  operation still stops, as git's does, and Pop keeps the stash); after every commit
  (`commit::finish_commit`, as `git commit`), after a rebase Continue that lands the paused step
  and after a cherry-pick/revert Continue (their `git commit`). Not after a sequence's or
  rebase's own clean steps, which git's sequencer commits without it. The pass takes
  `MERGE_RR.lock` (held elsewhere: skipped); records each conflict with both our and their side
  a regular file (`find_conflict`) by its id, the SHA-1 (implemented in the module) of its
  normalized hunks (diff3 ancestor dropped, sides in byte order, each side NUL-terminated,
  marker lines as `is_conflict_marker_line` reads them with `conflict-marker-size`); replays the
  first variant whose preimage and postimage merge cleanly into the normalized file
  (`git2::merge_file`, text only; written as `thisimage`, postimage's times set to now for `git
  rerere gc`), written through `worktree_guard::write_beneath` and with `rerere.autoUpdate`
  staged by `merge::mark_resolved`; otherwise assigns a variant and writes its preimage; and
  records the work-tree file as the postimage of each session file without conflict hunks
  (create-new, as git's `copy_file`). Everything is best effort and never fails the operation.
  Merge, cherry-pick and revert abort and `reset` remove `MERGE_RR` (`forget_session`, git's
  `remove_branch_state`); a rebase abort runs `rerere clear` first (`clear`: unresolved
  variants and their folder go). `rerere::annotate` (in `status_refreshing_index`) sets
  `StatusEntry.reused_resolution` (wire `reusedResolution`) on a conflicted entry that the
  session doesn't list, whose work-tree file has no conflict hunks, and whose stages' conflict id
  (their text merge, as `git rerere forget` computes it) has a variant with both images; the
  Changes pane tags the row ("previous resolution") and explains it above the file
  (`lib/reusedResolution`). It also sets `reused_resolution` on a staged entry (#1421) whose
  index blob is what a recorded resolution gives the conflict of its resolve-undo stages
  (libgit2's `REUC`, read through `git_index_reuc_get_bypath`, which git2 doesn't wrap): what
  `rerere.autoUpdate` staged ("Staged 'f' using previous resolution"), by the app or by git;
  derived from the repository, not from the operation's outcome, so it lasts until the commit
  and needs no field on every conflicted outcome. `recording_resolution` marks the conflicted
  or staged entry of each file `MERGE_RR` lists (`git rerere status`); the conflicted entries
  without `reused_resolution` are `git rerere remaining`. `rerere::forget` is
  `rerere_forget_one_path` (#1420, the file menu's "Forget recorded resolution"): the conflict
  rebuilt from the index's stages, or from the resolve-undo record once staged (git's
  `unmerge_index`, in memory only), the first variant whose images resolve it loses its
  postimage, its preimage is rewritten and `MERGE_RR` lists the file; index and work tree stay.
  Refused (nothing changes) with rerere off, `MERGE_RR.lock` held, no conflict or no
  resolution, where git exits quietly or with an error. Not ported: `git rerere diff`, gc (git
  gc prunes the shared cache), per-operation `--rerere-autoupdate`, replay through a configured
  merge driver (text merge only). Twinned with git 2.56.1 in `tests/rerere.rs` and
  `tests/rerere_forget.rs`.
- Folder/link pairs in the index (#157): `stage_file` of `d/f` below a symlinked `d` removes
  `d/f`'s stage-0 entry (stages its deletion; git sees no file there) and reads nothing through
  the link; conflict entries there are still refused (`BeyondSymlink`), as are hunk and line
  staging. In the other direction (a real folder where HEAD or the index has a file or link,
  not a submodule) `stage_file` of the folder's name stages that file's deletion, so Stage all
  works in any order. `unstage_file` resets the pair as a unit: `pair_root` finds the outermost
  proper ancestor that is a non-folder in the index (a staged link or file that replaced the
  folder) or in HEAD (a folder that replaced a committed link or file), or else the path itself
  when it is a non-folder on one side and a folder on the other. The pair's index entries are
  removed first (libgit2 can't reset a root whose entries sit across the swap), then
  `reset_entries` with the root restores HEAD's. Staged renames into the unit unstage with it;
  a rename source inside another staged pair is left out (its deletion belongs to that pair).
- Paths are paths, not patterns (#1148): libgit2's `reset_default` reads its paths as globs, so
  unstaging `pages/[id].tsx` also unstaged `pages/i.tsx` and `pages/d.tsx`. `unstage_file`
  uses `stage::reset_entries` instead: the same steps (a reversed tree-to-index diff, each
  entry put back to HEAD's or removed, conflict entries dropped, one index write) with
  `disable_pathspec_match`. Every other libgit2 call that takes a picked path matches it
  literally too (`index.add_path`/`remove_path`, checkouts and status scans with
  `disable_pathspec_match`); a search's `path:` term is meant as a glob. The ignore items
  escape `\`, `[`, `*`, `?` and trailing spaces in the `.gitignore` line they write
  (`lib/ignorePattern`, #1168); `ignore_paths` accepts a trailing space a backslash escapes,
  as git's `trim_trailing_spaces` reads the line.
- A file in a folder's place (#154): `worktree_guard::file_in_place_of_folder` finds a proper
  ancestor that is now a regular file (links are left to the symlink checks).
  `discard_file` of a tracked path then refuses with `StageError::FolderIsNowAFile` (libgit2
  can't recreate the folder, and git would delete the file the user didn't pick);
  `discard_all_unstaged` handles untracked paths first, so confirming both the file and the
  folder's files succeeds. Discarding a tracked file that is now a folder refuses with
  `StageError::FolderHoldsUnrestorable` when the folder holds something the undo snapshot
  (`undo::build_worktree_tree`) leaves out: an ignored file or folder, or a nested repository.
  `discard_all_unstaged` checks this before discarding anything and leaves that folder's
  untracked files alone too. The path-limited stash refuses with
  `StashError::FolderIsNowAFile` before anything is recorded, unless the file is stashed too
  (the user picked `d`, or everything): then the revert removes it before checking `d/f` out,
  as `git stash push -u -- d` does (#186). Without untracked files it refuses with
  `UntrackedInTheWay` instead (see "git2 API gotchas"). This covers only the "file replaced a
  folder" direction: a selected path whose file a folder replaced (`d/x` where HEAD has the file
  `d`) is still refused with `DirectoryReplacedNonDirectory`, which loses nothing, although
  `git stash push -u -- d` accepts it.
- Conflicts below a pair (#187): when the index has conflict entries (stage 1–3) at or below the
  pair root, `unstage_file` refuses with `StageError::ConflictsBelow` before changing anything:
  libgit2 can't reset them ("invalid entry mode"), and dropping them would discard a side of
  the merge. The pair's removals stay in memory (`reset_entries` works on the same repository
  index and writes it once); a failed reset re-reads the index from disk.
- Index actions that keep the files (#1394, #1399, `index_actions`): `stop_tracking` is
  `git rm --cached -r` (a folder path removes every entry below it) with git's refusals checked
  for every entry first (no entry; staged content unlike both the file and HEAD, from one status
  scan, an intent-to-add entry excepted; skip-worktree, as no file would stay on disk) plus
  conflicts (the snapshot can't hold them), then the index is written and the patterns appended
  to `.gitignore` (`ignore_paths`) or `info/exclude` (`exclude_paths`); a failed ignore write puts
  the index back (`with_index_kept_on_error`). `exclude_paths` writes
  `repo.commondir()/info/exclude`, the file `git rev-parse --git-path info/exclude` names (a
  linked worktree shares its main repository's), creating `info/`, and replaces the file whole
  (`write_git_file`: a temporary file renamed over it), so a link there is refused, not followed.
  **Open .git/info/exclude** (#1418, after the root files in the tab menu and the palette) can't
  go through `open_in_editor`, whose path must lie in the work tree: the worker's
  `InfoExcludeFile` (`root_file::info_exclude_file`) creates the same file empty when missing
  (`create_new`, never through a link) and names it; the desktop's `open_info_exclude` opens it
  with `launch::prepare_editor_at`, and the extension host's asks the sidecar's host-only
  `info_exclude_file`, then opens it in VSCode.
  `set_executable` rewrites the stage-0 entry's mode with the same blob and stat data, as
  `git update-index --cacheinfo` does: git's own `--chmod` first re-stages the work tree file,
  which would fold unstaged edits into the index, so the app doesn't. Links, gitlinks, untracked
  and conflicted paths are refused (git: "cannot chmod"). With `core.fileMode` on (Unix) the
  work tree file's execute bits follow (`x` where it has `r`, as checkout sets them), so status
  doesn't show the mode change back as unstaged; git leaves the file alone. `StatusEntry`'s
  `index_executable` names the stage-0 mode of a tracked file's entries for the menus.
- Several conflicts at once (#1395, `resolve_batch`): `resolve_whole_files` checks every path
  first (a conflict, the chosen side's file not read-only, no external filter driver) and leaves
  symbolic link and submodule conflicts out, naming them, then calls `resolve_whole_file` per
  path; `mark_resolved_paths` checks every path is conflicted, then calls `mark_resolved` per
  path and answers those that still hold markers. Like the per-file calls they hold the state
  lock and record no undo entry: the paused operation's entry covers them.
- Several paths at once (#528): `stage_paths` and `unstage_paths` keep a copy of `.git/index`
  first; when one path fails, the copy is written back and the repository's index object
  re-read, so nothing is staged or unstaged and the worker records no undo entry.
  `ignore_paths` checks every pattern before reading `.gitignore`, then writes it once. Each is
  one worker command and so one undo step ("Stage 3 files", "Ignore 2 patterns"; one path keeps
  the single-path label). They do their work once for all paths (#1155; before, Stage all
  wrote the whole index once per file, Unstage all scanned the whole work tree once per file):
  `stage_paths` stages every path into the repository's index in memory and writes it once
  (the filter drivers loaded once); `unstage_paths` finds the pair units of all paths, the
  staged renames from one status scan, and resets them in one `reset_entries`;
  `discard_all_unstaged` checks each tracked path, then writes them in one checkout, and
  discards path by path only when that checkout fails (a file held open, a refusal), so the
  others are still discarded and the failures named. `worktree_guard`'s path selection (the
  forced-checkout scans and case checks) looks up each entry's folders in a set (`Selection`)
  instead of comparing it with every selected path. Tests in `stage.rs` count index writes,
  status scans and checkouts (`stage::work`).
- "Edit staged version…" (#1261): `stage::read_staged_text` / `write_staged_text` read and
  replace a path's stage-0 blob directly, never the working tree, so no clean filter or line
  ending conversion runs. The new entry keeps the old one's mode and flags, with its cached
  stat zeroed as `git update-index --cacheinfo` leaves it: a kept stat would describe the old
  blob, and git and libgit2 would take a work tree file of the same size and mtime as unchanged
  against the new one. The text crosses IPC as a string with `\n` line endings: a blob whose
  every line ends in CRLF is saved with CRLF again, and one with mixed endings or a lone CR is
  refused (a `<textarea>` normalizes both), as are binary, non-UTF-8 and over-2 MiB blobs,
  symlinks, gitlinks, conflicted, intent-to-add and skip-worktree entries. The save names the
  text it was read as, so a staged version changed meanwhile is refused (`StagedChanged`), not
  overwritten. The write is one recorded worker command (`RefsAndIndex`), so Undo restores the
  previous entry.

## Trust boundary

What a repository can make Browsitory run or send. The user-facing statement is
`docs/guide/security.md` ("Opening repositories you don't trust"); this section is the
maintainers' side of it. A feature that reads a new repository-controlled input (a config key, an
attribute, a file in `.git` or the work tree) that names a program, a host, a file outside the
repository or a credential updates both, in the same PR.

The rule: a repository's own config (`.git/config` and the files it includes, at
`ConfigLevel::Local`/`Worktree`) arrives with the folder (an archive, a shared drive), so it never
chooses a program Browsitory runs, with one exception that matches git: hooks.

- **Runs, as in git:** hooks from `.git/hooks`, `core.hooksPath` and `hook.<name>.command`,
  repository config included (see "Git hooks"). `git maintenance run --auto` (`git-core::maintenance`,
  after commit, fetch, a fast-forward merge and `am`, #1438) is the git CLI, which reads the
  repository's config itself and can run `pre-auto-gc`. Neither runs in VS Code's Restricted
  Mode (below).
- **Read from the user's levels only** (system, XDG, global; `tools::USER_LEVELS`,
  `tools::trusted_string`): filter drivers' `clean`, `smudge` and `process` (`filter_driver`,
  #1470; a driver the repository's own config sets any of them for doesn't run at all, and its
  files are refused, see "Worktree writes and symlinks"; none runs in VS Code's Restricted
  Mode), diff and merge tools (see "External tools"), the signing programs and
  `gpg.ssh.allowedSignersFile` (see "Commit signing"), and the proxy and TLS settings
  (`remote.<name>.proxy`, `http.<url>.proxy`, `http.proxy`, `http.sslVerify`, `http.sslCAInfo`,
  `http.sslCAPath`; `network::UserLevels`), with git's environment variables still on top, and
  the credential helpers (`credential.helper`, `credential.<url>.helper`,
  `credential.useHttpPath`; `credential_helper`, #1464, owner decision on the issue), with
  `GIT_CONFIG_COUNT`/`_KEY_<n>`/`_VALUE_<n>` on top. A
  difference from git, which reads them from the repository too: the CA file and folder go into
  libgit2's process-wide OpenSSL store and stay trusted for every later transfer of every
  repository in the process (the app or the VS Code sidecar), and libgit2 1.9 has no CA per
  transfer. With only the user's config naming them that store is acceptable: they are the
  user's own CAs either way. A file a `hasconfig:remote.*.url` include adds counts at the level of the
  file holding the include (`remote_url_includes`).
- **Never run, from any level:** Git LFS's smudge (Browsitory reads the local LFS store itself and
  downloads nothing, see "Worktree writes and symlinks"), merge drivers (`merge_driver`, #1165), `textconv`/`diff.<driver>.command`
  (libgit2 has neither), `core.fsmonitor` (libgit2 has no fsmonitor),
  `core.sshCommand`/`GIT_SSH_COMMAND`/`GIT_SSH` (see "SSH program"), a submodule's
  `update = !command` (`submodule`).
- **Honoured from the repository's config, as in git:** remote URLs and `insteadOf`,
  `http.extraHeader` (`network`; it goes only to the URLs its entry matches), `include.path`/`includeIf`, and the
  `browsitory.remote.<name>` sign-in choice.
- **Transports:** a local or `file://` submodule URL follows `protocol.file.allow`
  (`submodule_transport`, #364); libgit2 has no command-running transport (no `ext::`).
- **Ownership:** libgit2's owner validation stays on (nothing calls
  `git2::opts::set_verify_owner_validation`); `safe.directory` comes from the global and system
  config only, as an exact path or `*`.
- **Work tree:** forced checkouts and writes never follow a link that replaced a tracked path
  (see "Worktree writes and symlinks"); the default app never opens a file the system would run
  (`launch`).
- **VS Code Restricted Mode** (`capabilities.untrustedWorkspaces: "limited"`, #1469; owner
  decision 2026-12-20): the extension runs, but none of the repository's programs do. The
  extension host tells the sidecar `vscode.workspace.isTrusted` through the host-only
  `set_workspace_trust` (`SidecarBridge::tellWorkspaceTrust`): when the workspace is
  untrusted, before anything else it writes to a new sidecar (right after spawning, before the
  window's repositories are reopened, and before every forwarded or host request), as a sidecar
  starts trusting (the desktop app has no workspace trust); and again before the next request
  once trust changed.
  The sidecar answers that method on the thread that reads stdin (lane `inline`,
  `dispatch::runs_inline`), so the request after it sees it; the webview can't call it. The
  `WorkerRegistry` shares one `WorkspaceTrust` with every worker. While it is untrusted, the
  worker refuses a command before its state lock, undo entry or gate
  (`worker::restricted::refusal`, run first in `WorkerLoop::run_step`, so the operation log notes
  the refusal) when one of the hooks it may run (`restricted::hooks_of`, which names every
  `Command` variant, leaving out `SKIPPABLE_HOOKS` under `no_verify`) would run
  (`hooks::will_run`: an executable hooks-folder hook or an enabled configured one, also from
  the user's own config). Without such a hook the command runs as usual. No filter driver runs
  either (`git_core::set_filter_drivers_allowed(false)`, process-wide, from
  `set_workspace_trust`): a file under one is refused as under a driver the repository's config
  sets. `git maintenance run
  --auto` is skipped without a word (`WorkerLoop::step`). User commands are refused by the
  extension host itself (see "User commands").

Open decisions for the owner: whether `git maintenance` should run with the repository's own
config at all (it reads it as git does).

## Syntax highlighting

Shiki tokenizes in a Web Worker, not on the page (#843): a 2,000-line TypeScript file took 1 to
2 s in V8 and about 5 s in WebKitGTK, all of it a frozen UI. `highlight.ts` keeps the page's API
(`highlightLines`, `useHunkTokens`; the merge editor's `conflictHighlight.ts`) and hands the
work to a `HighlightTransport` (`highlightWorkerProtocol.ts`):

- The tokenizer (`highlightTokenizer.ts`: grammars, Shiki, its Oniguruma WebAssembly engine) works
  in chunks of 200 lines, carrying Shiki's grammar state from chunk to chunk, and gives the
  event loop a turn between chunks. A caller that moves on (another file, an unmounted view)
  aborts its `AbortSignal`; `highlightLines` shares one request between callers asking for the
  same text and cancels it once none wants it, and the worker drops it after its current chunk.
  Shiki's per-line time limit (500 ms, then the rest of the line is one plain token) stays on,
  so a pathological line can't hold up the worker for long; the cold first line of a grammar
  (its patterns compile while it is tokenized, about 230 ms in V8) can run over it on a busy
  machine. `TokenizeOptions.timeLimitMs: 0` turns it off for tests that compare two runs (#1210).
- The entry points pick the transport. The desktop app (`main.tsx`) starts a module worker with
  `new Worker(new URL("./lib/highlight.worker.ts", import.meta.url), { type: "module" })`; its
  grammars stay separate chunks that load on first use (`vite.config.ts`'s `worker` options,
  with the excluded-grammar check). Tauri's CSP needs nothing more: workers fall back to
  `default-src 'self'`.
- A VSCode webview can start a worker only from a `blob:` (or `data:`) URL and the worker can't
  import further code, and the bundle is a classic script without `import.meta`. So
  `vite.vscodeWorker.ts` builds the worker as one self-contained script with every grammar,
  `dist-vscode/assets/highlight-worker.js`, and `vscode-main.tsx` fetches it next to its own
  script, wraps it in a blob and starts it (`highlightBlobWorker.ts`). The webview CSP allows
  `worker-src blob:` for this and nothing else (`extension/src/webviewHtml.ts`).
- The engine is Oniguruma compiled to WebAssembly (`shiki/engine/oniguruma`, binary inlined in
  `shiki/wasm`), about 4 times faster than Shiki's JavaScript regex engine on TypeScript in
  WebKitGTK and 2 times in VSCode's Chromium. Compiling it needs `'wasm-unsafe-eval'` in
  `script-src`: in `tauri.conf.json`'s CSP (for the page fallback, and for the module worker
  wherever the webview applies the page's CSP to it) and in the VSCode webview's (the blob
  worker inherits it; without it the worker answers every request with a CSP error). It allows WebAssembly
  compilation only, not `eval`. `polyfillResponseBytes` adds `Response.prototype.bytes`, which
  the inlined loader uses and WebKit before Safari 18 lacks.
- If the worker can't be created or fails to load, pending and later requests fall back to
  the page (`highlightInProcess.ts`): the same chunked tokenizer, so the page blocks for one
  chunk at a time instead of the whole file. Vitest uses that fallback too (jsdom has no
  `Worker`); the protocol has its own tests with a fake worker.

## Image preview

- `git_core::diff::file_sides(repo, &DiffSource, path, cap)` returns both sides of a diff as
  bytes for the same `DiffSource` 4f's diff tool uses (index ↔ work tree, HEAD ↔ index, first
  parent ↔ commit, `from` ↔ `to` or the work tree), so it covers the working tree, commits,
  stashes and compares. Each side is capped at `MAX_PREVIEW_BYTES` (20 MB), judged from the
  object header (`odb.read_header`) or file metadata before anything is read, and the work tree
  read is bounded too. A work tree side never follows a symlink (the file itself, or any folder
  on the way, even one swapped in during the read: `worktree_guard::open_beneath`), and paths
  must be relative without `.`/`..`. A staged rename's HEAD side is read from
  `DiffSource::Staged { old_path }` (`StatusEntry.old_path`).
- Bytes cross IPC as base64 in JSON (`repo_service::base64`, a hand-rolled RFC 4648 encoder, no
  dependency) with the image type `git_core::diff::sniff_image_mime` read from the magic bytes
  (PNG, JPEG, GIF, WebP, SVG root element). The frontend only picks *candidates* by extension;
  it renders only a sniffed type from a fixed allowlist, as an `<img src="data:…">`, never inline
  SVG, `<object>` or `<iframe>`, so SVG script never runs. The VSCode webview CSP allows
  `img-src data:` for this and nothing else.

## Diff size limit

- A file's text diff (#1066) is built only while both sides are at most
  `git_core::diff::DIFF_SIZE_LIMIT` (20 MiB). `DiffOptions::max_file_bytes` sets libgit2's
  `max_size`, so a bigger side is marked binary by its size (a blob's from its object header, a
  work tree file's from its stat) without being loaded or hashed; `hunks_from_diff` then answers
  `DiffError::TooLarge { size, limit }` for a wanted path, and the wire `ErrorKind::DiffTooLarge`.
  The limit is the `DiffOptions` DTO's default; its optional `noSizeLimit` ("Load diff anyway",
  `useDiffSizeLimit` in the two diff hosts) lifts it for one file, leaving libgit2's own 512 MiB
  binary rule. Hunk and line actions re-diff with `HunkOptions`, which carry no limit, so a file
  loaded anyway stages, discards, reverts and applies as before. The frontend's own collapsing of
  long diffs (#686, `lib/largeDiff.ts`) still applies to what does load.
- Blame (#1158) reads a file only while it is at most `git_core::blame::BLAME_SIZE_LIMIT` (the
  same 20 MiB, judged from the object header) and not binary (`Blob::is_binary`); otherwise it
  answers `BlameError::TooLarge`/`Binary`, the wire `ErrorKind::BlameUnavailable`, whose message
  the view shows as a note (no "anyway": a file that big has no useful blame). The answer
  (`BlameDto`) carries each commit once and each line as its text and its commit's index, and
  `BlameView` renders only the rows in view (`useVirtualRows` over the table's rows, padding on
  the element around the table; a run's rule is an inset shadow, so all rows have one height).
- The find bar (#1345) searches data, not the DOM: the details pane is a `FindScope`
  (`display: contents`, so the layout is unchanged), and each view inside registers its text
  with `useFindDocument` (`findDocument.ts`): `DiffView` every loaded line (a collapsed diff only
  its line count), `BlameView` every line, the file headers of `ReadOnlyFileSection` and the
  stacked `UncommittedFileViewer` their path (and whether the file's diff is loaded). The scope
  orders the documents by DOM position, matches them (`lib/findText.ts`, at most
  `FIND_MATCH_LIMIT`), and gives each view its lines' ranges, which it renders as `<mark>`s
  (`findMarks.tsx`). Moving to a match calls the view's `reveal` (the diff's window grows,
  the blame's virtual list scrolls), then scrolls the current mark into view. Ctrl/Cmd+F is the
  global shortcut `find`: the scope takes it from a key event inside it, and
  `useWorkspaceShortcuts` from VSCode's handed-back keybinding (`openFindAt` the focused
  element); the commit list keeps its own Ctrl/Cmd+F for the commit search.
- A commit, stash or compare with more than `FILE_EXPAND_LIMIT` (50) files (#1153,
  `lib/largeDiff.ts`) starts with every file section collapsed: each open section fetches its
  own diff on the repository's serial read lane, so opening a 50,000-file commit would queue
  50,000 reads. The sections render `FILE_SECTION_STEP` (200) at a time with "Show N more"
  (`useFileSectionSteps`); they aren't windowed, since an open section's height is its diff's.
- The working tree's Changes list renders only the rows in view in both layouts (#845, #1157):
  the tree layout flattens its folders and the files of expanded folders into one row list
  (`treeRows`), indented by depth, so `useVirtualRows`' one-row-height window applies to it.
- The working tree's stacked view (#793, the `working-tree-diff-layout` preference in
  `lib/diffLayoutPreference.ts`) renders one `UncommittedFileViewer` per listed file, in its own
  scroller under the file list. A viewer renders its body and fetches its diff only once it is
  within 400 px of the stack's view (`useNearView`, an `IntersectionObserver` with the stack as
  its root: with the viewport as root the inner scroller would clip the section before the
  margin applies). A rendered diff stays rendered; a refresh refetches only the diffs near the
  view, and the others when they come back with a changed version or options. Sections aren't
  windowed (each one's height is its diff's), so the stack holds `STACK_PAGE` (100) files at a
  time, more with "Show N more" or a file picked further down the list, and each viewer is a
  `stableMemo` so a key in the list doesn't re-render every loaded diff.

## External tools

- Each host launches tools its own way. The desktop app spawns programs from Rust
  (`commands/tools.rs`). The VSCode extension host answers the five launch methods with VSCode
  APIs (`vscode.open`, `vscode.diff`, `_open.mergeEditor`, `createTerminal`, `revealFileInOS`),
  and they never reach the sidecar.
- `git-core::process` (shared with hooks) splits editor/terminal command lines itself (POSIX or
  `CommandLineToArgvW` rules, no expansion) and never uses a shell for them; `{file}`, `{line}`
  and `{dir}` are replaced inside each word after splitting. Programs are resolved to absolute
  paths through absolute `PATH` entries only, so nothing in the work tree or the current
  directory can shadow them, and every path handed to a program is absolute (it can't be read
  as an option).
- Paths from IPC go through `launch::resolve_in_workdir` (no empty, absolute, `.`/`..`, root
  or prefix components; no `:` on Windows), and tool side paths are refused when a directory on
  the way is a symlink out of the work tree.
- With no editor configured, `launch::prepare_editor` refuses files the OS would run rather than
  open (by extension per OS, execute bit, `#!`/ELF/PE/Mach-O magic, and the same checks on a
  symlink's target) before calling `tauri_plugin_opener::open_path`.
- `git-core::tools` resolves `diff.tool`/`merge.tool` from **trusted config levels only**
  (system, XDG, global): a repository's own `.git/config` (and its includes) can neither pick a
  tool nor change its `cmd`, `path` or `trustExitCode`, and is reported as ignored. This is
  deliberately stricter than hooks (`git-core::hooks`), which keep git's behaviour and honour
  a repository-level `core.hooksPath`: running a repository's hooks is part of what git does on
  every commit, while a click on "Open in diff tool" must never run something the repository
  chose. A
  `difftool.<name>.cmd`/`mergetool.<name>.cmd` runs as `sh -c` with `LOCAL`/`REMOTE`/`MERGED`/
  `BASE` as environment variables, exactly as git runs it, so no path is ever spliced into
  shell text. On Windows, `sh` is Git for Windows' `sh.exe`; without it, the cmd is split and
  expanded directly. Presets are argv templates run without a shell.
- The repo worker only prepares a tool launch: it resolves config and writes the
  `LOCAL`/`REMOTE`/`BASE` files into a fresh `browsitory-tool-*` directory in the temp dir
  (random name, 0700, files created `O_EXCL` with sanitized names). The Tauri command spawns the
  tool and, for the merge tool, awaits its exit on the async runtime (`tokio::process`, #224),
  so a tool window that stays open for hours never blocks the repo's command queue nor holds a
  thread. Stale directories are swept after 24 hours,
  except one whose tool is still running (#129): the spawned tool's PID is written to
  `.browsitory-tool.pid` in its directory, and the sweep keeps the directory while that process
  is alive (`process::process_alive`), even after Browsitory has quit. A PID file rather than
  touching the directory while the tool runs, because tools are detached and outlive the app,
  which would stop touching. A reused PID only keeps a directory longer.
- VSCode reads historical file contents through the `browsitory-file:` content provider, which
  calls the sidecar's internal `read_file_version`. No temp files are needed there. VSCode keeps
  an open virtual document until the provider's `onDidChange` names its URI, and the URI of a
  `Head`, `Index` or `Stage` version stays the same when the repository changes (#1132): the host
  fires it for each such open document on a `repoWatch` `Changed`, an `operationLog`
  notification (sent once the webview showed the operation log) and every
  `open_diff_tool`/`open_merge_tool`. A commit's versions never change. Before
  opening VSCode's merge editor the host calls the internal `check_merge_target`, the same
  guards `prepare_merge_tool` applies (text conflict, no symlink/submodule, work tree file
  inside the tree).
- Side files and `read_file_version` hold a blob as checkout writes it (#130): git2 0.21
  doesn't wrap `git_blob_filter`, so `tools::checkout_contents` declares it against the linked
  libgit2 (as `index_refresh` does `git_index_set_caps`). That applies libgit2's built-in
  filters, CRLF/eol (`core.autocrlf`, `core.eol`, `text`/`eol` attributes) and `ident`;
  libgit2 runs no external filter driver (Git LFS shows its pointer). Binary blobs are returned
  as stored. libgit2 caches `core.autocrlf` and its other core settings (`core.eol`,
  `core.safecrlf`, `core.filemode`, `core.symlinks`, `core.ignorecase`, …) per open repository
  and forgets them only when that repository's config object writes; the worker makes it read
  them again before each command (`repo::reload_core_settings`, #904), so a `git config` run in
  a terminal counts from the next command on (staging, status, side files). It sets an empty
  config and then the repository's own again: that clears the cache and keeps the config
  object, whose file backends reread a changed file by themselves. For a p4merge add/add conflict,
  `prepare_merge_tool` writes git's virtual base (`create_virtual_base`, #159).
- A commit's file tree (#446, `git-core::tree`): `get_commit_tree` lists one folder per call
  (the frontend loads folders as they open) or, with a filter, walks the whole tree for matching
  paths (at most `MAX_TREE_MATCHES`). `get_file_at_commit` sends text, or a sniffed image's
  bytes, up to `MAX_VIEW_BYTES` (judged from the object header), otherwise only the size.
  "Save as…" writes the raw blob (like `git show`) to a path the host's own save dialog picked:
  the Tauri command shows the dialog and then calls the worker; in VSCode the native
  `save_file_version` shows VSCode's dialog and calls the host-only sidecar method
  `write_file_version`, so the webview never names a destination. `restore_file_version` is a
  forced checkout of one path from the commit's tree with the index left alone, behind the same
  symlink and folder guards as a discard, and records a `Full` undo entry refused while the
  state lock stays busy (a discard). `restore_stash_file` (#1396) is the same for a stash's file
  (`git restore --source=stash@{n}`); an untracked one comes from the stash's third parent and is
  refused when anything is at its path. Applying a stash's file or hunk needs no command of its
  own: it is `apply_commit_change` on the stash commit, whose first parent is the commit it was
  made on (`git diff stash@{n}^1 stash@{n} -- <path> | git apply`).
- Runnable-file refusal checks one extension list on every OS (Wine runs Windows installers and
  shortcuts from `xdg-open`/`open`) plus content sniffing (`#!`, ELF, PE, Mach-O, OLE except
  old Office documents, and freedesktop launchers: shared-mime-info's x-desktop magics,
  `[Desktop Entry]` starting within the first 33 bytes, or `[Desktop Action`,
  `[KDE Desktop Entry]`, `# Config File` / `# KDE Config File` at offset 0; or a strict key file
  as GLib parses one (after comments, the first line a group header, then only group headers
  and `key=value` lines) with a `[Desktop Entry]`, `[KDE Desktop Entry]` or `[Desktop Action …]`
  group. Any other line ends the scan as "not a launcher", so a README quoting a launcher in a
  code block stays a document; a strict key file still undecided after 64 KiB counts as
  runnable; #165). The launcher sniff runs on Linux only (macOS and Windows have no
  `.desktop` launchers) and not for a name whose raw extension is in `DOCUMENT_EXTENSIONS`
  (`txt`, `md`, `json`, … each with a shared-mime-info glob already in 1.15, checked against
  `/usr/share/mime/globs2` on Linux CI): GLib never types a named file as a launcher from its
  contents and Qt sniffs only when no glob matches, so the glob wins before any magic. A link
  skips it only when both its name and its target's name are documents (Qt types a link by its
  name and its target's contents; #201). `.desktop` and `.kdelnk`
  are runnable by name. The head is read through the opened handle (`O_NONBLOCK | O_NOFOLLOW` on
  Unix, the type checked on the handle after a `symlink_metadata` pre-check, so a device node is
  never opened), so a FIFO swapped in after a check can't block. Mark resolved refuses a FIFO,
  socket or device in the conflicted path, then reads the file once through
  `worktree_guard::read_beneath` (no link followed, a FIFO never opened), checks those bytes for
  markers and stages exactly them: a file's blob through `blob_writer` with the path as hint (the
  same clean filters as `add_path`, also for a link kept as a file when `core.symlinks` is off),
  a link's target as is, then `Index::remove_path` (which moves the conflict stages to REUC, as
  `add_path` does) and `Index::add`. The entry carries the stat data (`FileStat`) of the
  descriptor the bytes were read from, taken before reading, so status trusts it like any entry
  `git add` wrote. Its device is `st_dev`, as the git CLI records it (libgit2 records
  `st_rdev`). libgit2's status never compares the device; git compares the device number only
  if it was compiled to use it and `core.checkStat` isn't `minimal` (its `core.checkStat`
  docs), and then `st_dev` matches. A link's entry carries the link's own stat data (`lstat`,
  taken before its target is read); on Windows that is zeroed, so status reads the link again
  on each refresh there (#225). With `core.filemode`/`core.symlinks` off the mode
  comes from stage 0, else 2, 3, 1, as libgit2's `index_existing_and_best`. libgit2's
  `add_path` would `lstat` and open the path a second time, following a link and blocking on a
  FIFO swapped in meanwhile (#199).
  A file or link it can't open is `MergeError::Unreadable`. A path that read as absent is
  judged again with `worktree_guard::probe_beneath`, through held folders, never by path:
  missing (the deletion is staged), beyond a link, a FIFO, or a folder, which it holds open
  (`HeldFolder`, with every folder above it up to the work tree root). A held folder is never
  reopened by path (#213): reads below it walk from its handle like `read_beneath`, each capped
  (4 KiB for `.git`, HEAD, `commondir` and a loose ref, 64 MiB for `packed-refs`), and
  `HeldFolder::resolve` follows a `gitdir:` or `commondir` one component at a time from held
  handles: a name is opened in the folder held before it (never a link), and `..` is the held
  folder above (physical, never applied to the path's text).

  The rule is simple: nothing outside the work tree is opened or looked up. Inside it,
  everything goes through held handles. A `gitdir:` or `commondir` is used only when it stays in
  the work tree:
  - a relative path whose `..` never climbs above the work tree root (a submodule's
    `../.git/modules/x`, a linked worktree's `commondir` of `../..` inside `.git`);
  - an absolute path below the work tree root exactly as it was opened, compared by component
    (so `/a/bc` is not inside `/a/b`); the rest is resolved from the held root the same way.

  Everything else is `NotStagedReason::GitFolderOutside`. Its message says the git folder is
  outside the work tree or at a path Browsitory can't match to it, and to stage the folder with
  `git add <path>` in a terminal. That covers:
  - an absolute path elsewhere, including Windows network shares and devices;
  - another spelling of the work tree (a symlinked or case-folded one, `\\?\`, an 8.3 name).
    git writes a linked worktree's `gitdir:` as an absolute real path, so a work tree opened
    through a link (macOS `/var` for `/private/var`) or under a short name lands here;
  - a relative path that climbs out of the work tree, even to come back in (git 2.48's
    `worktree.useRelativePaths` for a main repository outside);
  - a linked worktree of a repository outside (libgit2 and older git write absolute paths).

  A path with more than 64 names (normal components; `/`, a prefix, `.` and `..` don't count)
  is refused unopened as well.

  A nested repository is staged as a gitlink (`Index::add`, mode 160000) to the commit its
  HEAD names: `.git` (a folder, or a `gitdir:` file), HEAD, then a loose ref or `packed-refs`
  (in `commondir` for a linked worktree), symbolic refs followed as deep as git does
  (`SYMREF_MAXDEPTH`). A ref name is used only if git's `check_refname_format` would accept
  it, so `:` never reaches a Windows path (an NTFS alternate data stream). Otherwise it is
  `MergeError::FolderNotStaged` with a reason:
  - no repository: a plain folder, `.git` a link, or its `gitdir:` missing, a link or a file;
  - no commit: the branch is absent both as a loose ref and from `packed-refs`;
  - main repository missing: a linked worktree whose `commondir` names a folder that doesn't
    exist. git writes `commondir` as `../..` inside the git folder, so this only happens when
    it was edited; a moved main repository shows up as a missing `gitdir:` (no repository) or
    one outside the work tree instead;
  - git folder outside the work tree, as above;
  - a format it can't read: SHA-256 ids, reftable, a HEAD on a per-worktree ref, a ref name
    git refuses, a malformed or oversized file, a ref that exists but isn't a regular file (a
    link, folder or FIFO, or a link on the way to it), a `packed-refs` that isn't a regular
    file, a `commondir` that is a link or a file, or a path that is too deep.

  The messages for no repository, a git folder outside, a missing main repository and an
  unreadable format all end by saying to stage the folder with `git add <path>` in a terminal.

  `git add` stages a deletion when a folder on the way is a file, at any depth; so does Mark
  resolved (git twin tests). Discard file, hunk or lines below such a file names it
  (`StageError::FolderIsNowAFile`) and writes nothing; staging lines there only changes the
  index.
- Work tree paths come from `WorkerHandle::workdir()` (captured at spawn), never from the raw
  repo path, which may be a subdirectory (`Repository::discover`).

## User commands

User-defined commands (epic #897) are programs the user adds to menus and the palette.

- Stored only in the app's config (`config::user_commands`): app-wide as `[[user_commands]]`,
  per repository as `[[repo_user_commands]]` keyed by the repository path the frontend opened.
  Nothing is read from inside a repository, so a cloned repository can't define a command
  (owner decision on #893). `set_user_commands` replaces one list at once and refuses it,
  storing nothing, when a command doesn't parse; a blank or repeated id gets a new one. A
  command written by hand without an id is listed as `global-<n>` / `repository-<n>`.
- `git-core::user_command` parses a command line: `process::split_command_line` first (the
  platform's quoting rules, never a shell), then `${repo}`, `${commit}`, `${shortCommit}`,
  `${branch}`, `${ref}`, `${path}` and `${paths}` inside each word, so a value can't add,
  split or quote arguments. `${paths}` must be a word of its own and becomes one argument per
  path. `$${` is a literal `${`; an unknown name is an error. The working directory is one word
  (blank: the repository root) and can't use `${paths}`.
- The wire `UserCommand` carries the variables a command uses (computed when listed), so the
  frontend can tell where it can run, and `problem` for a hand-written one that doesn't parse.
  `check_user_command` ("Test" in Preferences) returns the words as split and the program's
  `find_program` result without running anything.
- Running (#894): `run_user_command` names a stored command by id, never a command line, so a
  caller (the VSCode webview included) can only run what the user defined. The repository's own
  commands are searched first, then the app-wide ones. `repo_service::user_commands::prepare`
  fills the variables on the worker's read lane (`UserCommandValues`, `user_command::values`):
  a commit id must be hex and in the repository (`${shortCommit}` is libgit2's `short_id`, so
  `core.abbrev` applies), a branch must exist as `refs/heads/…` or `refs/remotes/…` and also
  fills `${ref}`, a ref must exist, a branch or ref fills `${commit}` with its tip when no commit
  is given, and every path goes through `launch::resolve_in_workdir`. `${path}` needs exactly one
  path. `execute` then runs it off the worker (the Tauri blocking pool with no gate held; the
  sidecar runs it on a thread of its own, in no lane, #221), so a long command never holds up
  the repository.
- `user_command::run` resolves the program with `find_program` (absolute `PATH` entries,
  `PATHEXT` on Windows; a relative path such as `./x` is never run, `${repo}/x` is absolute) and
  runs it through `process::run_captured`, as hooks run: stdin closed, stdout and stderr
  through one pipe with the last `OUTPUT_LIMIT` (256 KiB) kept, its own session and process
  group on Unix and a job object with no console window on Windows, killed with everything it
  started on cancel or after `RUN_TIMEOUT` (30 minutes). The repository-pinning `GIT_*`
  variables are removed. A non-zero exit is an answer, not an error. `cancel_user_command`
  marks the caller's run id in a process-wide registry the run polls; an id that isn't running
  is ignored.
- Each run that starts is an operation log entry (`execute`, outside the worker, so not through
  `journal::describe`): "Run command" with the command's name as target, the program it ran
  (collected with `record_runs` around `user_command::run`), and `Succeeded`, `Failed` (with
  "Exited with code N.", a time-out, or why it couldn't start) or `Cancelled`. A run refused while
  being prepared (gone, a value missing, a path outside) logs nothing. Its Run again
  (`Rerun::UserCommand`, #890) keeps the command's id and the selection it ran on; the frontend
  runs it like the menu item (`useUserCommandRunner`), so only a command still defined runs, and
  its variables are filled anew from that selection.
- Menus and palette (#895): `RepoWorkspace` loads the commands (`useUserCommands`, which reloads
  when Preferences saves) and runs them through `useUserCommandRunner` (confirmation, the output
  dialog with Stop, toasts, the refresh). The graph, branch and tag menus take them as props or
  from `UserCommandsContext`, the file menus from the context only.
  `lib/userCommands.ts` decides, from the variables the backend listed, whether a command can run
  on a selection, mirroring what `user_command::values` fills (a branch or ref also gives a
  commit). The repository tab menu lives in `App`: it loads the tab's commands when it opens and
  hands a pick to that tab's workspace through `requestUserCommand` (like a history request),
  which runs it with the current branch.
- VS Code (#896, owner decision): in an untrusted workspace no user command runs. The extension
  host answers `run_user_command` with an error there before it reaches the sidecar, reading
  `vscode.workspace.isTrusted` on each request, and answers the native `user_commands_blocked`
  with the reason (`RepoClient.userCommandsBlocked`; the desktop app answers `null` without a
  call). The workspace then leaves the commands out of the menus (`UserCommandsContext` is
  `null`) and the palette lists them as unavailable with that reason. Editing them in
  Preferences stays possible. `extension/package.json` declares
  `capabilities.untrustedWorkspaces: { supported: "limited" }` (#1469), so VSCode runs the
  extension in Restricted Mode, where this check is what withholds the commands; without the
  declaration VSCode disabled the extension there. Its two settings run nothing, so no
  `restrictedConfigurations`. Hooks don't run in Restricted Mode either: the worker refuses an
  operation that would run one (see "Trust boundary"). `virtualWorkspaces` is `false`: a virtual
  workspace (`vscode-vfs:`) has no files on disk for libgit2. The VSIX smoke test
  (`runVsixSmoke.ts`) runs the installed package in Restricted Mode, since VSCode never disables
  a development extension for Workspace Trust; it starts VSCode itself (`runVSCodeTests`),
  because test-electron's `runTests` always passes `--disable-workspace-trust`.

## Fetch all

- `git-core::remote::fetch_all` fetches every remote in `repo.remotes()` order under one
  operation id (`TransferOperation::FetchAll`), building each remote's credential provider
  through a `credentials_for` callback. It leaves out a remote `git fetch --all` skips (#1408):
  `remote.<name>.skipFetchAll` or `skipDefaultUpdate`, one flag in git, the last key deciding. A failing remote is recorded, not fatal; a cancel stops
  the loop.
- The worker turns each failure into `TransferEvent::RemoteFailed` (wire: phase `RemoteFailed`
  plus `remoteName`) before `Completed`, which fails only when no remote succeeded.
- `prune: Option<bool>`: `None` is `FetchPrune::Unspecified`, so libgit2 applies
  `remote.<name>.prune` then `fetch.prune` itself. The UI's Prune toggle is a per-repo
  `localStorage` preference; unset, every fetch sends `null`.
- **Fetch automatically (#440).** The app-wide interval is `[fetch] auto_fetch_minutes` in
  `config.toml` (0 = off, the default; `get_fetch_settings`/`set_fetch_settings`); a
  repository's override is a `localStorage` preference like Prune (`lib/autoFetch.ts`). The
  frontend schedules it (`state/useAutoFetch.ts`, active tab only) and calls
  `backgroundFetch`, which is `fetch_all` reported as `TransferOperation::BackgroundFetch`
  (`RemoteFailed` carries the operation too), so the tab's transfer session
  (`lib/transferSession.ts`) never shows or adopts it. `WorkerHandle::background_fetch` starts
  nothing and answers `null` while the worker's `CancelRegistry` knows any operation
  (`allocate_if_idle`: a fetch, pull, push, commit, merge, … queued or running), so it never
  overlaps another fetch or a mutation from any tab or spelling. The frontend waits while its own action runs or the host is hidden
  (`ipc/hostVisibility.ts`: the page's `visibilitychange`, plus the VSCode panel's
  `onDidChangeViewState`, posted by the extension host as a `panelVisibility` notification), and
  cancels a running background fetch when the user starts an action. Fetches never prompt for
  credentials (the provider only reads the OS store and the SSH agent), but reading the OS store
  can make the OS prompt (a locked keyring; macOS for an unsigned build). So a background fetch
  uses `RemoteCredentialProvider::without_prompt`: a token held in the process-wide
  `CredentialSession` (from a read or save this session), else the store only once something the
  user did read or wrote it successfully, else the remote fails as `MissingCredential` without
  touching the store. A remote failing with
  `MissingCredential`, `CredentialStoreFailure` or `SshAgentFailure` is named once per session
  in a toast. Like every fetch it records no undo entry.
- **git's credential helpers back the provider (#1464).** Every HTTP(S) transfer (fetch, push,
  clone and its remote-HEAD connection, a submodule's fetch) wraps its provider in
  `credential_helper::WithHelpers` (`remote::with_helpers`; not twice when a transfer runs inside
  another, `CredentialProvider::asks_helpers`). It asks the provider first; only its
  `MISSING_CREDENTIAL_ERROR` (no profile, or an `HttpsToken` profile without a saved token)
  falls through to the helpers of the user's levels (see "Trust boundary"), run as git's
  `credential_do` runs them (`sh -c`, from the home folder, `REPO_PINNING_ENV` removed) until one
  completes user name and password. The transfer calls `CredentialProvider::accepted` once its
  connection succeeded: the helpers' credential goes to every helper with `store` and serves a
  later connection to the same URL (the single-branch clone's second one) without asking again.
  libgit2 asking again for a URL whose credential wasn't accepted is the server's refusal:
  `erase`, then `MISSING_CREDENTIAL_ERROR`. A transfer without the hook (a submodule's fetch)
  stores on `Drop` what was never refused. Inside `ssh_program::NoPrompts` (the background
  fetch) only helpers that ran for a user's transfer in this process are asked
  (`ran_for_the_user`), with `GIT_TERMINAL_PROMPT=0`, `GCM_INTERACTIVE=never` and a 30 s limit
  (5 minutes otherwise, for a browser sign-in). Pinned against `git fetch`'s helper calls in
  `tests/credential_helpers.rs`.
- **Whether an HTTPS credential is saved follows the same rule (#1031).** The Credentials
  dialog asks `hasHttpsCredential` when it opens and again after a Forget, and shows "Forget
  HTTPS credential" from the answer. `remote::has_https` looks for exactly the key
  `forget_https` deletes (the `HttpsToken` profile's username under the fetch URL without user
  information; any other profile answers `false`), and `CredentialService::has_https` answers
  `true` from a token the `CredentialSession` holds, asks the store (`CredentialStore::exists`,
  which the keyring store answers with `get_credential`, without the secret) only once
  `store_used`, and otherwise answers `null` without touching it; a store error is `null` too.
  The answer is never held and never carries the token. `null` leaves the dialog to its old
  guess (HTTPS mode with a username). Not a `RemoteInfo` field: the remote list refreshes
  often, and the store is asked only for an open dialog. It runs on the main lane (`free`),
  where the credential service lives.
- **No transfer holds the worker past a cancel while it connects or stalls (#462, #547,
  #1064).** A fetch or push blocked connecting, or whose connection went silent after
  connecting, calls no libgit2 callback, so the `CancelRegistry` side channel can't reach it.
  libgit2's connect timeout is process-wide and left alone; its server (read/write) timeout is
  set once at startup (see "Process-wide libgit2 settings"). Fetch, Fetch all, the background
  fetch, Pull's fetch and every push-shaped command
  (push, Push to…, force push, Push tags, delete remote branch/tag) therefore run their git-core
  call on a helper thread with its own `Repository` and credential provider while the worker
  polls it (`worker/transfer_thread.rs`). git-core connects first (`connect_auth`; the fetch or
  push then reuses the connection) and asks `TransferReporter::connected` before downloading,
  sending, running `pre-push` or writing anything, then `TransferReporter::writing` before it
  writes what other commands see: a fetch after `download` (it runs libgit2's
  `git_remote_fetch` step by step: `download`, `disconnect`, then `update_tips` with the same
  reflog message and `FETCH_HEAD`, `prune` per `remote.<name>.prune`/`fetch.prune`, and last
  git 2.48's `refs/remotes/<remote>/HEAD` from the branch the connection's advertised HEAD names,
  per `followRemoteHEAD` with git's reflog entry `fetch`, which libgit2 writes for no symbolic
  ref but `HEAD`; `warn`'s note goes through `TransferReporter::note` into the operation log,
  #1437), a push
  right after connecting (its one `Remote::push` call sends, runs `pre-push` and writes
  tracking refs). The phase (`Connecting` → `Transferring` → `Writing`, or `Abandoned`) changes
  under one lock. While the helper is still connecting, the
  worker gives up on it on a cancel (the transfer ends `Cancelled` at once) or, for the
  background fetch only, after `BACKGROUND_CONNECT_LIMIT` (30 s). Once it connected, the worker
  gives up on it when the user's cancel goes unanswered for `STALLED_CANCEL_GRACE` (2 s): a
  transfer still receiving answers it at its next callback and ends by itself, so only a
  stalled one is abandoned, and a background fetch the user's action cancels leaves no helper
  behind while data flows. Giving up marks the transfer abandoned, so `connected` and
  `writing` answer `false` and the helper, when its socket fails (the server timeout or the
  OS), writes nothing; a fetch may have renamed a downloaded pack into place, which no ref
  names. Once a transfer writes the worker waits for it: a push is never given up on after it
  connected (#185's rule: it may land however it ends), so a push that stalls holds the worker
  until the server timeout, and over WinHTTP until the OS gives up. Otherwise the worker always
  waits for the helper, so a helper's writes never overlap
  another command; Pull's fast-forward and `post-merge` run on the worker after it. Helpers
  report progress through the worker (stamped with the operation's ID), never through the
  caller's event channel, so an abandoned one keeps no listener open. Manual Fetch all and the
  background fetch share one loop (`worker/fetch_all.rs`). A remote whose connect failed at the
  network level (`RemoteError::Unreachable`: the host didn't resolve or accept the connection)
  or ran out of time is skipped by later background fetches for twice the interval, doubling up
  to an hour (`Memory`; `backgroundFetch` passes the interval); a remote whose abandoned helper
  still waits is skipped too, so at most one per remote lingers. A skipped remote is a quiet
  `RemoteFailed` (`TransferFailed`). A fetch that connects, manual or background, ends the
  backoff.
- **Clone answers a cancel within `STALLED_CANCEL_GRACE` (#1159).** A clone has no worker
  (`repo_service::clone`), but the same stall applies: connecting, the server's "Counting
  objects" phase of a big repository, or a connection gone silent call no libgit2 callback. The
  clone runs on a helper thread; the caller's thread waits for it, polling, passes its progress
  on, and gives up when the cancel goes unanswered for `STALLED_CANCEL_GRACE`, answering
  `Cancelled`. The abandoned helper fails as cancelled once its socket fails and removes the
  destination as any failed clone does; a clone that completes after the caller gave up is
  removed too: git-core asks `TransferReporter::clone_complete` before handing it over, and the
  phase (`Running` → `Complete`, or `Abandoned`) changes under one lock. The token typed in the
  dialog is saved on the helper, only for a clone handed over.
- **Transfer progress is passed on at a bounded rate (#1496).** libgit2 reports progress about
  once per object received or indexed and once per file checked out (1.4 million callbacks for
  a 1-million-object clone). The worker's and the clone's wait loops pass their helper's reports
  through `repo_service::progress_throttle::ProgressThrottle`: within one phase at most one per
  100 ms, the latest; the first report of a phase, every report carrying the remote's own
  message, and the last one before the operation ends always go out, so both transports (the
  Tauri `transfer-progress` event, the sidecar's progress notifications) see a bounded stream
  that ends with the final counts. The frontend does the same per render
  (`lib/progressThrottle.ts`, used by `useRemoteTransferActions` and `CloneDialog`): each IPC
  event is its own task, so React would otherwise render once per event.
- Push and force push of the current branch go where `git-core::remote::push_target` resolves
  from `push.default` (unset = `simple`): `upstream`/`tracking` push to the upstream's branch,
  `current` to the local name, `simple`/`matching` only when the names match, `nothing` never.
  An undecided target is `PushTarget::NeedsChoice`: the backend refuses before connecting and the
  UI opens "Push to…" instead (`UpstreamInfo.push_branch` = null). The force-push lease reads the
  same target's tracking ref, and the UI only offers "Force push (with lease)" after a rejected
  push whose target equals that resolution.
- **Force push as shown (#1493).** The confirmation reads `get_force_push_preview`
  (`git_core::force_push::force_push_preview`): per destination, the tracking tip (the lease) and
  the commits it loses, split into `rewritten` (reachable from the local branch's reflog: earlier
  versions of your commits) and `foreign`. Confirming sends those tips as `leases`;
  `force_push_current_branch` refuses before any transfer (`check_shown`) when a tracking tip
  moved since (`LeaseMovedSinceShown`: a fetch landed while the dialog was open) or when the tip
  was never on the local branch (`NotIntegrated`, git's `--force-if-includes`, always on: the
  tip is reachable from a reflog entry newer than the tracking ref's last reflog entry, as git's
  `is_reachable_in_reflog`, or from the branch). The UI keeps **Force push** off while there are
  `foreign` commits. A pre-push hook retry reuses the same leases.
- **The push remote (#1295).** `UpstreamInfo.push_remote` is git's `@{push}` remote:
  `branch.<name>.pushRemote`, else `remote.pushDefault`, else the upstream's remote, and
  `push_branch` is resolved against it (another remote than the upstream's: `simple` acts like
  `current`). Every Push entry point in the UI pushes there (`lib/pushTarget.ts`'s
  `defaultPushRemote`). With `push.autoSetupRemote` and no upstream, `push_current_branch` pushes
  under the local name and sets the upstream (`push.default` `simple`, `current`, and `upstream`
  on the default remote, as `git push`), and `HeadInfo.auto_push_remote` names git's push remote
  (pushRemote, pushDefault, the only remote, else `origin`) so Push needs no dialog (#1296).
- **Push up to a commit (#1398), Push notes (#1377).** `remote::push_commit` sends
  `<full id>:<destination>`, the destinations those Push resolves for the current branch
  (`remote.<name>.push` refs with any `+` dropped, else `push.default`'s branch) or
  `refs/heads/<branch>` named in "Push to…"; `push_notes` sends `<notes ref>:<notes ref>`
  (`notes::editable_notes_ref`), `RemoteError::NoNotes` without one. Both go through `push_refs`
  (never forced, `pre-push` with the source as given, libgit2 moving the remote-tracking ref)
  as transfers of their own (`TransferOperation::PushCommit`/`PushNotes`, worker commands
  `PushCommit`/`PushNotes`, Run again). Compared with git in `tests/push_commit_notes.rs`. The
  frontend offers Push up to here only on commits it finds on HEAD and not on the upstream's
  tracking tip in the loaded graph (`lib/commitRelation.ts`).
- **Sync (#1392)** is chained in the frontend (`useRemoteTransferActions.syncCurrentBranch`):
  the pull, then, after a refresh, `getCurrentUpstream`'s ahead count decides the push to the
  push remote (`pushCurrentBranch` with the push subject's `sync`). A diverged pull goes on
  through `PendingPullPrompt`; `useAppState`'s `mergePull`/`rebasePull` report back
  (`continueSync`): a finished rebase or a fast-forward pushes, a merge left to commit, a
  conflict, a failure or Cancel (`cancelPendingPull`) sets `syncNotice` instead. Two worker
  commands, two log entries, each with its own Cancel.
- **Edit remote and `insteadOf` (#1378).** `update_remote_urls` keeps a URL sent back equal to
  its listed form (`listed_url` of the URL libgit2 loaded, `insteadOf` and hidden user
  information applied) and writes only a changed one.
- **A new branch's upstream (#1359).** `create_branch_only` and `create_branch` call
  `branch_tracking::set_up` right after `repo.branch`, as git's `setup_tracking`: the start point
  counts when `dwim` resolves it to a local branch or to a remote-tracking ref some remote's fetch
  refspec maps (`rtransform` gives the remote's branch); `branch.autoSetupMerge` (`true`,
  `always`, `simple`, `inherit`, `false`) and `branch.autoSetupRebase` decide `.remote`,
  `.merge` (several for `inherit`) and `.rebase = true`, written to the repository's own config.
  The frontend's remote **Switch to** no longer sets the upstream itself. Compared with `git
  branch`/`git switch -c` in `tests/branch_tracking.rs`.
- **`push.followTags` (#1296).** After connecting, `push_refs` lists the remote's refs and adds a
  refspec for each annotated local tag the remote lacks whose commit a pushed ref reaches
  (`followed_tags`), for branch pushes only.
- **Proxy and TLS (#1294).** Every connect, fetch, push, clone and submodule fetch passes
  `network::proxy_options()` (in libgit2's lookup order: `remote.<name>.proxy`,
  `http.<url>.proxy`, `http.proxy`, then the proxy environment variables, found by
  `network::proxy_with` and always given as an explicit URL, never `ProxyOptions::auto`, whose
  lookup would read the repository's config) and `network::TlsSettings` (`http.sslVerify`,
  `http.sslCAInfo`, `http.sslCAPath`, with git's `GIT_SSL_*` overrides). Both read the config's
  user levels only (`network::UserLevels`, see "Trust boundary"): `verify` off installs a certificate callback that accepts any X.509
  certificate; the CA file and folder go into libgit2's OpenSSL store
  (`git2::opts::set_ssl_cert_file`/`_dir`), which is process-wide and only adds, so they are
  trusted besides the system's CAs until the app quits, and only where libgit2 uses OpenSSL
  (Linux and other non-macOS Unix). libgit2 1.9 tunnels only `https://` through a proxy; a plain
  `http://` remote's requests go straight to its host, in the proxy's request form
  (`httpclient.c`'s `http_client_connect`). So before connecting, every fetch, push, clone and
  submodule fetch asks `network::refuse_plain_http_through_proxy` (#1312), which repeats
  libgit2's lookup (`git_remote__http_proxy`: the settings in its order, an empty value meaning
  no proxy, then `http_proxy`/`HTTP_PROXY` unless `no_proxy` matches as libgit2's untrimmed
  `matches_pattern` does) for a plain `http://` URL and refuses with `PLAIN_HTTP_PROXY_ERROR`
  (`TransferErrorKind::ProxyUnsupported`) when a proxy applies: nothing goes around the proxy.
  Not on Windows, where libgit2's HTTP is WinHTTP, which proxies `http://` itself. A real fix is
  libgit2's (connect to the proxy for `http://` too); a custom socket stream can't do it, since
  libssh2's transport takes any registered stream for libgit2's own socket stream.
- **Extra HTTP headers (#1405).** `network::extra_headers` collects `http.extraHeader` and the
  matching `http.<url>.extraHeader` values for the remote's URL (the push URL for a push) as
  git's `http.c` does with `urlmatch_config_entry`: config order, an entry less specific than
  one counted before skipped (host length, then path length, then user, `cmp_matches`), an
  empty value clearing the list. libgit2 refuses a whole transfer over a header it can't send,
  quoting it (a credential) in its error, so those (`validate_custom_headers`'s rules) are left
  out first. Every fetch, push, clone and submodule fetch passes them as `custom_headers`; the
  connects before them go through `network::connect`, which calls `git_remote_connect` with the
  headers, since git2 0.21's `connect_auth` passes none. A clone reads the user's config, a
  submodule fetch the submodule's. Compared with `git fetch` against `test_support::HttpGitServer`
  (`git http-backend` behind a header check) in `tests/transfer_extra_header.rs` and
  `tests/clone_extra_header.rs`.
  `core.sshCommand` stays unread (#1307).

## Shallow history (#1319)

- `clone::CloneOptions { depth, single_branch }`. A depth goes into libgit2's
  `FetchOptions::depth`; libgit2's local transport (plain paths and `file://`) refuses any depth,
  so such a clone fails up front with `CloneError::ShallowNeedsServer`. Single branch: the
  remote is created with `+refs/heads/<b>:refs/remotes/<remote>/<b>` (`RepoBuilder::remote_create`,
  which every clone uses since #1443 to name the remote after `clone.defaultRemoteName` from the
  user's config: libgit2 always says `origin`, also in the checked-out branch's
  `branch.<name>.remote`, which the clone then corrects);
  without a named branch, a connection of its own (the clone's credentials, TLS and proxy, after
  the plain-http proxy refusal) asks the remote's `HEAD` first. libgit2's clone fetches every tag
  when there is no depth, so a single-branch clone then deletes the tags outside the branch's
  history (`git clone --single-branch` keeps those); with a depth it follows tags as git does,
  and a depth over every branch asks for all tags, as `git clone --depth --no-single-branch`.
- `remote::fetch_history(HistoryFetch)` goes through `fetch_with` (so the proxy refusal, TLS,
  `pruneTags` and the reporter seams stay one path) with a depth: `Unshallow` is libgit2's
  `i32::MAX`; `Deepen(n)` is the current depth plus `n`, since libgit2 sends only `deepen <n>`
  from the tips (no `deepen-relative`). The current depth is read from the commit objects and
  `.git/shallow`, not `Commit::parents`: libgit2 keeps the commits a `Repository` parsed with the
  parents they had before a deepening. A repository that isn't shallow gets a plain fetch (a
  depth would make it shallow). `AllBranches` replaces the remote's fetch refspecs with
  `+refs/heads/*:refs/remotes/<remote>/*` (`git remote set-branches '*'`), then fetches.
- The worker runs it as `Command::FetchRemote { history: Some(..) }` (a Fetch for progress,
  cancel and the transfer panel; logged as "Fetch more history"/"Fetch full history"/"Fetch all
  branches", without Run again) and then opens its repository again, for the same parsed-commit
  cache.
- `GraphCommit.shallow`, `BlameLine.boundary` (git blame's `boundary`) and `HeadInfo.shallow`
  come from `.git/shallow` (`graph::shallow_commits`). The badge cache keys on the shallow file,
  and `graph_refresh_cached` sends a whole first page when the shallow or graft file changed since
  the loaded rows (their parents and marks would be stale). `RemoteInfo.single_branch`: the remote
  has fetch refspecs and none takes `refs/heads/*`.

## Repository formats and partial clones (#1472)

libgit2 1.9 opens only repositories with format version 0 or 1 and the extensions it knows
(`noop`, `objectformat` with SHA-1 alone in our build, `worktreeconfig`, `preciousobjects`,
`relativeworktrees`); anything else fails in `git_repository_open` with its own text
("unsupported extension name extensions.refstorage"). Reftable and SHA-256 support aren't there,
so `repo::open` doesn't try: when libgit2's open fails with an error of class `Repository`,
`repo_format::diagnose` finds the git folder again (`Repository::discover_path`, which checks no
extensions), reads the config of its common folder (`commondir`, for a linked worktree) and
answers `RepoError::UnsupportedFormat`: a version above 1, then `objectformat = sha256`, then
`refstorage = reftable` (with `git refs migrate --ref-format=files`), then the other extensions
`git2::opts::get_extensions` doesn't list, by name. As in git and libgit2, extensions count only
from version 1. Opening a repository in the hosts goes through `repo::open` (the worker, the
registry's `repo_key`, the watcher), so the desktop app's open, recent list and clone result
and the VSCode panel all show that message; `crates/git-core/tests/repository_format.rs` pins each case
with repositories `git init` made, and that the conversion's result opens.

A partial clone (`git clone --filter`) opens: git writes `remote.<name>.promisor = true` and no
extension, and `configure_libgit2` adds `partialclone` to libgit2's extensions
(`git2::opts::set_extensions`) for the `extensions.partialClone` older git wrote.
`partial_clone::is_partial_clone` tells one as git does and fills `HeadInfo.partial_clone`, which
the Changes pane shows as a notice. libgit2 has no promisor support: an object the clone left
out reads as `ErrorCode::NotFound` of class `Odb`, which `ErrorKind::of_error` makes
`ErrorKind::MissingObject` along any typed error's source chain. `ReadHandle::send`, which every
request goes through, then asks whether the repository is a partial clone (only on such an
error, so a clone made partial or full since the worker started counts as it is now) and puts
`partial_clone::NOT_DOWNLOADED` before libgit2's text. A missing object elsewhere keeps
libgit2's text: there it means a damaged repository. An error the worker turns into text before
it becomes an `ErrorDto` keeps libgit2's text too. A failed checkout (a switch to files not
downloaded) stops before it writes anything. libgit2's fetch sends no filter, so it downloads
every object of the new commits; `git backfill` downloads the left-out blobs into promisor packs
libgit2 then reads. The clone dialog offers no filter, since nothing could download the rest
later.

## Commit details: Follows (#1323)

`commit_details::describe_until` is git 2.56's `describe_commit` (`builtin/describe.c`) for
`git describe --tags --abbrev=7`, not `git2::Describe`, so it can stop at a budget: every tag
under `refs/tags/` names the commit it peels to (an annotated tag over a lightweight one on the
same commit, of two annotated ones the newer tagger date, else the first by ref name); the walk
goes newest commit date first (ties in the order reached), gives up once it has ten candidates
or as many as there are tagged objects (`peeled_objects`, tags on trees included), counts per
candidate the walked commits it doesn't reach, picks the fewest (ties: the first met) and
finishes the count as `finish_depth_computation`. The abbreviation starts at 7 digits and grows
until unique. `commit_details` gives it a budget of its own (the containment walk goes up from
the refs, this one down from the commit); `describe_complete` is `false` when it ran out.
Randomized histories are twinned with the git CLI in `tests/describe.rs`.

## SSH program

SSH remotes go through libgit2's built-in transport (libssh2, with the SSH agent or a key, see
"Fetch all" for the credential provider) unless **Preferences → External tools → SSH program**
names a program (#1264): OpenSSH's `ssh`, PuTTY's `plink`, or a wrapper, so the user's
`~/.ssh/config`, ProxyJump, hardware keys and the program's own known-hosts check apply.

- **The setting** is the `[ssh]` table of `config.toml` (`config::SshSettings`, a Browsitory
  setting, never a git one, so no repository can set it), read and written through
  `get_ssh_settings`/`set_ssh_settings` in both hosts. Saving runs
  `git_core::ssh_program::check_ssh_program`: an absolute path, or a bare name found in an
  absolute `PATH` entry (`process::find_program`, so neither the current folder nor a work tree
  can supply it), no control characters. Blank is the built-in transport.
- **The transport.** `repo::configure_libgit2` registers a factory for `ssh://`, `ssh+git://`
  and `git+ssh://` with `libgit2_sys::git_transport_register` (git2's `register` can only return
  git2 `Transport`s, and libgit2's own SSH transport isn't one); libgit2 also looks the `ssh://`
  entry up for scp-like `[user@]host:path` URLs, so they're covered too. On each connection the
  factory asks the source the hosts installed (`config::use_ssh_program_setting`, which reads
  `config.toml` afresh, so a change applies to the next transfer in every window and the
  sidecar):
  - no program: `git_transport_smart` with libgit2's public `git_smart_subtransport_ssh`,
    wrapped by `BuiltinSubtransport` (see "Built-in SSH");
  - a program: `ProgramSubtransport`, a raw `git_smart_subtransport` that starts the program on
    the first (`…_LS`) action and hands the same stream to the next, as libgit2's own SSH
    transports do;
  - a program that no longer resolves, or a `config.toml` that can't be read: the connection
    fails with a message naming the setting. It never falls back to the built-in transport, which
    would bypass what the user set up (a ProxyJump, a known-hosts policy).
- **The command line** is an argv array, never a shell: `[-p PORT] [user@]host "git-upload-pack
  '<path>'"` (or `git-receive-pack`), as git builds it. The path is single-quoted for the remote
  shell (`'` and `!` escaped, git's `sq_quote`); `ssh://host/~user/r` sends `~user/r`. A user,
  host or path starting with `-` is refused before anything runs (git's rule against
  CVE-2017-1000117). `plink` and `tortoiseplink` (by file name, any case, `.exe` optional) get
  PuTTY's `-P PORT` and always `-batch` (git adds it for tortoiseplink only; without a console a
  plink prompt would wait forever). Any other name gets OpenSSH's options. git's `ssh.variant`
  and `remote.<name>.uploadpack` aren't read.
- **The process** starts as signers do (see "Commit signing"): a new session on Unix (no
  controlling terminal, so OpenSSH asks through `SSH_ASKPASS` or not at all), no console window
  on Windows, without `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE` and `GIT_PREFIX`. Its stdout
  and stdin are pumped by a reader and a writer thread, so a read or write that gets nothing for
  libgit2's server timeout (`SERVER_TIMEOUT`, read from libgit2 at each connection) kills its
  process group and fails the transfer, as the server timeout ends a stalled libssh2 transfer.
  Its stderr is drained into a 64 KiB tail: a program that exits unsuccessfully fails the
  transfer with "The SSH program <path> exited with code N:" and its last three lines. Closing
  the connection closes its stdin, gives it `DRAIN_GRACE` to exit and then kills it; it is
  always reaped. The credential provider isn't asked for such a remote: the program signs in,
  so a remote's **SSH agent** choice in Manage credentials doesn't apply.
- **The background fetch** (`TransferOperation::BackgroundFetch`) runs the program with
  `-o BatchMode=yes` (OpenSSH style) and `SSH_ASKPASS_REQUIRE=never` (`ssh_program::NoPrompts`,
  a thread-local scope around `fetch_with`), so nothing the user didn't start asks for a
  passphrase, a host key or a hardware key touch; plink has `-batch` anyway.
- **Precedence (owner decision).** `core.sshCommand`, `GIT_SSH_COMMAND` and `GIT_SSH` are never
  read, with either transport: the program from Preferences when set, else the built-in
  transport (which never read them either). Both `core.sshCommand` and `GIT_SSH_COMMAND` are
  shell command lines, and `core.sshCommand` can come from a repository's own `.git/config` (an
  archive, a shared drive), so honouring it would let a repository run commands on a fetch;
  options belong in `~/.ssh/config` or a saved PuTTY session. Pinned by
  `crates/git-core/tests/ssh_program.rs` (`core.sshCommand` at the repository and user levels)
  and `ssh_program_env.rs` (`GIT_SSH_COMMAND`, `GIT_SSH`, the pinning variables).
- **Tests**: `ssh_program`'s unit tests (arguments, resolving, the session's timeouts and
  process group), `crates/git-core/tests/ssh_program*.rs` with a stand-in program that runs
  `git upload-pack`/`receive-pack` locally (Unix), plus the real `ssh` against a closed port on
  every platform, and the sidecar's `a_saved_ssh_program_runs_for_the_next_ssh_fetch`, which
  pins that the binary installs the setting.

## Built-in SSH

Without an SSH program, libgit2's own SSH transport (libssh2) connects (#1467). Browsitory adds
what libgit2 leaves out: key files without an agent, `~/.ssh/config` aliases, and a known-hosts
check that tells an unknown host key from a changed one.

- **The wrapper.** `ssh_program::BuiltinSubtransport` wraps the subtransport
  `git_smart_subtransport_ssh` makes. On the listing (`…_LS`) action it resolves the URL's host
  through `ssh_config::resolve` and hands libgit2 a URL with the config's `HostName`, `Port`
  (a port in the URL wins) and `User` (when the URL has none); a URL that needs no change is
  passed on as it is. It marks the connection for `ssh_keys` (`begin_connection`: the alias,
  the resolved host, the port), and after a failed action turns libgit2's message into one that
  says what happened (a refused host key; `SSH_KEY_PASSPHRASE_ERROR` after a key given with a
  passphrase failed). The remote's saved URL never changes.
- **`ssh_config`** reads the user's `~/.ssh/config` (never `/etc/ssh/ssh_config`) as `ssh -G`
  resolves it, for `HostName` (`%h`), `User`, `Port`, `IdentityFile` (every one, in order) and
  `IdentitiesOnly`: `Host` patterns with `*`, `?` and `!`, keywords in any case, `=` and quotes,
  the first value winning, `Include` (relative to `~/.ssh`, globs in the last part, 16 levels).
  `Match` blocks are skipped, other keywords ignored. `identity_paths` expands `~`, `%d`, `%h`,
  `%r`, `%u` and `%%`; without `IdentityFile` it gives `id_rsa`, `id_ecdsa`, `id_ed25519`. The
  home folder can be set per thread (`with_home`) for tests. Pinned against `ssh -G`
  (`tests/ssh_config.rs`).
- **Sign-in (`ssh_keys::SshKeys`)**, used by `RemoteCredentialProvider` for SSH remotes, hands
  libgit2 one credential per call, as libgit2 asks again after each refused one: the agent when
  one may be reached (`SSH_AUTH_SOCK`, or OpenSSH's named pipe on Windows; without one, libgit2
  would only report a refused key, so none is asked) and
  `IdentitiesOnly` is off, then each identity file that exists and that this build's libssh2 can
  read (`inspect`: OpenSSH and PEM formats, on every platform; see "libssh2's crypto library"),
  with its `.pub` beside it when there is one. The list restarts with each connection. An encrypted
  key is used only with a passphrase `give_passphrase` left for it, taken once and never stored;
  otherwise it is skipped, and when nothing else is left the connection fails with
  `SSH_KEY_PASSPHRASE_ERROR` (`TransferErrorKind::SshKeyPassphrase`) and leaves an
  `SshPrompt::Passphrase`. libssh2 reports a wrong passphrase as a refused key, so a connection
  that runs out after a key given with a passphrase asks again (`again: true`). With nothing
  usable the error stays `SSH_AGENT_FAILURE_ERROR`, as before. Outside a built-in connection
  (an SSH program, the unit tests) only the agent is asked.
- **libssh2's crypto library** (#1520). By default libssh2-sys builds libssh2 with Windows CNG
  on Windows, which reads only PEM RSA key files: no Ed25519, ECDSA, OpenSSH-format or PKCS#8
  keys. git-core depends on `libssh2-sys` directly only to turn on its `openssl-on-win32` and
  `vendored-openssl` features (libgit2-sys doesn't forward them); Cargo unifies features, so
  the one libssh2 in the build uses the vendored OpenSSL 3 on every platform, and `inspect`
  treats every format alike, except DSA (#1527): libssh2 1.11 builds DSA only with
  `LIBSSH2_DSA_ENABLE`, which libssh2-sys never sets (`DSA:off`), so a DSA key (PEM, an
  OpenSSH-format `ssh-dss` key, an unencrypted PKCS#8 key with the `id-dsa` algorithm) is
  `usable: false`: `SshKeys` skips it. `tests/ssh_crypto_backend.rs` asks libssh2 itself
  (`libssh2_crypto_engine`, `libssh2_build_options`). libgit2's HTTPS on Windows stays WinHTTP:
  OpenSSL there serves libssh2 alone, so the `http.sslCAInfo` notes above still hold. On
  Windows OpenSSL is compiled with MSVC, which needs a native Perl and NASM: CI and the release
  jobs run `scripts/ci-windows-openssl-tools.ps1`, and `scripts/build-dist.ps1` checks for both
  (see `CONTRIBUTING.md`, `docs/RELEASING.md`). It adds about 4 MiB to each Windows binary (the
  release `tauri-app.exe` 41.0 to 45.2 MB, `vscode-sidecar.exe` 22.0 to 26.2 MB).
- **Host keys.** `TlsSettings::check_certificates` installs a certificate callback for every
  remote but HTTPS ones with verification on (with a callback there, libgit2 reports a refused
  certificate as a generic error). For an SSH host key it calls `ssh_keys::check_host_key`:
  `ssh_known_hosts::verdict` over `~/.ssh/known_hosts`, `known_hosts2` and the system's
  `ssh_known_hosts(2)` (`/etc/ssh`, `%PROGRAMDATA%\ssh`), with plain and hashed (`|1|`, HMAC-SHA1)
  names, `[host]:port`, patterns, negations and `@revoked`; `@cert-authority` lines are skipped
  (libssh2 has no host certificates). A key of another type recorded for the host leaves this
  one unknown, as in OpenSSH. Known: the connection goes on. Unknown or changed: the callback
  fails with `ErrorClass::Ssh` and `ErrorCode::Certificate` (`TransferErrorKind::SshHostKey`) and
  leaves an `SshPrompt::UnknownHostKey` or `ChangedHostKey` (the file and line). Only an
  unknown key can be accepted: `accept_host_key` takes the host, port and the fingerprint shown
  (OpenSSH's `SHA256:` form), checks the files still don't know the host, and appends the line
  OpenSSH's `accept-new` writes (`host` or `[host]:port`, key type, base64, unhashed) to
  `~/.ssh/known_hosts`, making `~/.ssh` (0700) and the file (0600) when missing. Pinned against
  `ssh-keygen -F`, `-H` and `-l` (`tests/ssh_known_hosts.rs`).
- **Prompts.** The prompts live in a process-wide list (one per host and port or key file,
  newest last). The hosts' `ssh_prompt` returns the newest, `accept_ssh_host_key` and
  `unlock_ssh_key` answer it; all three are process-level commands, like the settings ones.
  The frontend's `SshPromptWatcher` asks for it after a transfer event (`Failed`,
  `RemoteFailed`) with either kind, the clone dialog after a clone fails with one; the user
  retries the transfer afterwards. The background fetch (`NoPrompts`) leaves no prompt: it is
  skipped with a notice.
- **Owner decisions** (closest to OpenSSH, most conservative): a passphrase serves one
  connection and is never stored (the agent is the way to keep a key unlocked); a changed host
  key can't be accepted in the app, the user edits `known_hosts`; a trusted key is written
  unhashed, as `accept-new` does without `HashKnownHosts`; only the user's own config file is
  read; `IdentitiesOnly` skips the agent rather than filtering its keys.
- **Tests**: `crates/git-core/tests/ssh_builtin.rs` fetches from a real `sshd` started as the
  user on loopback (`test_support::SshServer`, Unix; CI installs `openssh-server` on Linux),
  with default key files, an alias, an unknown and a changed host key, a passphrase given once
  and a wrong one, and the background fetch; `tests/ssh_keys.rs` checks which key files this
  build reads on each platform.

## The settings file (`config.toml`)

The `config` crate keeps the settings in one `config.toml` (`directories::ProjectDirs`, or
`$BROWSITORY_CONFIG_DIR/config.toml`), which the desktop app and every VS Code window's sidecar
share, and which two Browsitory versions regularly read and write: the extension updates through
its marketplace, the desktop app through its own updater.

- **One writer at a time (#1127).** Every setter goes through `update_config`, which reads the
  file, changes it and writes it back under a process-wide `Mutex` and an OS lock on
  `config.toml.lock` beside it (`write_lock.rs`; `File::try_lock`, with an explicit unlock like
  the undo state's `state.lock`). A tab restore opens all tabs at once, each `open_repo` moving its
  repository to the front of the recent list, and the sidecar runs each request on its own
  thread; without the lock the later write undid the earlier one. Where the lock file can't be
  created or locked, the write goes ahead with only the in-process exclusion. Each writer that
  gets the lock moves the lock file's length on by one (1 to 64 bytes, round and round), and a
  waiter that sees it move starts its 5 s again (#1212): on the Windows runner a write takes
  about 200 ms, so one process's run of 25 writes kept the lock past 5 s. The holder also moves
  it every second while it holds the lock (a `config-lock-beat` thread, #1308), so one write
  that takes longer than 5 s (an `fsync` on a busy btrfs) is waited for too; only the time the
  waiter slept counts, so a machine too busy to run it doesn't use up its wait. A holder that
  shows no sign of life for 5 s (a frozen process) fails the write with `ConfigError::Locked`:
  until #1308 the waiter then wrote unlocked, and the holder's rename of what it had read before
  undid that change while both reported success.
  Getters read without the lock: the write replaces the file atomically (a
  temp file, synced, then renamed). A symlinked `config.toml` is resolved first, so the link
  stays and the file it points to is replaced. The rename is std's `fs::rename`
  (`replace.rs`, #1219), not `tempfile`'s `persist`: on Windows `MoveFileExW` refuses to replace
  a file that a getter in another window has open, and std then renames with POSIX semantics
  (`FileRenameInfoEx`), which replaces a file opened with `FILE_SHARE_DELETE`, as std opens every
  file. A refusal that still comes (a handle without that share mode, from another program, or a
  file system without POSIX renames) is retried for up to 2 s. Reads (getters, and the read
  `update_config` starts with) go through the same retry (`replace::read`, #1268): on Windows an
  open of the file while a save replaces it fails with "Access is denied", and one while another
  program holds it without sharing with a sharing violation. A missing file is the read's
  `NotFound`, not an `exists()` check, which on Windows also says "no" for a file it can't open
  and so gave the defaults.
- **What this version doesn't know stays (#1137).** `update_config` also reads the file as a
  plain TOML table, and `compat::merge` writes that table back with only the change from the
  struct as read to the struct after the setter: a key the setter dropped is removed, a changed
  value replaced, a new one added; keys, tables and values this version doesn't know stay, and an
  unchanged setting keeps the text it was read from. A changed list keeps each entry's unknown
  keys wherever the entry moved (an entry matches the original one it is part of). `toml`'s
  `preserve_order` keeps the file's key order.
- **A setting that changes shape keeps its old key (#1259).** `[commit_message]` holds the ruler
  columns as `body_rulers = [50, 72]` and still writes `body_ruler`, the one column older
  versions know, as the widest of them, so an older version draws one ruler and keeps the list
  when it writes. A file without `body_rulers` (or with one this version can't read) reads its
  `body_ruler` as the only column. `StoredCommitMessageSettings` is the stored form; the setter
  clamps each column, sorts them, drops repeats and keeps at most `MAX_BODY_RULERS` (8).
- **An unknown value costs one setting (#1137).** A closed setting (`word_wrap`, `algorithm`,
  `ui_size`, `date_format`) reads an unknown value as its default (`compat::or_default`); a
  remembered merge or pull choice or a user command target this version can't read is left out
  (`compat::readable_entries`). A new enum-valued setting needs the same treatment.

## Desktop app folders and the bundle identifier

The bundle identifier in `crates/tauri-app/tauri.conf.json` is `com.browsitory.desktop` (up to
0.3.x it was `com.browsitory.app`, #433). It names the per-user folders Tauri and the webviews
use: the log folder (`<local data>/<id>/logs`, `~/Library/Logs/<id>` on macOS) and the webview's
storage, which holds the frontend's `localStorage` (`<local data>/<id>` on Linux and Windows,
`~/Library/WebKit/<id>` on macOS). On macOS it is also the bundle ID, the app's identity for
Gatekeeper, TCC folder permissions and the keychain. It does not name the `config` crate's
`config.toml` (recent repositories, workspaces, settings; `directories::ProjectDirs`
`("com", "browsitory", "Browsitory")`) or the keychain service names in
`repo-service/src/credentials.rs` (`com.browsitory.git`, `com.browsitory.forge`, shared with the
VSCode extension). The Windows installers don't derive their upgrade identity from it either: the
MSI `UpgradeCode` comes from the product name, and the NSIS registry keys from the product name
and the manufacturer (the identifier's second segment, `browsitory`, for both identifiers).

`crates/tauri-app/src/identifier_migration.rs` moves the old folders on the first start after the
change. It is the first plugin registered, because plugins are set up in registration order and
the log plugin opens its file in its setup; the webview is created later. In each folder Tauri
resolves identifier folders under (data, local data, config, cache, and on macOS
`~/Library/{Logs,WebKit,HTTPStorages}`) it renames `com.browsitory.app` to the new identifier,
only when the new folder doesn't exist yet. A rename is atomic and deletes nothing; a failure is
logged once the log plugin is up, and the app starts with fresh folders. Don't change the
identifier again without extending this migration.

**One process (#1136).** `single_instance.rs` registers `tauri-plugin-single-instance` before
the migration and every other plugin: a second launch hands over to the running app by the
identifier (a D-Bus name `<id>.SingleInstance` on Linux, a named mutex on Windows, a Unix socket
in `/tmp` on macOS) and exits before any other plugin runs, and the running app unminimizes,
shows and focuses its `main` window. Without a D-Bus session bus the launch goes ahead. A launch
with `BROWSITORY_CONFIG_DIR` set skips the guard, as it shares no `config.toml` with the running
app (the E2E suites, a dev build beside the installed app on Windows or macOS). On Linux the GTK
application id (`enableGTKAppId`) also ends a second launch's event loop at once, after its
plugins started; the plugin ends it before that.

**Repositories named at launch (#1316).** `launch.rs` takes the arguments after the program path
that aren't options (macOS adds `-psn_…`), relative ones against the launching process's working
folder: the first launch's `std::env::args_os()`, a second launch's arguments and folder from the
single-instance callback, and on macOS the folders of `RunEvent::Opened` (dropped on the Dock
icon; `Info.plist` declares `public.folder` as a viewer type). They reach the webview as the
`host-request` event `{ kind: "openRepositories", paths }`, the `HostRequest` VSCode sends, which
`useHostRequests` opens as a dropped folder (repository root, the not-a-repository banner). The
webview subscribes only once the restored tabs are open, so `LaunchQueue` keeps paths until
`tauriRepoClient.subscribeHostRequests` has registered its listener and emits
`host-requests-subscribed`; after that they go out at once. The Linux `.deb`/`.rpm` (and the
AppImage built from the `.deb`'s files) use `linux/browsitory.desktop`, Tauri's default template
with `Exec=… %F` and `MimeType=inode/directory;`, so file managers offer **Open With
Browsitory** on folders, and `bundle.category` `DeveloperTool` gives it `Categories=Development;`
(#1385; `public.app-category.developer-tools` on macOS).

**The program is `browsitory` (#1391).** `mainBinaryName` names the bundled binary on every
platform: `/usr/bin/browsitory` in the `.deb`/`.rpm`, `browsitory.exe` in the Windows install
folder, `Contents/MacOS/browsitory` (`CFBundleExecutable`) in the `.app`. The cargo binary is
still `target/*/tauri-app` (the crate's name; the E2E suites run it), only the bundler renames
it. The window names itself after the program (Wayland app_id and X11 `WM_CLASS` instance,
observed as `tauri-app` on 0.24.0 under sway), and the desktop entry's `StartupWMClass={{exec}}`
follows the same name, so docks match the window to the entry. The desktop file keeps its name
(`Browsitory.desktop`, from the product name), so pins survive; its icon is now
`browsitory.png`. Up to 0.25.0 the program was `tauri-app`, and an update from there is handled
per platform:

- Windows `.exe` (NSIS): the bundler's template stores the binary's name in the uninstall key
  (`MainBinaryName`); an install that finds another name there deletes that file and points the
  Start-menu and desktop shortcuts it created at the new binary. `windows/installer-hooks.nsh`
  (`NSIS_HOOK_POSTINSTALL`) also deletes `browsitory.cmd` (0.25.0's command, #1339, which an
  update would otherwise leave behind, broken) and `tauri-app.exe` (in case the registry value
  is missing). The 0.25.0 updater runs the installer with `/R`, which starts the new binary.
- Windows `.msi`: a major upgrade (same `UpgradeCode`, from the product name) removes the old
  product, its files and its shortcuts, before installing the new one; the updater's
  `AUTOLAUNCHAPP` starts the new binary.
- macOS: the update replaces the whole `.app`; Tauri's restart reads `CFBundleExecutable` from
  the new `Info.plist`, so it starts `browsitory`.
- `.deb`/`.rpm`: the 0.25.0 app restarts after its update by running the path it was started
  from, `/usr/bin/tauri-app`. 0.26.0 shipped that path as a script that `exec`ed
  `/usr/bin/browsitory`; 0.27.0 dropped it (#1426, owner's decision), so an update straight
  from 0.25.0 to 0.27.0 or later quits after installing instead of restarting, and the user
  starts the app again.
- AppImage: the update replaces the file in place, and the restart runs `$APPIMAGE`.

The Windows install folder on `PATH` gives a `browsitory` command directly, so `browsitory.cmd`
is gone (`.exe` comes before `.cmd` in `PATHEXT`, so it would never run). On macOS the guide has
an alias.

## Archive export

**Export as archive…** (#1303) writes a commit's tree, or one folder of it, as a `.zip` or
`.tar.gz` (`git_core::archive`). It follows `git archive --format=zip|tar.gz [--prefix=<p>]
<commit> [-- <folder>]`, and `crates/git-core/tests/archive.rs` compares every entry (path,
kind, contents or link target, tar mode/owner/mtime, zip times, the pax global header, the zip
comment) with the git CLI's archive of the same commit:

- Order: the prefix's folder, then the tree depth first. A folder is queued when the walk enters
  it and written only once a non-folder entry below it is reached, ignored or not (git's
  `queue_directory`/`write_directory`): a folder holding only ignored folders leaves no entry,
  one holding only ignored files does. A folder export queues the folders down to it the same
  way and keeps the paths from the top. A submodule is an empty folder entry.
- tar: ustar via the `tar` crate (GNU long-name entries where git writes pax headers; readers
  see the same paths), root/root, git's modes with its default `tar.umask` 002, the committer
  time, and a `pax_global_header` with `comment=<commit id>`. gzip and zip deflate at level 6.
- zip (`zip` crate, deflate only): Unix modes for executables and symlinks, the commit id as
  the archive comment, the committer time as the DOS time on the committer's own clock (so the
  archive doesn't depend on the machine's zone) plus the UTC "UT" extra field.
- `export-ignore` (`archive/attributes.rs`): read as `git archive` reads it, from the commit's
  own `.gitattributes` files (pushed and popped as the walk enters and leaves folders; never the
  work tree's or the index's), `info/attributes` in the common git folder and the global file
  (`core.attributesFile`, else `$XDG_CONFIG_HOME/git/attributes`), with git's pattern rules
  (`wildmatch`, `core.ignoreCase`). libgit2's attribute lookup can't serve here: it reads the
  work tree and the index, and decides whether a path is a folder from the work tree.
- Not like git, on purpose or for now (documented in the guide): blobs go in as stored, without
  `git archive`'s working-tree conversions (`text`/`eol`, `ident`, `filter`), `export-subst`
  isn't expanded, and attribute macros, the system attributes file and `tar.umask` aren't read.

It only reads objects, so it doesn't go through the repository's worker: `WorkerHandle` keeps
the git folder from spawn (next to the work tree root) and `export_archive` opens a repository of
its own on the calling thread. The desktop's `export_archive` runs it with `off_runtime`, outside
the repository's gates; the sidecar's host-only `write_archive` runs on the `free` lane. Neither
waits behind, nor holds up, the worker; an exit stops the workers without waiting for an export.
The entry list (paths, ids, modes) is collected first, for the count, then one blob at a time is
written through a buffered writer into a temporary file next to the destination
(`.browsitory-archive-*.partial`), renamed onto it once complete: a failed export leaves an
existing file as it was. The destination is used as picked, never with an extension added (the
save dialog asked about replacing that path), and its `.zip`/`.tar.gz`/`.tgz` picks the format.
Both hosts' save dialogs ask before replacing a file. Progress (`ArchiveProgressDto`: files done
of the total, at most every 100 ms and at the end) goes out as the `archive-progress` Tauri event
or the `archiveProgress` notification, keyed by an operation id the frontend picks.

## Operation log

`repo_service::oplog` keeps what the app ran in each repository (#887): one entry per worker
command that changes something or talks to a remote, with its name, target, parameters, start,
duration, outcome (`Running`, `Succeeded`, `Stopped` on conflicts or diverged branches,
`Failed`, `Cancelled`), error, and the programs it ran. Reads are not logged. The log is memory
only (an owner decision): a process-wide map from the repository key (`worker::repo_key`) to a
`Journal` of the last `MAX_ENTRIES` (500) entries, so closing and reopening a tab keeps it and
quitting the app clears it. Nothing is written to disk.

The worker notes each command in `WorkerLoop::step` (`worker/journal.rs`). `journal::describe`
names every `Command` variant (no catch-all), like `policy::of`, so a new command must be given a
log name or be declared a read. A `Tracker` begins the `Running` entry before the state lock is
taken, so refusals (a busy lock, a paused operation's gate) are logged too, and ends it after the
undo bookkeeping:

- Most commands reply when they are done. The tracker swaps the reply for a proxy (`policy::Reply::
  observe`, next to `hold`), reads the answer when the step ends, ends the entry, and only then
  passes the answer on, so a client that lists the log once it has its answer sees the outcome,
  never `Running` (#958). An answer that reports a failure or a stop as an `Ok` value
  (`CommitOutcome::HookFailed`, a merge or pick that stopped on conflicts, a diverged pull) is
  recognised by downcasting it (`journal::seen_ok`).
- A fetch or push replies with its operation id at once and reports its outcome in its last
  transfer event, so its reply is left alone (proxying it would hold it back until the transfer
  ends). The code that sends that event (`remote::complete`, `fetch_all`, `pull`) also calls
  `journal::note_transfer` on the worker's thread, which the tracker reads when the step ends; a
  push refused before it starts calls `note_refused`. Its `RemoteError` text is kept in the log
  (redacted) though the transfer event, which the UI shows, keeps only the error kind.
- The programs git-core runs through `process::run_captured` and `run_captured_split` (hooks and
  signing programs) are collected with `git_core::process::record_runs`, a thread-local `RunLog`
  installed around the step. `transfer_thread::run` installs the same log on its helper thread,
  where `pre-push` runs.

Nothing secret is kept (`oplog::redact`): every target, parameter, message, program argument and
output loses the user information of each URL (`https://***@host/...`: everything after `://`
up to the last `@` before the host ends, as git reads it, so a password holding `'`, `(`, `,`,
`[` or even a raw `/` goes too, #1125) and the value of each
`Authorization:` header line, and commands that carry a token (saving an HTTPS credential or a
forge token) log no token at all. Each entry keeps at most `MAX_RUNS` (32) program runs and the
last `MAX_RUN_OUTPUT` (16 KiB) of each run's output. The frontend applies the same rule
(`frontend/src/lib/redact.ts`, #1056) to every error either transport's `logFrontendError`
writes (the desktop log file, VSCode's output channel) and to what an error banner's Copy
details copies.

`WorkerHandle::operation_log` reads a page straight from the journal, never through the worker's
queue, so an open log panel shows a long push while it runs. Both transports expose it as
`list_operations` (newest first, `before` an entry id), and report each entry added or ended
(`oplog::subscribe`) as the `operation-log` Tauri event or the sidecar's `operationLog`
notification, with the repository key the page names (`OperationLogChange.repo`). Both start
reporting on the first `list_operations`, so a session that never opens the log sends nothing
(and the sidecar's request/response tests see no extra lines).

## Error handling

`git-core` functions return typed errors (`thiserror` enums per module: `RepoError`,
`StatusError`, ...). The worker answers every request with the shared envelope
`repo_service::wire::ErrorDto` (`{ kind, message }`, #496), and decides its kind where the error
is made (#527): the reply channels carry `Result<T, ErrorDto>`, and a handler turns a typed error
into one with `ErrorDto::from_error`, which reads the kind from the error's type along its
`source()` chain (`RemoteError::DirtyWorktree { .. }`, `MergeError::NotATextConflict`,
`MergeError::NotFastForward`, `SearchError::InvalidQuery`, a credential store failure, a held
lock, an OS permission error), or builds it
with a constructor (`ErrorDto::worker_stopped`, `ErrorDto::pull_failed`). Every `WorkerHandle`
method goes through `WorkerHandle::request`, so a stopped worker always answers `WorkerStopped`.
Text (`ErrorDto::from(String)`) is always `Other`: nothing reads the kind from a message.
Tauri commands return `Result<T, ErrorDto>` (Tauri sends `Err` as the rejected promise's
value), and the sidecar puts it in the JSON-RPC error's `data`, next to the same `message`.
`ErrorKind` lists only the failures the frontend tells apart: a new one needs a kind there and a
typed producer, not a text check.

`PermissionDenied` comes from `git_core::os_error::is_permission_denied`: an `io::Error` of that
kind, or a libgit2 `Os` error. libgit2 keeps no error number, so the latter is recognised by the
system's own text for `EACCES`/`EPERM` (`ERROR_ACCESS_DENIED` on Windows) at the end of its
message, as `io::Error` renders it.

`LockHeld` (#1033) comes from `git_core::held_lock::is_lock_held`: a libgit2 error of code
`Locked` along the chain whose lock is another Git program's lock file (`index.lock`, a ref's,
`packed-refs.lock`, `config.lock`). libgit2 gives the same code to a file the system refused to
remove or replace (`EACCES`, or on Windows a file another program holds open: "failed remove -
'…' is locked") and to a worktree locked with `git worktree lock`, so only an error of class
`Index` (the index's own message) or one naming a `.lock` file counts. A fetch's ref updates
(`git_remote_update_tips`) answer any failure with code -1, so there a held lock is recognised by
libgit2's lock message alone ("failed to lock file '…' for writing", class `Os`); a lock file
libgit2 couldn't create for another reason ("failed to create locked file", no permission) is not
held by anyone and doesn't count. The tests pin both against libgit2. It is checked after the
typed kinds and before `PermissionDenied`. A transfer gets `TransferErrorKind::LockHeld` from the
same function (`RemoteError::transfer_error_kind`): a fetch whose tracking ref is locked, a pull
whose checkout can't lock the index. The frontend's next step for both says to wait for the other
program, or to delete the leftover lock file when none runs; the message (or the operation log,
for a transfer) names it.

Errors Tauri raises before a command runs (an argument its generated wrapper can't deserialise,
an unknown command, an ACL refusal) stay bare strings: they go through Tauri's own
`InvokeResolver`, whose responder an app can't wrap. The frontend reads them as `Other`
(`toRepoError`).

`RepoClient` methods reject with `RepoError` (`frontend/src/ipc/RepoClient.ts`): the message,
whose `String()` is the message alone, and the `kind`. Frontend code switches on the kind
(`errorKind(err)`) and never on the message text. `RepoErrorKind` adds `TransportLost`, which
only the VSCode client sets: the extension host's bridge synthesizes `-32001` JSON-RPC errors
for requests interrupted by sidecar loss, and its separate `transportStatus` notification
rejects any still-pending webview promises and presents the diagnostic globally; it does not
extend the transport-neutral `RepoClient` interface. No error is swallowed at the boundary.

In the frontend, a failed action's message lives in `AppState.error` (the banner) until it is
dismissed or the next change starts (#177). Every `useMutationRunner` variant clears it in the
same update that sets `pending`, and transfers and pulls clear it when they start. Reads never
clear another action's error: `refresh()`, selecting a reflog reference and listing pull
requests each clear only the message their own earlier failure set (`state/ownError.ts`).
Without that rule, a mutation's trailing `refresh()` that overlapped a later, failing command
(Stage all, then Commit and Cancel on the serial worker) wiped the later command's error.
`dismissError` also clears the force-push offer and the hook failure; starting a mutation clears
only `error`.

`pending` stays set until the last of overlapping mutations has ended (Stage all, then Commit
while it runs) and while a transfer runs (#411). The runner counts the mutations in flight
(`InFlightCount`, shared with `useAppState`): a mutation that ends leaves `pending` set while
another one or a transfer (`transferSubject`) still runs, and `useAppState`'s update wrapper
keeps it set while any mutation runs, so a transfer that ends first doesn't clear it either.

### The diagnostics log (#1491)

What the backend can't answer a request with (an undo history it dropped or couldn't save, a
state file it couldn't write, the state lock, the watcher, a skipped hook) goes through the `log`
crate as `log::warn!`, never `eprintln!`: `clippy::print_stderr` is denied in `git-core`'s and
`repo-service`'s non-test code. The desktop app's log plugin writes the records to
`browsitory.log` (rotated at 2 MB, `LOG_FILE_SIZE`, 5 old files kept); the sidecar installs
`repo_service::diagnostics::init_stderr_logger`, which writes them to stderr as `browsitory: …`
lines, and the extension forwards stderr to its "Browsitory" output channel. A message never
carries hook output, file contents or a credential (the operation log keeps hook output in
memory only).

Both hosts log `diagnostics::startup_report` first (version, host, OS, architecture, libgit2
version; the extension passes its version to the sidecar in `BROWSITORY_VERSION`, as the
crate's version isn't the release's) and install `diagnostics::install_panic_hook`: a panic is
logged as an error with its thread's name and a captured backtrace. Each repository's worker
thread is named `repo worker <repository key>`, so the entry says whose worker stopped. The
desktop app chains the hook to Rust's default (stderr); the sidecar doesn't, as its logger
already writes to stderr. Help → **Open log folder** (`open_logs`) opens the log folder; in
VSCode the extension host answers `open_logs` with the output channel.

## Testing strategy

- `git-core`/`config`: `cargo test`, real temp-dir repos/files, no mocks.
- `repo-service`: inline unit tests next to the code they cover (worker, credential store, and
  forge/PR API logic), including the worker's tests (`crates/repo-service/src/worker/tests/`, one
  file per area), which spawn a real worker thread against a real temp-dir repo — no mocks. The wire format of its DTOs is
  pinned by the wire snapshots and the generated DTO types below.
- `tauri-app`: now a thin Tauri command adapter over `repo-service`, so it doesn't need
  delegation tests of its own. Its tests (`crates/tauri-app/src/commands/tests/`) still
  check the serialization of DTOs as the desktop app sends them (e.g. camelCase field names on
  `WorkspaceDto`/`OpenRepoEntryDto`), although those DTOs now live in `repo_service::wire`.
- Hermetic git config: every Rust test binary (`git-core`, `repo-service`, `vscode-sidecar`,
  `tauri-app`) invokes `test_support::hermetic_git!()` (dev-only `crates/test-support`), which
  before `main` points libgit2's global/XDG/system search paths at an empty directory and sets
  `HOME`/`XDG_CONFIG_HOME`/`GIT_CONFIG_NOSYSTEM`/`GIT_CONFIG_GLOBAL` for spawned `git`, hooks
  and the sidecar binary, so the developer's or CI runner's own git config never leaks in. A
  test that needs a global config builds its own `git2::Config` or passes `HOME` to a child —
  never moves the process-wide search path. New test binaries must include the macro (a
  `tests/common` module counts). `hermetic_git!(allow_file_transport)` (the git-core test
  binaries that clone submodules from local paths, next to `common`'s guard, and git-core's and
  repo-service's lib tests) points the global search path at a
  `.gitconfig` with `protocol.file.allow = always` instead, for tests that clone submodules from
  local paths; `test_support::file_transport_home()` is that folder, as a `HOME` for a child
  such as the sidecar. A binary that pins the default refusal (`submodule_file_transport.rs`)
  moves the search path per test under its own mutex.
  The guard also removes every inherited `GIT_*` variable (a hook's or `git rebase -x`'s
  `GIT_DIR`/`GIT_INDEX_FILE`/`GIT_WORK_TREE`, `GIT_CONFIG_PARAMETERS`, `GIT_AUTHOR_*`, …) and
  sets an empty `GNUPGHOME` and `LC_ALL=C` (#282).
- git CLI twins: a test that runs the `git` CLI starts it with `test_support::git_command(dir)`
  or `test_support::git(dir, args)`, not `Command::new("git")` (#282). Only a bare
  `git --version` availability check may skip the helper. The helper applies the same
  isolation to the command itself (it removes inherited `GIT_*` variables and sets the hermetic
  `HOME`, `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_NOSYSTEM=1`, `GNUPGHOME` and `LC_ALL=C`), so it holds
  even where a test changed the environment.
- External tools (#1113): a test that needs a tool the workspace doesn't build (the `git` CLI,
  `gpg`, `ssh`/`ssh-keygen`/`ssh-agent`/`ssh-add`, Git for Windows' `sh.exe`) starts with
  `if !test_support::require_tool("git") { return; }` (`test_support::require(what, found)` for
  something that isn't a program on PATH). Locally a missing tool skips the test with a note on
  stderr, written past the test harness's capture so it shows for a passing test; under CI (`CI`
  set) it fails the test, so a runner image that drops a tool can't turn its tests into passes.
  The only deliberate skips left are the gpg tests on Windows and the read-only checks as root.
- Lock-wait races: a test that changes the repository while a worker waits for the state lock
  uses `Worker::spawn_with_pause_on_lock_wait` (test-only) and `PauseControl`, not a fixed
  sleep: the worker stops when it first finds the lock busy, and its wait starts after `go`
  (#274).
- `frontend`: Vitest + Testing Library, mocking `RepoClient` (a real interface seam). Tests
  build the fake with `frontend/src/test/fakeRepoClient.ts` (#499): a `Proxy` that answers the
  test's overrides and fails every other call with `not used in this test: <method>`, or in
  `"empty"` mode answers an empty value from its `EMPTY_RESULTS` table. A new `RepoClient`
  method needs no edit in the tests. `useAppState` tests use `transferClient` in
  `frontend/src/state/useAppStateTestClient.ts`, which adds an empty repository tracking
  `origin/main` on top.
- Accessibility (#1458): axe-core runs over the rendered app. `frontend/src/Accessibility.test.tsx`
  renders the workspace (graph, sidebar tree, changes, diff, commit box, a commit), every page
  of Preferences, the command palette and a menu, a form dialog, a confirmation, the operation
  log and both views of the merge editor; `frontend/src/test/axe.ts` fails on serious and
  critical violations. jsdom has no layout, so colour contrast and visible-text rules are left
  to the E2E suites: `e2e/specs/accessibility.spec.ts` checks the main window, a commit and
  Preferences in the light and the dark palette, and `extension/e2e/src/specs/accessibility.spec.ts`
  the extension's view and Preferences in VSCode's theme. A violation the checks accept is a
  `KNOWN_VIOLATIONS` entry, the same in all three helpers: one rule, a selector for the
  elements, and the reason or its issue. axe-core is MPL-2.0, an owner exception for dev and
  test use (`docs/LICENSE_COMPLIANCE.md`).
- Transport parity (#306): `frontend/src/ipc/transportParity.test.ts` calls every method of
  both `RepoClient` implementations with a mocked transport and records the backend name and
  params each sends; the params must match for every method both send (#504). It checks those names against four generated lists in `frontend/src/ipc/generated/`:
  the Tauri commands (`tauri-commands.json`), the sidecar methods (`sidecar-methods.json`),
  the methods the extension host answers itself (`extension-native-methods.json`) and the
  sidecar methods only the extension host may call (`extension-host-sidecar-methods.json`).
  Each list comes from one declaration in code (the `commands!` macro in
  `crates/tauri-app/src/main.rs`, the `methods!` macro in `crates/vscode-sidecar/src/dispatch.rs`,
  `NATIVE_METHODS` and `HOST_SIDECAR_METHODS` in `extension/src/sidecarBridge.ts`), and that
  code's own test suite fails when the checked-in file is out of date (rerun the failing test
  with `UPDATE_TRANSPORT_METHODS=1` to rewrite it; never in CI). Intended differences between the transports are explicit, commented allow-lists in the
  parity test. A new operation must reach both transports, or be added to an allow-list with a
  reason.
- DTO types (#306): the wire DTOs derive ts-rs's `TS` in test builds only. The shared ones in
  `repo_service::wire` use `#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]`: that
  crate's own tests derive it, and its `ts` feature, enabled only by the transports'
  dev-dependencies, lets their tests use the shared types too. ts-rs is never a normal
  dependency of the app or the sidecar (`cargo tree -e normal` shows it absent). The
  transport-specific DTOs use `#[cfg_attr(test, ...)]`. Three tests write the generated files
  and fail when a checked-in one is out of date (`UPDATE_TRANSPORT_METHODS=1` rewrites it):
  `wire_bindings_are_current` (`crates/repo-service/src/wire.rs`) writes
  `frontend/src/ipc/generated/wire-dto.ts`, and `dto_bindings_are_current`
  (`crates/tauri-app/src/commands/mod.rs`, `crates/vscode-sidecar/src/dispatch/tests.rs`) writes the
  transport-specific `tauri-dto.ts` and `sidecar-dto.ts`. They also fail when a listed DTO uses
  a type that is neither listed nor imported (`sidecar-dto.ts` imports `OpenRepoEntry` from
  `wire-dto.ts`). `frontend/src/ipc/dtoContract.ts` then requires each
  generated type to equal its hand-written type in `RepoClient.ts`, so `pnpm build` fails when a
  Rust field is renamed, retyped or made optional. The few intended differences are written out
  there. `dtoContract.test.ts` checks that every generated type is compared, and that no type
  name is generated in two files.
  - Limits and defaults (#497): `wire_bindings_are_current` also writes
    `frontend/src/ipc/generated/wire-constants.ts`: `MAX_CONTEXT_LINES`,
    `WHOLE_FILE_CONTEXT_LINES`, `COMMIT_MESSAGE_COLUMNS`, `CODE_FONT_SIZES`, `TAB_SIZES`,
    `AUTO_SPLIT_WIDTHS` (#1256), the
    `Default` of `config`'s `DiffSettings`, `CommitMessageSettings`, `FetchSettings`,
    `AppearanceSettings` (#615) and `UpdateSettings` (#630) serialized as their DTOs, and the
    commit search keys (`git_core::search::KEYS`). `RepoClient.ts` re-exports them; the frontend
    declares none of these values itself. `searchSyntax.test.ts` checks the search help's keys
    against `SEARCH_KEYS`.
  - Fields with a fixed set of names hold the `Serialize` enum itself (see "Wire DTOs"), so
    ts-rs generates their string-literal union. The `git-core`/`repo-service` enums derive
    `TS` behind the same `ts` feature (enabled only by dev-dependencies).
  - ts-rs reads the serde attributes, but it can't tell a `skip_serializing_if` field (sent
    only sometimes) from one that is always sent: mark it `ts(optional)`. On input, serde reads
    any missing `Option` field as `None`; the generated types describe what the frontend sends.
  - Not covered: answers that are plain strings, lists of strings or `null` (such as
    `get_commit_message` or `list_recent_repos`); the JSON-RPC notification envelopes (their
    `params` are the checked `TransferProgress`/`HookProgress`); and `read_file_version`'s
    `{ text }`, which only the extension host reads. The desktop app's `list_open_repos` returns
    a tuple, which `tauriRepoClient.ts` reshapes, so only its entries are compared; in VSCode the
    extension host answers it (#1128), and `frontendTypes.contract.test.ts` compares its
    `OpenRepos` with `RepoClient.ts`'s.
- Wire snapshots (#306): `wire_snapshots_are_current` in
  `crates/tauri-app/src/commands/wire_snapshots.rs` and
  `crates/vscode-sidecar/src/dispatch/wire_snapshots.rs` builds every output DTO from the same
  domain values (`crates/test-support/wire_fixtures.rs`, included by both with `#[path]`),
  through the same `From` impls and helpers the commands and handlers call, and
  from one case list (`shared_wire_cases` in `crates/test-support/wire_cases.rs`, also
  included with `#[path]`; each transport serializes the cases its own way and adds its own
  cases at named slots, #488), and
  compares the exact bytes with `crates/*/tests/wire/dto-snapshots.txt`, one
  `<dto>/<case> <json>` line per case. The fixtures cover every enum variant and both `None`
  and `Some` of every optional field: a fieldless enum's list and a data-carrying enum's
  `assert_every_variant!` patterns use an exhaustive `match`, so a new variant fails to compile,
  and a pattern without a case fails the test. The desktop file also pins the Tauri event
  names.
  - Encoding: Tauri sends `serde_json::to_string` of the value (command errors go through a
    `Value` first); the sidecar always goes through `serde_json::Value`, which sorts keys. The
    snapshot tests model this in a `wire()` function. For the sidecar it is checked end to
    end: `the_progress_relay_writes_the_snapshot_bytes` and
    `the_hook_relay_writes_the_snapshot_bytes` run the real relays into a buffer, and
    `crates/vscode-sidecar/tests/wire_dispatch.rs` compares the real binary's response lines
    with snapshot lines (`get_status`) and pins `read_file_version`'s `{ text }`. The Tauri side
    is not checked end to end (that would need a running webview).
  - `crates/vscode-sidecar/tests/wire_dispatch.rs` also pins the response line of every
    sidecar method called with no `params`, `{}` and `"x"`
    (`tests/wire/dispatch-responses.txt`): the missing-field and wrong-type error of every
    params struct, the JSON-RPC error encoding, and the answers of the methods that take no
    params, with `BROWSITORY_CONFIG_DIR` set to an empty temp dir.
  - Sidecar params: each arm of the `methods!` table names its handler's params struct, as in
    `"get_status" => get_status(RepoPathParams, repos)`. The macro reads the request's `params`
    into it with `serde_json::from_value` and answers a failure with the error's text, so
    handlers take the typed struct. That text names the struct (`expected struct
    RepoPathParams`), so renaming a params struct changes the wire. An arm with no params type,
    as in `list_recent_repos()`, ignores the request's `params`. `tests/params_errors.rs` pins
    more of this through the binary: wrong field types, a later or nested missing field, an
    unknown enum value, extra fields and positional arrays (accepted), and methods without
    params accepting anything. The params structs are not shared with the Tauri commands and
    have no generated TypeScript.
  - `shared_dtos_match_across_transports` (sidecar) requires every case of a shared DTO in both
    transports (transport-only DTOs are listed with reasons) and pins the cases whose bytes
    differ in `cross-transport-differences.txt`. Both transports build the shared DTOs with the
    same `repo_service::wire` code, so these differences come only from the serialization path
    (`key-order`).
  - Not covered: input-only DTOs, JSON-RPC envelopes other than those above, and the Tauri
    encoding path itself. Regenerate with `UPDATE_TRANSPORT_METHODS=1`, desktop app first.
- `extension`: Vitest with fake child-process and VSCode boundaries for JSON-RPC framing,
  native-method routing, process-loss recovery, webview security, and deterministic disposal.
- E2E: `tauri-driver` + WebdriverIO (`e2e/`) driving
  the built `tauri-app` binary as a black box — `cargo build --workspace --features
  tauri-app/custom-protocol` (the `custom-protocol` feature makes the binary load its embedded
  `frontend/dist` instead of the Vite dev server; plain `cargo build` stays in dev-server mode
  regardless of debug/release, so it can't be driven standalone). One flow per major feature
  area, added where a flow spans backend+frontend in a way unit tests can't catch; `App`
  (`frontend/src/state/useE2eAutoOpen.ts`) reads a `VITE_E2E_REPO_PATH` build-time env var to auto-open a fixture repo, since
  `RepoPicker`'s native folder dialog can't be driven through WebDriver. The same variable
  turns off the release notes dialog (`useReleaseNotes`) and the automatic update check
  (`UpdateBanner`), so E2E runs and the guide screenshots never contact the update endpoints or
  download a release bundle (#576); release builds don't set it. Outside E2E builds the automatic
  check runs only once `[updates] check_automatically` (`get_update_settings`, default on, #630)
  has been read as on; a failed read leaves it off. "Check for updates" (palette and the
  Preferences "Updates" section, both shown only when `main.tsx` passes the `updateBanner`, so
  never in VSCode) runs the check the banner registers through `state/updateCheck.ts`, whatever
  the setting. Before downloading, the banner compares the release's `minimumSystemVersions`
  (from `latest.json`'s raw JSON, which `release.yml` fills from
  `crates/tauri-app/minimum-system-versions.json`) with `RepoClient.getSystemVersion` (desktop
  only, the `get_system_version` command); a system below the floor gets the "last version"
  notice and the `unsupported` outcome instead of a download (#1513, `lib/systemFloor.ts`;
  docs/RELEASING.md's "Minimum system versions"). (Not Playwright:
  Playwright drives browser engines it manages itself and can't attach to a native
  Tauri/webkit2gtk window; `tauri-driver` is Tauri's own WebDriver bridge, the
  actually-supported E2E path.) All five pnpm projects (`frontend/`, `extension/`, `e2e/`,
  `extension/e2e/`, and `extension/publish/`, the locked `ovsx` that `release.yml` publishes to
  Open VSX with, #1110) pin the same exact pnpm 12 version in `packageManager` (#361), and the workflows'
  `pnpm/action-setup` steps name only the major (`version: 12`); pnpm switches to the pinned
  version itself, and each lockfile's first YAML document (the "env lockfile") records it with
  its integrity. A CI-vs-local pnpm major mismatch once broke `e2e/`'s frozen-lockfile
  install, so bump all five pins, the env lockfiles and the workflow majors together. pnpm 12
  runs no dependency build script unless the project's `pnpm-workspace.yaml` allows it
  (`allowBuilds`; an unlisted one fails the install): `extension/` allows `@vscode/vsce-sign`,
  `e2e/` allows `esbuild` and denies `edgedriver`/`geckodriver` (their postinstall only
  downloads a driver when `*_AUTO_INSTALL` is set), `extension/publish/` denies
  `@vscode/vsce-sign` (publishing a packaged `.vsix` doesn't need it); `frontend/` and
  `extension/e2e/` need none.
  pnpm's `minimumReleaseAge` default (1 day) applies to installs too: a lockfile entry
  published less than a day ago fails `--frozen-lockfile`.
  - Elements that unmount: waiting for a row, menu or dialog to disappear, or clicking one that
    may re-render, goes through `e2e/support/dom.ts` (`waitUntilGoneInPage`, `clickInPage`),
    which query and act inside one `browser.execute` (`waitUntilInPage` for the opposite wait).
    WebdriverIO's own `waitForExist({ reverse: true })` looks the element up and inspects it in
    separate round trips; once React unmounted it, WebKitWebDriver failed with a stale-element
    error on every retry until the wait timed out (#182), so retrying doesn't help.
    `waitForDisplayed({ reverse: true })` on an element that stays mounted is fine. After a
    commit made through the UI, wait on the repository (`e2e/support/git.ts`), not on a row
    whose text may already match something else. Before a spec runs git again after a rebase or
    history edit, also wait for `appIdle()` (`e2e/support/app.ts`): the history already reads as
    expected once the last step lands on the detached HEAD, before the rebase moves the branch
    there. A commit made in that window races the rebase's finish, and a finish that fails rolls
    back over it (#1518, #1539).
  - Blocked buttons and prefilled fields: a `ReasonButton` that can't run is `aria-disabled`,
    not `disabled`, and ignores clicks, so `waitForEnabled` doesn't wait for it; click it with
    `clickInPage`, which waits until it is neither (#790). A field that starts with text (a
    reword or combined message) is set with `setValueInPage`, not `setValue`: WebKitWebDriver's
    clear fires no `input` event, so a render before the first keystroke puts the old text back
    and the typed text is appended to it (#783, #791). `setValue` on an empty field is fine.
  - Shared spec helpers (#500): specs run the git CLI only through `e2e/support/git.ts`
    (`git(cwd, ...args)` returns trimmed output and throws with git's stderr; `gitIn(repo)`
    binds a repository; `gitWith` keeps output untrimmed or discards it). The VSCode specs
    use the same runner (#524): it lives in `extension/e2e/src/support/git.ts` (Node built-ins
    only, for the same `rootDir` reason as `fixtureRepo.ts` below), and `e2e/support/git.ts`
    re-exports it next to its WebDriver waits. The child inherits
    the runner's environment, so the run's isolated HOME and git config reach it.
  - Isolated home (#1112): `extension/e2e/src/support/isolatedHome.ts`'s `isolateHome(root)`
    empties `root` and points `HOME`, the XDG dirs, `GIT_CONFIG_GLOBAL` (an empty file) and
    `GNUPGHOME` (mode 0700) into it, sets `GIT_CONFIG_NOSYSTEM=1`, and drops `SSH_AUTH_SOCK`,
    `SSH_AGENT_PID` and every inherited `GIT_*` variable, for the process and all it starts.
    `wdio.conf.ts`'s `onPrepare` (also the screenshot runs'), `runTests.ts` and
    `runVsixSmoke.ts` call it before their first git command; `sidecarBridge.real.test.ts`
    builds the same environment for its sidecar. It is the E2E counterpart of
    `hermetic_git!`, except that the app's libgit2 still reads the system config. `wdio.conf.ts`
    resolves `~/.cargo/bin/tauri-driver` into `TAURI_DRIVER_PATH` first.
  - Fixture lock (#1144): both suites keep their fixtures at fixed paths under `os.tmpdir()`
    (the Tauri suite's repository path is built into the frontend). Before anything is deleted,
    `onPrepare` and `runTests.ts` take `extension/e2e/src/support/fixtureLock.ts`'s lock, a
    folder in the temp dir that appears whole by `rename` and records the run's pid, folder and
    start time; a live holder stops the new run with those, a dead one is taken over. The Tauri
    suite also reaps this worktree's leftovers and checks ports 4444/4445 in `onPrepare`, so a
    run with another `TMPDIR` stops there too, and `beforeSession` checks the ports before it
    resets anything. WebdriverIO logs an error thrown by `onPrepare` and starts the specs
    anyway unless it is a `SevereServiceError`, so `onPrepare` turns every error into one
    (`stopRunOnError`); an error in `beforeSession` doesn't stop the session request either.
    `wdio.conf.ts` sets `waitforTimeout` to `UI_TIMEOUT` (`e2e/support/timeouts.ts`, 10 s), so
    a wait passes `timeout` only when it needs longer, as a named constant (`SLOW_UI_TIMEOUT`,
    `RESTART_TIMEOUT`, or a spec's own). `e2e/support/app.ts` holds `waitForAppReady`, the
    retrying `openPalette` and `appIdle` (no action running: the workspace isn't `aria-busy`). The fixture repository set-up (`initFixtureRepo`, the "Test User"
    identity) is one file, `extension/e2e/src/support/fixtureRepo.ts`, which both suites
    import: there because `extension/e2e/` compiles with `rootDir: "src"` and can't import
    from outside it, while `e2e/` runs TypeScript through tsx and can. Keep it to Node
    built-ins.
  - Harness hardening (#182): `wdio.conf.ts` starts `tauri-driver` in its own process group,
    which also holds WebKitWebDriver and the app, and records the group id in
    `target/e2e-tauri-driver.pgid`. `afterSession` SIGTERMs the group, waits up to 5 s and
    SIGKILLs it. `beforeSession` reaps (and logs) only what an aborted earlier session of this
    worktree left: that recorded group, this worktree's app binary running under WebDriver
    automation without its WebKitWebDriver, or a WebKitWebDriver on port 4445 without its
    tauri-driver (Linux, via `/proc`). A driver port still held by anything else fails the
    session with "port … is in use by another process" rather than being killed. It then waits
    for ports 4444 and 4445, and every session logs `[e2e] session start: N ms`. CI runs the
    suite under `dbus-run-session`: without a session bus each session start waited ~31 s.
  - Process tests (`git-core/src/process.rs`): each check that a timeout or Cancel kills a
    hook's background process has a negative control showing the check fails without the
    process group (Unix) or job object (Windows), and the `/dev/tty` check runs the test binary
    again under a pty it creates, so it discriminates without a terminal on CI (#179).
- E2E for the VSCode extension (`extension/e2e/`, a standalone pnpm package, sibling to but not
  a workspace member of `extension/`): `@vscode/test-electron` launches a real Extension
  Development Host against the unpacked dev-mode extension and drives `vscode.*` commands
  directly (`browsitory.open`, staging, commit) via Mocha specs under `extension/e2e/src/specs/`,
  mirroring `e2e/`'s one-flow-per-feature-area black-box pattern (currently: open repo → stage a
  file → commit → see it in history). The webview panel itself isn't reachable through
  `vscode.*` APIs, so `extension/e2e/src/support/webviewPage.ts` attaches over a hand-rolled raw
  Chrome DevTools Protocol connection (Node's built-in `WebSocket`/`fetch`, no browser-automation
  library — an initial `playwright-core`-based attempt was fully removed after proving unable to
  reliably locate VSCode's nested webview content frame, which sits behind an outer sandbox
  wrapper frame with no DOM of its own; see `docs/tasks/phase-6/d-02-vscode-e2e-harness.md` for
  the two bugs that shape found and fixed). `extension/e2e/src/runTests.ts` is the outer harness:
  it sets `GSETTINGS_BACKEND=memory`/`GIO_USE_PROXY_RESOLVER=dummy` and best-effort `pkill`s any
  leftover `dconf watch` process before launch, then picks a dynamically free CDP port, to
  mitigate a GTK/GLib proxy-resolver helper that can otherwise squat the debug port. CI runs it
  under `xvfb-run` as its own `e2e-vscode` job (`.github/workflows/ci.yml`), parallel to `e2e`.
  It and the packaged-VSIX smoke test (`runVsixSmoke.ts`, the `vsix-smoke` job) get VSCode from
  `extension/e2e/src/support/vscodeDownload.ts` (#918): in CI the version is pinned by
  `ci.yml`'s `BROWSITORY_E2E_VSCODE_VERSION` (Renovate proposes each new stable release) and
  `actions/cache` keeps `.vscode-test/vscode-linux-x64-<version>`, so a warm run makes no
  request to the update service; a failed lookup or download is retried with backoff.
  Unpinned (a local run), test-electron picks the latest stable release that satisfies
  `engines.vscode`. The helper's unit tests run with `pnpm --ignore-workspace test:unit`.
- Mutation testing (`ci.yml`'s `mutants` job, pull requests and dispatched runs only,
  informational): cargo-mutants mutates the lines a PR changes under `crates/git-core/src/` and `crates/repo-service/src/` and
  runs that package's tests against each mutant. A *missed* mutant is a code change no test
  noticed. It measures whether new tests check the behaviour or merely run the code — the risk
  when the same agent writes a test and the code it tests. It is not a required check and its
  steps never fail it. It posts the counts and the missed and timed-out mutants as one sticky
  PR comment (marked `<!-- mutants-report -->`, updated on re-runs; not for fork PRs or
  dispatched runs), repeats them in the run summary, and uploads the full `mutants.out` as an
  artifact. When the changed lines hold no mutants (only test code, for instance), cargo-mutants
  exits 0 without a `mutants.out` and the comment says no mutants were generated (#1201).
  Agents triage that comment (see `AGENTS.md`'s "Testing conventions"). To
  reproduce locally: `git diff origin/main...HEAD > pr.diff && cargo mutants --in-diff pr.diff
  --package git-core --package repo-service`. Frontend and extension code are not covered.
- Removed assertions (`ci.yml`'s `removed-assertions` job, pull requests and dispatched runs
  only, informational, #310): `scripts/report-removed-assertions.py` reads the PR's diff and
  lists every assertion line it removes or rewrites in a test file (`assert*!` in `crates/`,
  `expect(`/`assert` in `*.test.*` and `*.spec.*`, asserts in `scripts/test_*.py`; only a
  multi-line assertion's first line). A changed assertion shows as removed and added. Like the
  mutants report it posts one sticky comment (`<!-- removed-assertions -->`, created only when
  something is found) and the run summary, and never fails. It covers what mutation testing
  can't see: a test loosened in the same PR as the code. Agents answer it in the PR (see
  `AGENTS.md`'s "Task workflow").
- Skipping unaffected jobs (`ci.yml`'s `changes` job): a pull request runs only the build and
  test work its changes can affect. The `changes` job diffs the PR's merge commit against its
  base and decides with two allowlists of paths known not to matter, so any other path runs
  everything:
  - No Rust: `frontend/` (except `frontend/src/ipc/generated/`, which Rust tests compare their
    DTOs against), `extension/`, `e2e/`, `CHANGELOG.md` and everything docs-only. The three
    `rust` jobs then skip their steps.
  - Docs only: `docs/` (except a file named in `frontend/`, `extension/`, `e2e/`, `crates/` or
    `scripts/`, such as `docs/guide/search.md`, which a frontend test imports), `changelog.d/`,
    `README.md`, `CONTRIBUTING.md`, `AGENTS.md`, `CLAUDE.md`, `PRIVACY.md` and `mkdocs.yml`.
    `rust`, `frontend`, `extension`, `e2e`, `e2e-vscode` and `vsix-smoke` then skip their steps;
    `audit`, `licenses` and `changelog` always run in full. `CHANGELOG.md` and
    `THIRD_PARTY_NOTICES.md` are not docs: the frontend and the packages read them.

  Those jobs are required checks, so they never skip themselves (a skipped matrix job reports
  one unexpanded check, and `rust (ubuntu-latest)` would never report): they run, skip every
  step and finish green in seconds. They skip only on an explicit "false" from `changes`, so if
  that job fails, everything runs. Pushes to main, the weekly schedule and dispatched runs
  always run everything. A new push to a pull request cancels that pull request's older run;
  other runs are never cancelled. A new test or build step that reads a file outside `crates/`
  (Rust) or under `docs/` (any job) must take that path off the matching allowlist.

### Credential release acceptance

Run this manual check only with disposable repositories, accounts, tokens, and SSH keys. Never
put a token in a remote URL, Git config, issue, screenshot, or terminal transcript.

1. Create a disposable HTTPS remote and a local repository, then add the remote in Browsitory.
   Open its credentials, select **HTTPS token**, enter the disposable username and test token,
   and save. Fetch twice; both fetches must succeed without requesting credentials again.
2. Forget the HTTPS credential and fetch once more. The app must say **Save an HTTPS token for
   this remote before retrying.** It must not show a libgit2 callback error or the remote URL.
3. Create a separate disposable SSH remote, load its disposable private key into the local SSH
   agent, select **SSH agent** in that remote's credentials, then fetch and push. SSH-agent mode
   must show no token field and must not access the HTTPS credential store.
4. Inspect the local `.git/config`, the app's visible error, and transfer-progress UI after each
   step. Config may contain only `browsitory.remote.<name>.auth-mode` and, for HTTPS, the
   non-secret username. Confirm the test token is absent from config, progress, errors, and all
   visible UI before treating the release as accepted.

## Current scope

Full Git GUI feature set: repo view (log/diff/stage/commit), branch management, stash, merge
conflict resolution, interactive rebase, blame, multi-branch commit graph, push/pull/fetch with
progress, multi-remote and tag push, OS-keychain credentials, worktrees, submodules, reflog, and
GitHub/Bitbucket PR integration — all reachable identically from the Tauri desktop app and the
VSCode extension via `RepoClient`. Design system (tokens, layout primitives, iconography) is
rolled out across the core commit-review views; extending it to the rest is in progress.

For what shipped when, see `CHANGELOG.md`. For in-flight and planned work, see the GitHub
issues and the newest plans in `docs/superpowers/plans/`.
