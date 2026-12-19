# Tags

## Create a tag

Tag any commit from the graph: right-click its row (or select it and press Enter, the Menu key or
Shift+F10) and choose **Create tag…**. The dialog shows the commit the tag goes on. Give the tag
a name (a name git can't use, or one another tag already has, is pointed out under the field), pick
**Lightweight tag** or **Annotated tag** (an annotated tag needs a message; it is signed when
your git config sets `tag.gpgSign` or `tag.forceSignAnnotated`, see [Signing](signing.md#signing-tags)), and
tick **Push the tag after creating it** to send it to a remote right away (pick the remote when
there are several). The **+** button in the Tags panel's header and **Create tag at HEAD…** in
the command palette tag the commit you have checked out, and **Create tag at ⟨commit⟩…** tags the commit selected in the graph. Undo removes
a tag you just created.

??? note "Details"
    An annotated tag's message is cleaned up as `git tag -a -m` cleans it: trailing spaces,
    blank lines at the start and end, runs of blank lines and comment lines (starting with `#`,
    or `core.commentChar` / `core.commentString`) go, whatever `commit.cleanup` says. A message
    of comment lines alone makes an annotated tag with an empty message, as with git. The tagger
    is your committer identity (see [Your name and
    email](staging-and-committing.md#writing-the-commit-message)).

## The Tags panel

Open **Tags** in the sidebar for the list of every local tag, including tags on commits the graph
doesn't show, one line per tag with its kind (annotated or lightweight). Point at an annotated
tag to read its tagger, date and the start of its message. Type in **Filter tags**
to find a tag by name. Click a tag, or press Enter or Space on it, to select its commit and
scroll the graph there, without checking anything out (**Go to tag…** in the command palette does
the same; see [Command palette](command-palette.md#go-to-a-commit-branch-tag-or-stash) for what
happens when the graph doesn't show the commit). To share tags, tick the ones you want (**Select
all** over the list ticks every tag the filter shows): a bar under the list says how many are
selected and pushes them: **Push to ⟨remote⟩**, or, with several remotes, pick one and choose
**Push**. **Clear selection** unticks them. To push one tag, use **Push ⟨tag⟩ to ⟨remote⟩** in its
menu; **Push all tags to ⟨remote⟩** in the command palette pushes every tag. A tag's other actions are in its menu: the **…** button (it appears when you point at or tab into
the row), a right-click, or the Menu key or Shift+F10 on the row, its checkbox or its **…**. The menu has the same items as the tag's
badge in the graph: push to a remote, **Branch from tag**, **Switch to (detached)**, **Merge
⟨tag⟩ into ⟨current⟩…** (see [Merging](branches-and-remotes.md#merging)), **Compare with current
branch** (see [Compare](compare.md)), **Export as archive…** (see
[Exporting as an archive](files-at-a-commit.md#exporting-as-an-archive)), **Copy tag name**,
**Delete from remote…** and
**Delete tag…** (the local tag, after a confirmation; a copy on a remote stays, and **Undo**
brings the tag back). The command palette lists every tag command under **Tags**, among them
**Delete tag ⟨name⟩…**, which asks first too.

**Sort tags**, beside **Filter tags**, puts the list in another order: **Name**, **Version,
newest first** (as `git tag --sort=-v:refname`: `v1.10.0` comes before `v1.9.0`) or **Date,
newest first** (as `git tag --sort=-creatordate`: an annotated tag's date, else the date of the
commit a lightweight tag points at). **Default order** is the order `git tag` lists them in: by
name, or as the repository's `tag.sort` sets it. The choice is remembered for each repository on
this computer, and **Go to tag…** in the command palette lists the tags in the same order.
Filtering keeps the order.

??? note "Details"
    The default follows `tag.sort` when every value it has is one of `refname`, `v:refname`,
    `version:refname`, `creatordate` and `taggerdate`, each also with `-` for the reverse order;
    with several values the last one decides first, as with several `--sort` options. Any other
    value lists the tags by name. Version order follows `versionsort.suffix` (or the older
    `versionsort.prereleaseSuffix`), so with `-rc` set, `v2.0.0-rc1` sorts before `v2.0.0`.
    Tags with the same date are in name order. A lightweight tag of a tree or a file has no date
    and sorts last by date.

## Delete a tag on a remote

**Delete from remote…** removes a tag that is already on a remote, like
`git push <remote> --delete <tag>`. Pick the remote when there are several. Tick **Also delete
the local tag** to delete your own copy too; it is deleted only once the remote delete has
worked. The remote delete can't be undone (Undo only brings back the local tag). It runs the
`pre-push` hook and uses the remote's credentials, like a push. The command palette has **Delete
tag ⟨tag⟩ from remote…** for each tag.

## Tags in the graph

Tags appear as outlined badges (with a tag icon) on commit rows in the graph, file history and
search results. Point at an annotated tag's badge in the graph for its tagger, date and message.
Selecting a commit with annotated tags shows a **Tag ⟨name⟩** section for each in the commit
details: the tagger and date, the whole message (links work as in commit messages) and, for a
signed tag, its **Signature** status, the same statuses as a commit's (see
[Signing](signing.md)). Right-click a badge in the graph to push that tag to a remote, create a branch
from it (**Branch from tag**), check out its commit (detached), merge it into the current
branch, delete the tag on a remote, or
delete the local tag. The Tags panel remains the keyboard path for pushing and deleting tags;
**Switch to tag … (detached)** in the command palette checks out a tag's commit.

![The Tags section](assets/tags.png)
