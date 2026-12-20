### Repository formats and partial clones

- Fixed: opening a repository that stores its refs in the reftable format
  (`git init --ref-format=reftable`) showed libgit2's "unsupported extension name
  extensions.refstorage". It now says that Browsitory can't read reftable yet and how to convert
  the repository with `git refs migrate --ref-format=files` (#1472).
- Fixed: a repository with SHA-256 object names, a repository format version above 1 or another
  extension libgit2 doesn't know is refused with a message that names it, in the desktop app
  and in VSCode (#1472).
- Fixed: a partial clone (`git clone --filter=blob:none`) opens with a notice in the Changes
  pane, and an action that needs an object the clone hasn't downloaded says so and suggests
  running it with git or `git backfill`, instead of "object not found". A partial clone that
  older git marked with `extensions.partialClone` opens too (#1472).
