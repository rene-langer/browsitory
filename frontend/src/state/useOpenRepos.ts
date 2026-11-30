import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { RepoAlias, RepoClient, Workspace } from "../ipc/RepoClient";
import { repoNameOf } from "../lib/repoName";
import { canonicalizeRepoWebStorage, moveRepoWebStorage } from "../lib/repoWebStorage";

export interface OpenRepo {
  path: string;
  /** The tab's name: its alias, else the folder name. */
  displayName: string;
  /** The custom tab name (#625); `null` shows the folder name. */
  alias: string | null;
  workspaceId: string | null;
}

export interface UseOpenReposResult {
  openRepos: OpenRepo[];
  activePath: string | null;
  loading: boolean;
  // Set when the mount-time restore itself failed (see the `.catch` on the restore effect).
  // `App` renders it next to its own `openError`, so a failed restore is visible rather than
  // silently indistinguishable from "no tabs were persisted".
  restoreError: string | null;
  // Clears `restoreError` without waiting for anything else to happen — its dismiss control
  // (issue #30/UX-002).
  dismissRestoreError(): void;
  /**
   * Opens `path` and resolves to the repository's path (#230), which names its tab: a second
   * spelling of an open repository focuses its tab.
   */
  openRepo(path: string): Promise<string>;
  openWorkspace(workspace: Workspace): Promise<void>;
  closeRepo(path: string): void;
  switchTo(path: string): void;
  /** Whether "Reopen closed tab" has a tab to bring back (#613). */
  canReopenClosedRepo: boolean;
  /**
   * Reopens the most recently closed tab at its old position and in its old workspace group, and
   * activates it. A closed repository that no longer opens is dropped and the next one back is
   * tried; the dropped ones are returned, for the caller to report.
   */
  reopenClosedRepo(): Promise<ReopenFailure[]>;
  /** Every stored tab name by repository path (#625), also of repositories that aren't open. */
  aliases: ReadonlyMap<string, string>;
  /**
   * Stores `alias` (trimmed) as the tab name of `path`; an empty one restores the folder name.
   * Rejects, leaving the name as it was, when the config can't be written.
   */
  renameRepo(path: string, alias: string): Promise<void>;
}

export interface ReopenFailure {
  path: string;
  message: string;
}

/** An open tab as kept and persisted; `OpenRepo` adds its name. */
interface TabEntry {
  path: string;
  workspaceId: string | null;
}

interface ClosedRepo {
  path: string;
  workspaceId: string | null;
  index: number;
}

// How many closed tabs the session remembers, newest last (#613).
const CLOSED_STACK_LIMIT = 10;

// Idempotent for the same entry, as `closeRepo`'s state updater may run twice.
function pushClosed(stack: ClosedRepo[], closed: ClosedRepo): ClosedRepo[] {
  return [...stack.filter((entry) => entry.path !== closed.path), closed].slice(-CLOSED_STACK_LIMIT);
}

// The old position, moved next to the workspace group's other open tabs when it would land
// outside the group (`RepoTabs` groups contiguous tabs only).
function reopenIndex(repos: TabEntry[], closed: ClosedRepo): number {
  const index = Math.min(closed.index, repos.length);
  if (closed.workspaceId === null) return index;
  const members = repos.flatMap((repo, i) => (repo.workspaceId === closed.workspaceId ? [i] : []));
  if (members.length === 0) return index;
  return Math.min(Math.max(index, members[0]), members[members.length - 1] + 1);
}

function toEntries(repos: TabEntry[]): TabEntry[] {
  return repos.map((repo) => ({ path: repo.path, workspaceId: repo.workspaceId }));
}

function aliasMap(aliases: RepoAlias[]): Map<string, string> {
  return new Map(aliases.map((entry) => [entry.repoPath, entry.alias] as const));
}

// One entry per path (#230): two spellings of one repository open as one tab, in the first one's
// place; a tab without a workspace takes its duplicate's.
function onePerPath(entries: TabEntry[]): TabEntry[] {
  const kept: TabEntry[] = [];
  for (const entry of entries) {
    const index = kept.findIndex((other) => other.path === entry.path);
    if (index === -1) kept.push(entry);
    else if (kept[index].workspaceId === null) kept[index] = { ...kept[index], workspaceId: entry.workspaceId };
  }
  return kept;
}

