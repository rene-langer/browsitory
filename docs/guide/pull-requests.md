# Pull requests

For GitHub and Bitbucket remotes, open **Pull requests** in the sidebar. Each remote has its own
card, titled with the provider, the repository and the remote ("GitHub: acme/widget (origin)").

**Connecting.** Until you connect, a card offers only **Connect to GitHub…** (or **Connect to
Bitbucket…**). The dialog asks for your account name and a personal access token; Bitbucket needs
a repository or workspace access token, not an app password. If saving the token fails, the
dialog says why. The token goes to your system's credential store, and the account name is
remembered, so every card for that provider is connected from then on, in every repository
you open (see [Privacy](privacy.md#pull-requests-only-if-you-set-them-up) for what that sends).

**Pull requests.** A connected card lists the repository's pull requests by itself each time you
open it: the number and title, then the source and target branches, the author and the state.
Click a pull request's link button to open it in your browser. **New pull request…** opens a
dialog for the title, an optional description, the source branch (the current branch at first)
and the target branch (`main` or `master` at first). If creating it fails, the dialog says why
and keeps what you typed.

The card's **…** menu has **New pull request…**, **Refresh** (list again) and **Disconnect**,
which forgets the token and hides the list.

**Checking out a pull request.** Each pull request's **…** button (or a right-click, the Menu
key or Shift+F10 on its row) has **Check out pull request** and **Fetch only**. **Check out pull
request** fetches the pull request's commits and switches to a local branch for it,
`pr/<number>-<source branch>` (`pr/12-fix`): a new branch is made at the pull request's commit,
and a branch you already have is moved forward to it. When that branch has commits the pull
request doesn't have, you choose: **Reset pr/12-fix to the pull request** or **Keep it** (switch
to it as it is). The switch follows the usual rules (see [Switching with local
changes](branches-and-remotes.md#switching-with-local-changes)), and **Undo** takes the new or
moved branch back. **Fetch only** fetches the same commit and selects it in the graph, without
switching. In the command palette, **Check out pull request…** picks one of the listed pull
requests by number or title.

The section lists nothing until the repository has a GitHub or Bitbucket remote. Add one with
**Add remote…** in the **+** menu of the Branches section.

??? note "Details: checking out"

    On GitHub the commits come from the pull request's own ref (`refs/pull/12/head`), as
    `gh pr checkout` fetches them, so a pull request from a fork needs no remote for the fork;
    they land in `origin/pr/12`. When the source branch is in the same repository, it is fetched
    too and the local branch tracks it, so Pull and Push work as on any branch. Bitbucket has no
    pull request refs: a same-repository pull request fetches its source branch, and one from a
    fork fetches the fork's branch once, from the fork's URL on the same host (spelled like your
    remote's, with its credentials and settings), into `pr/12`, without adding a remote. The
    fetch shows in the transfer progress and the operation log like any fetch.

    A branch that is checked out (here or in another worktree) is never moved: merge
    `origin/pr/12` into it to bring it up to date. A pull request whose ref the remote no longer
    has (a deleted fork on Bitbucket, a closed pull request whose branch is gone) says so and
    changes nothing.

??? note "Details"

    A remote whose https URL holds a user name (Bitbucket's copy URL,
    `https://alice@bitbucket.org/ws/r.git`) gets a card; the user name is neither shown nor sent.
    A remote whose URL holds a password, or a GitHub token in place of the user name, gets none.
