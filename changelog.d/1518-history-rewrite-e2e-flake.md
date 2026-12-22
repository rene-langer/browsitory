### Internal: history edit E2E flake

- Fixed: the Tauri E2E specs `history-rewrite.spec.ts` and `rebase.spec.ts` ran `git` while the
  app's rebase was still finishing. They now also wait until the app is idle, because the
  history reads as expected as soon as the rebase's last step lands on the detached HEAD (#1518).