// `client.openRepo`, moving what web storage keeps under the spelling `path` to the path it
// answers (#230).
async function openAs(client: RepoClient, path: string): Promise<string> {
  const opened = await client.openRepo(path);
  moveRepoWebStorage(path, opened);
  return opened;
}

export function useOpenRepos(client: RepoClient): UseOpenReposResult {
  const [openRepos, setOpenRepos] = useState<TabEntry[]>([]);
  const [aliases, setAliases] = useState<ReadonlyMap<string, string>>(() => new Map());
  const [activePath, setActivePath] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [restoreError, setRestoreError] = useState<string | null>(null);
  const closedRepos = useRef<ClosedRepo[]>([]);
  const [closedCount, setClosedCount] = useState(0);

  useEffect(() => {
    let ignore = false;
    // Tab names are a nicety: without them (an old backend, an unreadable config) the tabs show
    // their folder names. Awaited before the tabs appear, so they never flash the folder name.
    const restoredAliases = Promise.resolve()
      .then(() => client.listRepoAliases())
      .then(aliasMap, () => new Map<string, string>());
    // Before anything shows (#230): the picker forgets the web storage of repositories that
    // aren't recent, and the recent ones are named by their canonical paths now. Without an
    // answer, nothing moves and it is tried again next time.
    const storageMoved = Promise.resolve()
      .then(() => canonicalizeRepoWebStorage(client))
      .catch(() => {});
    client.listOpenRepos().then(async ({ entries, activePath: restoredActive }) => {
      if (ignore) return;
      // `listOpenRepos` only reports what *was* open — the backend's worker registry starts
      // empty every launch (a fresh process), so each restored path has to be (re-)opened for
      // real, the same as a user-driven `openRepo` does, or its `RepoWorkspace` would render
      // with a live tab bound to a worker that was never spawned (every fetch permanently
      // failing with "repo not open"). A path that fails to reopen (removed/renamed/permissions
      // changed since last launch) is dropped rather than kept as a tab stuck in that state.
      // Each tab is named by the path its open answers (#230); two spellings of one repository
      // (saved by an earlier version) become one tab.
      const [reopened, names] = await Promise.all([
        Promise.all(
          entries.map((entry) =>
            openAs(client, entry.path).then(
              (path) => ({ saved: entry.path, path, workspaceId: entry.workspaceId }),
              () => null,
            ),
          ),
        ),
        restoredAliases,
        storageMoved,
      ]);
      if (ignore) return;
      const opened = reopened.filter((entry) => entry !== null);
      const restored = onePerPath(opened.map((entry) => ({ path: entry.path, workspaceId: entry.workspaceId })));
      const active = opened.find((entry) => entry.saved === restoredActive)?.path;
      setAliases(names);
      setOpenRepos(restored);
      setActivePath(active ?? restored[0]?.path ?? null);
      setLoading(false);
    }).catch((error: unknown) => {
      if (ignore) return;
      void Promise.all([restoredAliases, storageMoved]).then(([names]) => {
        if (ignore) return;
        setAliases(names);
        // Without this, a rejected `listOpenRepos` (unreadable/corrupt config, IPC failure) would
        // leave `loading` stuck at `true` forever — and `App` renders nothing at all while
        // loading, i.e. a permanently blank window with no error and no way back short of editing
        // config.toml by hand. Clearing `loading` instead falls through to the empty-state
        // `RepoPicker` (no tabs were restored), with the error surfaced next to it.
        setRestoreError(String(error));
        setLoading(false);
      });
    });
    return () => {
      ignore = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const persist = useCallback(
    (repos: TabEntry[], active: string | null) => {
      void client.persistOpenRepos(toEntries(repos), active);
    },
    [client],
  );

  const openRepo = useCallback(
    async (path: string) => {
      // Let a rejection from client.openRepo propagate to the caller: don't touch
      // openRepos/activePath/persist if the repo failed to open (e.g. not a git repo).
      const opened = await openAs(client, path);
      setOpenRepos((prev) => {
        const next = prev.some((r) => r.path === opened)
          ? prev
          : [...prev, { path: opened, workspaceId: null }];
        persist(next, opened);
        return next;
      });
      setActivePath(opened);
      return opened;
    },
    [client, persist],
  );

  const openWorkspace = useCallback(
    async (workspace: Workspace) => {
      const opened: string[] = [];
      for (const path of workspace.memberPaths) {
        try {
          const repo = await openAs(client, path);
          // Two members may name one repository (#230): it gets one tab.
          if (!opened.includes(repo)) opened.push(repo);
        } catch {
          // Skipped, same silent-drop rule the mount-time restore uses for a path that fails
          // to (re-)open — moved, deleted, or permissions changed since the workspace was saved.
        }
      }
      if (opened.length === 0) return;
      setOpenRepos((prev) => {
        const openedPaths = new Set(opened);
        const existingByPath = new Map(prev.map((repo) => [repo.path, repo] as const));
        const workspaceRepos = opened.map((path) => {
          const existing = existingByPath.get(path);
          return existing === undefined
            ? { path, workspaceId: workspace.id }
            : { ...existing, workspaceId: workspace.id };
        });
        const firstExistingMemberIndex = prev.findIndex((repo) => openedPaths.has(repo.path));
        const remaining = prev.filter((repo) => !openedPaths.has(repo.path));
        const insertionIndex = firstExistingMemberIndex === -1 ? remaining.length : firstExistingMemberIndex;
        const next = [
          ...remaining.slice(0, insertionIndex),
          ...workspaceRepos,
          ...remaining.slice(insertionIndex),
        ];
        persist(next, opened[opened.length - 1]);
        return next;
      });
      setActivePath(opened[opened.length - 1]);
    },
    [client, persist],
  );

  const closeRepo = useCallback(
    (path: string) => {
      void client.closeRepo(path);
      setOpenRepos((prev) => {
        const closingIndex = prev.findIndex((r) => r.path === path);
        const next = prev.filter((r) => r.path !== path);
        if (closingIndex !== -1) {
          const closed = { path, workspaceId: prev[closingIndex].workspaceId, index: closingIndex };
          closedRepos.current = pushClosed(closedRepos.current, closed);
          setClosedCount(closedRepos.current.length);
        }
        setActivePath((prevActive) => {
          if (prevActive !== path) {
            persist(next, prevActive);
            return prevActive;
          }
          const nextActive = next[closingIndex]?.path ?? next[closingIndex - 1]?.path ?? null;
          persist(next, nextActive);
          return nextActive;
        });
        return next;
      });
    },
    [client, persist],
  );

  const switchTo = useCallback(
    (path: string) => {
      setActivePath(path);
      persist(openRepos, path);
    },
    [openRepos, persist],
  );

  const reopenClosedRepo = useCallback(async () => {
    const failures: ReopenFailure[] = [];
    for (let closed = closedRepos.current.pop(); closed !== undefined; closed = closedRepos.current.pop()) {
      let path: string;
      try {
        // The repository's path, should the folder have moved behind a link since (#230).
        path = await openAs(client, closed.path);
      } catch (error) {
        failures.push({ path: closed.path, message: String(error) });
        continue;
      }
      const reopening = { ...closed, path };
      setOpenRepos((prev) => {
        if (prev.some((repo) => repo.path === reopening.path)) {
          persist(prev, reopening.path);
          return prev;
        }
        const reopened = { path: reopening.path, workspaceId: reopening.workspaceId };
        const index = reopenIndex(prev, reopening);
        const next = [...prev.slice(0, index), reopened, ...prev.slice(index)];
        persist(next, reopening.path);
        return next;
      });
      setActivePath(reopening.path);
      break;
    }
    setClosedCount(closedRepos.current.length);
    return failures;
  }, [client, persist]);

  const dismissRestoreError = useCallback(() => {
    setRestoreError(null);
  }, []);

  const renameRepo = useCallback(
    async (path: string, alias: string) => {
      const name = alias.trim();
      await client.setRepoAlias(path, name === "" ? null : name);
      setAliases((prev) => {
        const next = new Map(prev);
        if (name === "") next.delete(path);
        else next.set(path, name);
        return next;
      });
    },
    [client],
  );

  const named = useMemo<OpenRepo[]>(
    () =>
      openRepos.map((repo) => {
        const alias = aliases.get(repo.path) ?? null;
        return { ...repo, alias, displayName: alias ?? repoNameOf(repo.path) };
      }),
    [openRepos, aliases],
  );

  return {
    openRepos: named,
    aliases,
    renameRepo,
    activePath,
    loading,
    restoreError,
    dismissRestoreError,
    openRepo,
    closeRepo,
    switchTo,
    openWorkspace,
    canReopenClosedRepo: closedCount > 0,
    reopenClosedRepo,
  };
}
