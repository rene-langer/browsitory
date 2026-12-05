# Bisect from the app (design)

Status: decided 2026-12-04. Bundle m2 (milestone 0.23.0): #1278.

## Problem

Browsitory reads a `git bisect` started in a terminal (`HeadInfo.bisect`) and shows it in the
status strip with "Use git bisect good, bad or reset in a terminal.", but can't start one, mark
commits or end it. libgit2 has no bisect API.

## Design

### git-core: `bisect` module

The module writes git's own state, so a bisect started in the app can be continued or reset
with `git bisect` and the other way round:

- `BISECT_START` (the branch's short name, or the commit id on a detached HEAD), `BISECT_NAMES`
  (`"\n"`: no paths), `BISECT_TERMS` (`bad\ngood\n`, written as git does: at a start with
  commits, or at the first good/bad mark), `BISECT_LOG` (git's lines: `# bad: [<id>] <subject>`,
  `git bisect bad <id>`, `git bisect start '<bad>' '<good>'`, `# status: …`,
  `# first bad commit: [<id>] <subject>`, `# only skipped commits left to test` and
  `# possible first bad commit: …`), `BISECT_EXPECTED_REV`, `BISECT_ANCESTORS_OK`, and the refs
  `refs/bisect/<bad>`, `refs/bisect/<good>-<id>`, `refs/bisect/skip-<id>`. All of them are per
  worktree (`repo.path()`; libgit2 keeps `refs/bisect/` per worktree).
- `start(repo, bad, good)`: `git bisect start <bad> [<good>]`. `mark(repo, Good|Bad|Skip,
  commit)`: `git bisect <term> <commit>`, in the session's terms (custom terms such as old/new
  work). `reset(repo)`: `git bisect reset`: back to `BISECT_START` (switch to the branch, or
  check out the commit), then git's `bisect_clean_state`. This is the one place git-core deletes
  `BISECT_LOG` (ARCHITECTURE's cleanup rule names it); `cleanup_state` stays unused.
- The next commit is chosen with git's own algorithm (`bisect.c`, ported): candidates are the
  commits reachable from bad and not from any good, in commit-date order reversed;
  `do_find_bisection`'s weights and its early "approximately halfway" return; `best_bisection`;
  with skipped commits `best_bisection_sorted` (distance, then id) and `managed_skipped` with
  git's `skip_away` pseudo-random index (`get_prn`, `sqrti`). Then git's checks: goods that
  aren't ancestors of bad make a merge base the commit to test (or fail as "the merge base is
  bad" / "some good commits are not ancestors"), `BISECT_ANCESTORS_OK` once they pass; no
  candidate: "both good and bad"; the bad commit chosen: the first bad commit, or "only skipped
  commits left" when skipped ones were passed over.
- Known difference: candidates come from libgit2's time-sorted walk; for commits with equal
  commit times git's own order may differ, and then the app can pick another (equally valid)
  commit than git would.

### Refusals and checkouts

- The commit to test is checked out detached with `branch::checkout_commit` (its guards: linked
  folders, case pairs, valueless settings, held-open files). Local changes the checkout would
  overwrite refuse it ("Commit or stash them first").
- Deliberate difference from git (safer): a mark checks out first and writes its ref and log
  lines only once the checkout succeeded, so a refused checkout leaves the bisect exactly as it
  was (git records the mark and leaves you to run `git bisect next`). The errors git reports
  after recording the mark (bad merge base, goods not ancestors, both good and bad) record it
  too, as git does.
- Refused before anything is written: start while a bisect runs ("Reset it first"), in a
  repository without a work tree, on an unborn branch, or while a merge, cherry-pick, revert or
  rebase is paused; mark or reset without a bisect; marking in a bisect the app can't continue
  (`git bisect start --first-parent`, `--no-checkout`, or with paths): `terminal_only`, "continue
  it in a terminal". Reset of such a bisect still works (git skips the checkout for
  `--no-checkout`).
- A start that fails after writing its state removes it again (git's `bisect_start` does).

### State shown (`HeadInfo.bisect`)

`BisectInfo` grows from `started_from` to: `term_bad`, `term_good`, `bad`, `good`, `skipped`
(from the refs), `first_bad` (the log ends with `# first <bad> commit: [<id>]`),
`possible_first_bad` (the log ends with the `# possible first … commit` lines),
`progress` (`revisions_left`, `steps`, as git prints "N revisions left to test after this
(roughly M steps)" for HEAD, when HEAD is a candidate), and `terminal_only`. Reading it walks the
candidates once more only while bad and a good are both known.

### Worker, transports, oplog

`BisectStart { bad, good }`, `BisectMark { mark, commit_id }`, `BisectReset`: locked, not
recorded for undo (the refs and `BISECT_*` files lie outside the snapshots; an undo would move
HEAD under the bisect), refused while a stored rebase or sequence is paused (they move HEAD).
Each runs `post-checkout` when HEAD moved, as `git checkout` does inside `git bisect`. The
operation log names them ("Start bisect", "Mark good", "Reset bisect"). Tauri commands and
sidecar methods `bisect_start`, `bisect_mark`, `bisect_reset`; `RepoClient.bisectStart`,
`bisectMark`, `bisectReset`.

### Frontend

- Commit graph context menu: "Start bisect here (bad)" when no bisect runs; while one runs (and
  the app can continue it) "Mark good", "Mark bad", "Skip" (named after custom terms), and
  "Reset bisect".
- The status strip: "Bisecting (started from main)", what is needed or where it stands
  ("Waiting for a good commit", "Testing 1234567: 3 revisions left after this, about 2 steps",
  "First bad commit: 1234567 subject", "Only skipped commits left"), and Good, Bad, Skip (for
  HEAD) and Reset. A terminal-only bisect keeps the terminal hint and offers Reset only.
- Graph rows of good, bad and skipped commits carry a small marker.
- Guide: a "Bisect" section in `docs/guide/rewriting-commits.md` replaces the terminal-only text.

### E2E

The Tauri suite gets no bisect spec: its graph context-menu flows already cover the menu
plumbing, and the bisect logic is pinned against the git CLI in git-core. A spec would add a
fixture with a known first bad commit for little extra coverage.
