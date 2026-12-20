### Hooks in VS Code's Restricted Mode; branch badges legible on a selected row

- Changed: in Restricted Mode (a folder you haven't trusted), an action that would run one of
  the repository's git hooks, such as a commit with a `pre-commit` hook or a push with a
  `pre-push` hook, is refused before it changes anything, saying which hook and to trust the
  folder. Actions no hook would run, and everything you look at, work as before; trusting the
  folder lifts it without reopening the panel. git's automatic maintenance doesn't run there.
- Fixed: the guide said the VS Code extension needs glibc 2.39 on Linux; since the musl build
  it runs on any Linux x64 that VS Code runs on (#1465).
- Fixed: a branch name in the commit graph fell just short of 4.5:1 contrast on a selected row in
  the light theme, and in the dark theme most branch colour bars barely stood out from the badge
  there. The accent text colour (light) and the branch colours are a little stronger now
  (#1523).
