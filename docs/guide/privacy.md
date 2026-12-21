# Privacy

Browsitory collects no data about you. It has no telemetry, no analytics, no crash reports and
no account. It doesn't send us your repositories, your file names or how you use the app.

This page lists every connection Browsitory makes, and everything it keeps on your computer, so
you can check that claim. It covers the desktop app, the VSCode extension and this user guide
site. It follows the transparency rules of the EU General Data Protection Regulation (GDPR) and
similar laws.

!!! note "Who is responsible"
    Browsitory is a free, non-commercial open-source project by Rene Langer, who is responsible
    for this notice. Questions about this notice or your data:
    [privacy@browsitory.com](mailto:privacy@browsitory.com). Please don't send privacy requests
    as GitHub issues: issues are public.

## In short

- Browsitory talks only to the servers you choose (your Git remotes and, if you set it up,
  GitHub's or Bitbucket's pull request API) and to GitHub, to look for updates of the desktop
  app (you can turn the automatic check off).
- Everything else stays on your computer: your settings, your recent repositories, a log file
  and some state inside each repository's `.git` folder.
- Tokens and passwords go to your system's credential store, never into a file of ours.

## Connections Browsitory makes

Each connection below goes from your computer straight to the server named. Browsitory has no
server of its own, so we never see this traffic. Like any server, the one you connect to sees
your IP address and the time of the request; what else it learns is listed for each.

The update check and the pull request connections are encrypted with TLS that offers the hybrid
post-quantum key exchange X25519MLKEM768 first (falling back to X25519 and the NIST curves when
the server doesn't support it).

### Update check (desktop app only)

By default the desktop app checks for a new version when it starts, then every 6 hours while it
runs. When a check fails, it tries again after 10 minutes, then after longer waits up to 3
hours. You can turn this off (see below); then it checks only when you click **Check for
updates**.

- **Where:** first `github.com` (the file `latest.json` of the latest Browsitory release,
  which GitHub serves from `release-assets.githubusercontent.com`), and, only when that fails,
  the same file on this site, `rene-langer.github.io`. All are run by GitHub.
- **What they see:** your IP address, the time, and a request header naming the update
  library (`tauri-plugin-updater` and its version). The request says nothing about you or your
  repositories.
- **When there is an update:** the app downloads it from GitHub's release files (through
  `api.github.com`, which hands the download to `release-assets.githubusercontent.com`) and
  checks its signature. This request carries no token. It installs the update only when you
  choose **Restart to update**.
- **Turning it off:** clear **Check for updates automatically** under **Updates** in
  **Preferences** (`check_automatically = false` under `[updates]` in `config.toml`). The app
  then makes no update request until you click **Check for updates** there or run it from the
  command palette, and only that once. The VSCode extension never checks for updates itself:
  your editor does that (see below).

GitHub's handling of this data: the
[GitHub General Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).
We see only how often each release file was downloaded, not by whom.

### Your Git remotes

Fetch, pull, push and clone connect to the remotes you added, over HTTPS or SSH, and send what
Git sends: the commits you push, and your token or SSH key to sign in. An SSH key's
passphrase you type is used for that one connection and never stored or sent. When you trust a
server's host key, Browsitory adds it to `~/.ssh/known_hosts`, as `ssh` does. A token goes only to
the host it is for: one typed in the clone dialog isn't sent to another host when the server
redirects the clone there. Cloning with
submodules, or initializing or updating a submodule, also connects to the submodule's address
that the repository names in its `.gitmodules` file. With **Fetch
automatically** turned on (off by default), Browsitory fetches the open repository's remotes
in the background at the interval you chose. No other server is involved. The server's owner
(for example GitHub, GitLab, Bitbucket or your company) handles that data under its own terms.

