### VS Code: hooks in Restricted Mode, a faster Linux helper

- Changed: in Restricted Mode (a folder you haven't trusted), an action that would run one of
  the repository's git hooks, such as a commit with a `pre-commit` hook or a push with a
  `pre-push` hook, is refused before it changes anything, saying which hook and to trust the
  folder. Actions no hook would run, and everything you look at, work as before; trusting the
  folder lifts it without reopening the panel. git's automatic maintenance doesn't run there.
- Changed: on Linux x64 the extension's helper program, built with musl since the last
  release, uses mimalloc instead of musl's memory allocator. Blame gets about 2% faster; it
  still takes about 60% longer than with the earlier glibc build (#1504).
- Fixed: the guide said the VS Code extension needs glibc 2.39 on Linux; since the musl build
  it runs on any Linux x64 that VS Code runs on (#1504).
