# Security policy

> **Draft.** Values marked **[owner: confirm]** are placeholders the maintainer has yet to
> decide.

## Reporting a vulnerability

Report security problems privately through GitHub's private vulnerability reporting:
open the repository's **Security** tab and choose **Report a vulnerability**, or go straight to
<https://github.com/rene-langer/browsitory/security/advisories/new>. You need a GitHub account.

**Don't open a public issue, discussion or pull request** for a vulnerability: until a fix is
released, the details would help an attacker more than anyone else.

A useful report says:

- which version you used (desktop app or VSCode extension, and the platform);
- what an attacker can do, and what they need first (for example: the victim opens a crafted
  repository, or clones from a malicious server);
- the steps or a repository that reproduces it.

## Supported versions

Only the latest release gets security fixes, for both the desktop app and the VSCode extension.
**[owner: confirm]** Fixes ship as a new version (usually a patch release); older versions get
no backports. The desktop app checks for updates by itself unless you turned that off, and the
extension updates through its marketplace; a `.vsix` installed by hand has to be updated by
hand. See
[Compatibility and support](docs/guide/compatibility.md) for the support window.

| Version | Security fixes |
|---|---|
| Latest release | Yes |
| Any older release | No: update to the latest |

## Scope

In scope:

- the desktop app (all installers: `.exe`, `.msi`, `.dmg`, `.AppImage`, `.deb`, `.rpm`);
- the VSCode extension and the `vscode-sidecar` program it ships;
- the update channel: the updater manifest (`latest.json`), its signature check, and the
  downloaded bundles;
- the release artifacts on the GitHub releases page and in the extension marketplaces, and the
  workflows that build them.

Examples of what counts: code that runs when you open or browse a repository beyond what git
itself runs (hooks, filters and tools you configured, see [Hooks](docs/guide/hooks.md) and
[External tools](docs/guide/external-tools.md)); credentials or tokens leaking to a host they
weren't meant for, to a log or to another process; a way to make the app install an update not
signed with the release key; a page in the app's window or the extension's webview reaching
the backend in ways it shouldn't; writes outside the repository a command was asked to change.
**[owner: confirm the list]**

Out of scope:

- bugs in git or libgit2 themselves. Report those upstream, or privately here if you aren't sure
  where the problem lies: the maintainer forwards an upstream bug to its project;
- behaviour that matches git's, such as running the hooks `core.hooksPath` points to, or the
  filter and diff drivers a repository's configuration names;
- problems that need an attacker who already controls your user account or your computer;
- missing hardening without a demonstrated attack (no specific header, no code signing
  certificate on the installers yet).

## What to expect

Browsitory has a single maintainer, so everything below is best effort, not a guarantee:

- an acknowledgement within about **7 days** **[owner: confirm]**;
- an assessment, and a fix plan if it is a vulnerability, as soon as practical;
- the fix released as a new version, then a GitHub Security Advisory published with credit to
  you (unless you prefer not to be named). Where it applies, GitHub assigns a CVE through the
  advisory. **[owner: confirm]**

Please keep the details private until the advisory is published. If a fix takes longer than
**90 days** **[owner: confirm]**, we agree on a disclosure date together.