For an HTTPS remote without a token saved in Browsitory, the credential helpers your git config
names (Git Credential Manager, `osxkeychain`, `gh` …) run on your computer, as for `git fetch`:
they get the remote's protocol and host (and path, with `credential.useHttpPath`), answer with a
user name and password, and are told afterwards whether the server took them. What they contact
and keep is up to them (see
[Signing in to HTTPS remotes](branches-and-remotes.md#signing-in-to-https-remotes)).

In a repository that uses Git LFS (set up in your own Git config, as `git lfs install` does),
a checkout that needs an LFS file you don't have yet downloads it from the remote's Git LFS
server, and a push uploads the LFS files of the commits it sends, as Git LFS does. That server is
the one the remote's address, `remote.<name>.lfsurl`, `lfs.url` or the repository's
`.lfsconfig` file names, usually the remote's own host; for an SSH remote Browsitory first asks
the remote's SSH server for it (`git-lfs-authenticate`). The same token or credential helper
signs in as for the remote (on a clone, the token typed in the clone dialog, sent only to the
clone address's host), and your proxy and certificate settings apply.

A remote's `https://` or `http://` address that holds a user name, token or password (written
by Git or another program, since Browsitory refuses such addresses) is shown with `***` in their
place. Browsitory sends them only to that remote, as Git does, and never shows or logs them.

### Pull requests (only if you set them up)

When you connect a pull request card to GitHub or Bitbucket with a personal access token,
Browsitory asks the forge's API for the repository's pull requests, and creates the ones you
ask for. It connects to `api.github.com` for GitHub remotes and `api.bitbucket.org` for
Bitbucket remotes. The request carries your token, the repository's owner and name, and the
pull request you create (title, description, branches). Until you connect, Browsitory doesn't
ask these APIs for pull requests (the update download above also goes through
`api.github.com`, without a token).

The connection is per forge, not per repository: once you connect GitHub (or Bitbucket) in one
repository, Browsitory uses the same account and token for every repository with a remote on
that forge, including ones you open later. It lists a repository's pull requests without a
click as soon as the repository opens, whenever the **Pull requests** section and that
remote's card are expanded, and again each time you expand the section or the card. To stop
this, collapse the section or choose **Disconnect** in a card's **…** menu.

??? note "Details"
    The **Pull requests** section starts collapsed. Each remote's card starts expanded. Both
    remember whether you expanded or collapsed them for every repository, not one at a time: a
    card's choice applies to all remotes with the same name, such as `origin`. Turning the
    section off with the gear button at the top of the sidebar also stops the listing; hiding
    the whole sidebar doesn't. **Disconnect** forgets the token for every repository on that
    forge.

### Links you open

**Open user guide** in the command palette, the user guide button in the release notes, a
pull request's link, and **Open on GitHub** (or GitLab, Bitbucket, Gitea, Forgejo) for a commit,
file, line or branch open in your web browser. Your browser then connects to that site
(`rene-langer.github.io` for the user guide, your forge for the others), as with any link. The
forge page comes from your remote's URL, without its user name or password; Browsitory doesn't
contact the forge to build it, and **Copy link** only puts the link on your clipboard.

### Programs you set up

Browsitory runs some programs that you choose or that the repository asks for: Git hooks, your
editor, terminal, diff and merge tools, the [SSH program](external-tools.md#ssh-program) for
SSH remotes, GPG or SSH to sign commits, and
[your own commands](user-commands.md). What those programs do on the network is up to them.
When Git is installed, Browsitory also runs `git maintenance run --auto` after commits, fetches
and merges, as Git does, to repack the repository
([Repacking](branches-and-remotes.md#fetching)); it works on the repository only.

## Data kept on your computer

None of this leaves your computer through Browsitory, and we can't see it. The undo history is
the one thing a Git command of yours can copy elsewhere: see below.

| What | Where |
|---|---|
| Settings: recent, pinned and open repositories, workspaces, branch filters, merge choices, diff, commit message, tool, SSH program, fetch, update and keyboard shortcut preferences, your own commands, the last version whose release notes you saw | `config.toml` in Browsitory's config folder (see below), and a `config.toml.lock` beside it (no data: up to 64 zero bytes, one more with each save) that keeps two saves from overwriting each other |
| Display choices: theme, panel sizes, which sidebar sections are shown and which are open, recent commands, the **Preferences** group you saw last, and view choices (**Split view**, **Show whole file**, the merge editor's layout, a flat or tree file list, one diff or all diffs stacked, **Show lines changed**, the graph's order, date column and stashes, search results in the graph or as a list, whether a new branch is checked out). Per repository: recent searches, recent commit messages, the commit message you are writing (with its co-authors, until you commit or clear it), the last 5 branches you switched to, and the **Fetch automatically** and **Prune** choices. The account name each pull request provider is connected with (not the token) | The app's web storage (`localStorage`) |
| HTTPS tokens for Git remotes and pull request tokens | Your system's credential store: Keychain on macOS, Credential Manager on Windows, the Secret Service (for example GNOME Keyring or KWallet) on Linux, under the names `com.browsitory.git` and `com.browsitory.forge` |
| Undo and redo history, a paused rebase, cherry-pick or revert | Inside each repository: the folder `.git/browsitory/` (in a linked worktree, `browsitory/` in that worktree's own Git folder, `.git/worktrees/<name>/`) and Git references under `refs/browsitory/`, shared by all worktrees |
| How you sign in to each remote: HTTPS token or SSH agent, and the HTTPS user name (not the token) | The repository's Git config (`.git/config`), under `browsitory.remote.<remote name>` |
| A log file of errors and warnings, up to 2 MB, with up to 5 older copies (desktop app) | `browsitory.log` in the app's log folder, see [Troubleshooting](troubleshooting.md) |
| The [operation log](operation-log.md): the last 500 operations in each repository, with their parameters, errors and the output of hooks, signing programs and your own commands (16 KB each), without credentials | Memory only, while the app runs; never written to disk, cleared when you quit |

The log file holds errors, warnings and a few notes: at each start the app's version, the
operating system and its architecture and the libgit2 version; failed commands; problems with
Browsitory's own files (undo history, a paused rebase); skipped or failed hooks, without what
they printed; and a crash of a background thread, with the repository's path and the program's
stack (function names, no data). A message can contain a file path, a branch name or a remote's
address, without the user name and password of any URL or the value of any `Authorization`
header, and never file contents or a token. It stays on your computer until you attach it to a
bug report. Browsitory writes no other log files.

The web storage holds the path of each repository it remembers something for, the text of
your recent searches and commit messages, the commit message you are writing with the names and
email addresses of its co-authors, and the names of the branches you switched to recently
(branch names can carry ticket numbers or customer names). When a repository leaves
**Recent repositories**, these entries and its **Fetch automatically** and **Prune** choices
are deleted: at once when you remove it from the list (or **Locate…** it elsewhere), and the
next time the list is shown when it drops off the end of the list, unless it is open in a tab.

The operation log can hold what your hooks print, file and branch names, commit messages and
remote addresses. It removes the user name and password from every URL and the value of every
`Authorization` header, and never records a token. It lives only in the running app (in the VS
Code extension, in its helper process) and goes when you quit.

The undo history holds snapshots of your uncommitted and untracked files (those that aren't
ignored) and of changes you discarded, kept in the repository under the Git references
`refs/browsitory/`. Browsitory's own pushes never send them, but anything that copies every
reference of a repository does: `git push --mirror`, `git bundle create … --all`, a
`git clone --mirror` of the folder, and backup or migration tools built on them. A file you
never committed, such as an untracked `notes.env` with a key in it, then reaches whoever can
read the copy. Before such a transfer, run **Clear undo history…** from the command palette (in
each worktree's tab), or delete the references as in step 4 below. See
[Undo and redo](undo-redo.md#what-the-undo-history-keeps-and-clearing-it).

### Deleting it all

Uninstall the app, then delete what you want to remove:

1. **Settings:** the config folder, `~/.config/browsitory` on Linux,
   `~/Library/Application Support/com.browsitory.Browsitory` on macOS,
   `%APPDATA%\browsitory\Browsitory` on Windows.
2. **Web storage, log files and downloaded updates (desktop app):** every folder named
   `com.browsitory.desktop` (or `com.browsitory.app`, from version 0.3.x and older) in
   `~/.local/share`, `~/.config` and `~/.cache` on Linux; in `~/Library/Application Support`,
   `~/Library/Caches`, `~/Library/Logs`, `~/Library/WebKit` and `~/Library/HTTPStorages` on
   macOS; in `%APPDATA%` and `%LOCALAPPDATA%` on Windows.
3. **Tokens:** before you uninstall, use **Forget HTTPS credential** in a remote's
   credentials dialog and **Disconnect** in a pull request card's **…** menu. Or delete the entries named
   `com.browsitory.git` and `com.browsitory.forge` in your system's credential store.
4. **Per repository** (this also deletes undo history; **Clear undo history…** in the command
   palette deletes the undo history of the open worktree alone): delete `.git/browsitory/` (and
   `.git/worktrees/*/browsitory/` for linked worktrees), run
   `git for-each-ref --format="delete %(refname)" refs/browsitory/ | git update-ref --stdin`,
   and for each remote run `git config --remove-section browsitory.remote.<remote name>`.

If you set `XDG_CONFIG_HOME`, `XDG_DATA_HOME` or `XDG_CACHE_HOME` on Linux, look there instead
of `~/.config`, `~/.local/share` and `~/.cache`.

## The VSCode extension

The extension works the same way, with these differences:

- It never checks for updates and makes no connection of its own beyond those above (your
  remotes, and the pull request APIs if you set them up). VSCode, or your editor, installs and
  updates it from the
  [Visual Studio Marketplace](https://marketplace.visualstudio.com/) or
  [Open VSX](https://open-vsx.org/), under their own privacy terms. Open VSX is run by the
  Eclipse Foundation in Europe
  ([its privacy policy](https://www.eclipse.org/legal/privacy/)).
- It sends no telemetry, so VSCode's `telemetry.telemetryLevel` setting has nothing to turn off.
- It shares the settings file and the credential store with the desktop app, except for the
  open tabs: each VSCode window keeps its own (the paths of its open repositories, their
  workspaces and the active tab) in VSCode's storage for that window, and never reads or
  writes the desktop app's. When the two are different versions, the older one keeps the
  settings it doesn't know when it saves the file, and a setting value it doesn't know counts as
  that setting's default for it (the file stays as the newer version wrote it until you change
  that setting).
- Its web storage, the last version whose release notes you saw, and the messages in its
  "Browsitory" output channel are kept by VSCode, in VSCode's own folders. The extension writes
  no log file of its own.

## This user guide site

The site is hosted on GitHub Pages, so GitHub sees your IP address and the pages you visit
([GitHub's privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)).
GitHub keeps this in its server logs. The legal basis is our legitimate interest in serving the
site (GDPR Art. 6(1)(f)).

Your browser connects to no other server. The link to the repository in the header and the
edit links on each page are plain links: they fetch nothing until you click them. The site uses
no cookies, no analytics and no web fonts from other servers. Your browser keeps your light or
dark choice in its own storage for this site.

## Transfers outside the EU

GitHub and Microsoft (the Visual Studio Marketplace), Atlassian (Bitbucket), Cloudflare and
Google (the privacy email, see below) may process data in the US. These transfers rely on the
EU-US Data Privacy Framework and standard contractual clauses, under each provider's own terms.

## Your rights

Browsitory collects no personal data, so the app gives us nothing about you to copy, correct
or delete. You control everything Browsitory keeps on your computer, and the steps above remove
it.

The one thing we hold is email you send to
[privacy@browsitory.com](mailto:privacy@browsitory.com):

- **What:** your message and your email address.
- **Why:** to answer you.
- **Legal basis:** our legitimate interest in answering questions about this notice (GDPR
  Art. 6(1)(f)), or, when you ask to exercise your rights under the GDPR, our legal duty to
  answer (Art. 6(1)(c)).
- **Who handles it:** Cloudflare Email Routing forwards the mail to a Google (Gmail) mailbox.
- **How long:** we delete it once your request is settled, unless a law requires us to keep it
  longer.

You can ask for a copy of this email, or for it to be corrected or deleted.

For data held by GitHub, Bitbucket, the Marketplace, Open VSX or the host of your remotes,
contact that provider: they decide how it is processed. For any question about this notice,
write to [privacy@browsitory.com](mailto:privacy@browsitory.com). You can also complain to the
data protection authority where you live.

## Changes to this notice

This notice changes when Browsitory's behaviour does. The project's
[changelog](https://github.com/rene-langer/browsitory/blob/main/CHANGELOG.md) records each
change. A check in the project's CI fails when the code names a server that this page doesn't
list.

*Last updated: November 2026.*
