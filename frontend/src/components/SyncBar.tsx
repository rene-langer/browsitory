import { useEffect, useState, type ReactNode } from "react";
import { autoFetchLabel } from "../lib/autoFetch";
import { formatAbsoluteDate, formatRelativeDate } from "../lib/formatDate";
import { useDateFormat } from "../state/useDateFormat";
import type { PullStrategy, RemoteInfo, UpstreamInfo } from "../ipc/RepoClient";
import { shortcutLabel, withShortcutLabel } from "../lib/keybindings";
import { useKeymap } from "../lib/keymap";
import { defaultPushRemote, upstreamPushBranch } from "../lib/pushTarget";
import { upstreamFetchRemote, upstreamName } from "../lib/upstream";
import { ReasonButton } from "./primitives/ReasonButton";
import { SplitButton } from "./primitives/SplitButton";
import { Toolbar } from "./primitives/Toolbar";
import styles from "./SyncBar.module.css";

/**
 * The repository toolbar's row (#637): `leading` (the sidebar toggle, the branch chip, Back and
 * Forward), then the three daily sync actions with the current
 * branch's ahead/behind counts against its (last fetched) upstream. Fetch falls back to the
 * only/first remote when the branch has no upstream; its chevron menu adds "Fetch all remotes"
 * and the Prune toggle. Pull needs an upstream; Push without one opens the Push dialog to
 * publish the branch (`onPublish`), unless `push.autoSetupRemote` names a remote
 * (`autoPushRemote`, #1296). Push with an upstream goes to its push remote (#1295), where
 * `push.default` resolves; when it resolves nothing, `onPush` opens the Push dialog instead (see
 * `pushCurrentBranch`).
 * Then what the repository is busy with (`activity`: a running transfer with Cancel, #659), Stash
 * (`stash`), `trailing` (Undo/Redo, Refresh) and the last fetch. Pull waits while a
 * diverged pull's prompt is open (`pullPending`, #636).
 */
export function SyncBar({
  remotes,
  upstream,
  detachedAt,
  operationDisabled,
  operationDisabledReason,
  onFetch,
  onPull,
  onPush,
  onSync,
  prune,
  onFetchAll,
  onTogglePrune,
  onPublish,
  autoPushRemote = null,
  leading,
  trailing,
  stash,
  applyPatch,
  pullPending = false,
  pullStrategy,
  activity,
  ariaLabel,
  lastFetchedAt = null,
  autoFetchMinutes = 0,
  pane = false,
}: {
  remotes: RemoteInfo[];
  upstream: UpstreamInfo | null;
  detachedAt: string | null;
  operationDisabled: boolean;
  operationDisabledReason: string | null;
  onFetch: (remoteName: string) => void | Promise<void>;
  onPull: () => void | Promise<void>;
  onPush: (remoteName: string) => void | Promise<void>;
  /** Sync (#1392): pull, then push. Offered in the Pull menu while the branch has an upstream. */
  onSync?: () => void | Promise<void>;
  /** What the Prune checkbox shows (the saved choice, else the fetch target's git config). */
  prune: boolean;
  onFetchAll: () => void | Promise<void>;
  onTogglePrune: (prune: boolean) => void;
  /** Push on a branch without an upstream: open the Push dialog for the current branch. */
  onPublish: () => void;
  /** `push.autoSetupRemote`'s remote for a branch without an upstream (`HeadInfo`, #1296). */
  autoPushRemote?: string | null;
  leading?: ReactNode;
  trailing?: ReactNode;
  /**
   * Stash, with "Stash all changes" and "Stash…" in its menu; `reason` (`stashBlockReason`)
   * disables it.
   */
  stash?: { reason: string | null; onStash: () => void; onStashWithOptions: () => void };
  /**
   * "Apply patch…" (#649), an item of Stash's menu (#1006): open while Stash itself is blocked
   * (nothing to stash), disabled with `reason`.
   */
  applyPatch?: { reason: string | null; onApplyPatch: () => void; onApplyPatchFromClipboard?: () => void };
  /** A diverged pull waits for Merge, Rebase or Cancel: Pull is disabled meanwhile. */
  pullPending?: boolean;
  /**
   * The Pull menu (#652): the strategy in effect (remembered, else git config's; `null` asks) and
   * picking one, which remembers it and pulls. Without it Pull is a plain button.
   */
  pullStrategy?: { current: PullStrategy | null; onPullWith: (strategy: PullStrategy) => void };
  /** What the repository is busy with (`RepoActivity`), after the counts (#659). */
  activity?: ReactNode;
  /** Names the row as a group ("Repository"). */
  ariaLabel?: string;
  /** When this repository was last fetched in this session (ms since the epoch), if at all. */
  lastFetchedAt?: number | null;
  /** The effective "Fetch automatically" interval, for the last-fetch tooltip; 0 is off. */
  autoFetchMinutes?: number;
  /** One of the panes F6 moves between (#670). */
  pane?: boolean;
}) {
  useKeymap();
  const fetchRemote = upstreamFetchRemote(upstream, remotes);
  const tracking = upstream === null ? null : upstreamName(upstream);
  // Why each action can't run, shown next to it on hover and focus (#664), else `null`.
  const busy = operationDisabled ? (operationDisabledReason ?? "Another operation is in progress.") : null;
  const detached = detachedAt !== null;
  const detachedReason = "Check out a branch to push or pull.";
  const noUpstream = "No upstream set for the current branch.";
  const showCounts = !detached && upstream !== null && upstream.ahead != null && upstream.behind != null;
  // ↓n on Pull and ↑n on Push, only when not zero (#1006); the status below says both in words.
  const behindBadge =
    showCounts && (upstream.behind ?? 0) > 0 ? (
      <span className={styles.count} title="Commits to pull" aria-hidden="true">
        ↓{upstream.behind}
      </span>
    ) : undefined;
  const aheadBadge =
    showCounts && (upstream.ahead ?? 0) > 0 ? (
      <span className={styles.count} title="Commits to push" aria-hidden="true">
        ↑{upstream.ahead}
      </span>
    ) : undefined;
  const fetchReason = busy ?? (fetchRemote === null ? "No remote configured." : null);
  // The tooltips name the shortcuts (#646).
  const fetchTitle = fetchRemote === null ? undefined : withShortcutLabel(`Fetch from ${fetchRemote}`, shortcutLabel("fetch"));
  const pullReason =
    busy ??
    (detached
      ? detachedReason
      : upstream === null
        ? noUpstream
        : pullPending
          ? "Choose how to finish the diverged pull first."
          : null);
  const pullTitle =
    upstream === null ? undefined : withShortcutLabel(`Pull from ${tracking}`, shortcutLabel("pull"));
  const canPublish = !detached && upstream === null && remotes.length > 0;
  const pushBranch = upstream === null ? null : upstreamPushBranch(upstream);
  const pushRemote = detached ? null : defaultPushRemote(upstream, autoPushRemote);
  const pushReason = busy ?? (detached ? detachedReason : upstream === null && !canPublish ? "No remote configured." : null);
  const pushTitle = withShortcutLabel(
    upstream !== null
      ? pushBranch === null
        ? `Choose where to push ${upstream.localBranch} on ${pushRemote}…`
        : `Push to ${pushRemote}/${pushBranch}`
      : pushRemote !== null
        ? `Push this branch to ${pushRemote} and set its upstream`
        : "Push this branch to a remote and set its upstream…",
    shortcutLabel("push"),
  );

  return (
    <div
      className={styles.bar}
      role={ariaLabel === undefined ? undefined : "group"}
      aria-label={ariaLabel}
      data-pane={pane ? "" : undefined}
    >
      {leading}
      <Toolbar aria-label="Sync">
        <SplitButton
          label="Fetch"
          reason={fetchReason}
          title={fetchTitle}
          onClick={() => fetchRemote !== null && void onFetch(fetchRemote)}
          menuLabel="More fetch actions"
          chevronClassName={styles.split}
          items={[
            { label: "Fetch all remotes", onSelect: () => void onFetchAll() },
            {
              label: "Prune",
              checked: prune,
              title: "Remove remote-tracking branches that were deleted on the remote",
              onSelect: () => onTogglePrune(!prune),
            },
          ]}
        />
        {pullStrategy === undefined ? (
          <ReasonButton reason={pullReason} title={pullTitle} onClick={() => void onPull()}>
            Pull
            {behindBadge}
          </ReasonButton>
        ) : (
          // The Pull menu (#652): how a diverged pull combines the branches, remembered for the
          // repository; picking one also pulls. Without a choice, git config decides or the pull asks.
          <SplitButton
            label="Pull"
            badge={behindBadge}
            reason={pullReason}
            title={pullTitle}
            onClick={() => void onPull()}
            menuLabel="Pull options"
            chevronClassName={styles.split}
            items={[
              ...PULL_STRATEGIES.map(([strategy, label]) => ({
                label,
                checked: pullStrategy.current === strategy,
                onSelect: () => pullStrategy.onPullWith(strategy),
              })),
              ...(onSync === undefined || upstream === null
                ? []
                : [
                    {
                      label: `Sync ${upstream.localBranch} with ${tracking}`,
                      title: `Pull, then push the branch's commits to ${pushBranch === null ? pushRemote : `${pushRemote}/${pushBranch}`}`,
                      group: "sync",
                      onSelect: () => void onSync(),
                    },
                  ]),
            ]}
          />
        )}
        <ReasonButton
          reason={pushReason}
          title={pushTitle}
          onClick={() => (pushRemote !== null ? void onPush(pushRemote) : onPublish())}
        >
          Push
          {aheadBadge}
        </ReasonButton>
      </Toolbar>
      {detached && <span>HEAD detached at {detachedAt}</span>}
      {showCounts && (
        // Text, not an aria-label: a live region announces its content when it changes.
        <span className={styles.srOnly} role="status">
          {`${upstream.ahead} ahead, ${upstream.behind} behind ${tracking}`}
        </span>
      )}
      {activity}
      {stash !== undefined && (
        // Stashing mid-rebase is destructive in a way nothing else undoes: a paused step's
        // resolved/amended content lives in the working tree, so stashing it away and continuing
        // lands an empty (or wrong) commit. Disabled for the whole pause by the stash rule the
        // file menu and the command palette share (`stashBlockReason`, #495).
        <SplitButton
          label="Stash"
          onClick={stash.onStash}
          reason={stash.reason}
          // Apply patch… keeps the menu open when there is nothing to stash (#1006).
          menuReason={applyPatch === undefined || applyPatch.reason !== null ? stash.reason : null}
          title="Stash all changes"
          menuLabel="More stash options"
          chevronClassName={styles.split}
          items={[
            {
              label: "Stash all changes",
              disabled: stash.reason !== null,
              title: stash.reason ?? undefined,
              onSelect: () => stash.onStash(),
            },
            {
              label: "Stash…",
              disabled: stash.reason !== null,
              title: stash.reason ?? undefined,
              onSelect: () => stash.onStashWithOptions(),
            },
            ...(applyPatch === undefined
              ? []
              : [
                  {
                    label: "Apply patch…",
                    group: "patch",
                    disabled: applyPatch.reason !== null,
                    title: applyPatch.reason ?? "Apply a patch file to the working tree",
                    onSelect: () => applyPatch.onApplyPatch(),
                  },
                  ...(applyPatch.onApplyPatchFromClipboard === undefined
                    ? []
                    : [
                        {
                          label: "Apply patch from clipboard…",
                          group: "patch",
                          disabled: applyPatch.reason !== null,
                          title: applyPatch.reason ?? "Apply the patch on the clipboard to the working tree",
                          onSelect: () => applyPatch.onApplyPatchFromClipboard?.(),
                        },
                      ]),
                ]),
          ]}
        />
      )}
      {trailing}
      {/* Always there, empty until the first fetch, so the bar doesn't shift when it fills (#1006). */}
      <span className={styles.lastFetch}>
        {lastFetchedAt !== null && <LastFetch at={lastFetchedAt} autoFetchMinutes={autoFetchMinutes} />}
      </span>
    </div>
  );
}

const PULL_STRATEGIES: [PullStrategy, string][] = [
  ["Merge", "Pull with merge"],
  ["Rebase", "Pull with rebase"],
  ["FastForwardOnly", "Pull, fast-forward only"],
];

/** "Fetched 5 minutes ago", refreshed every 30 seconds. */
function LastFetch({ at, autoFetchMinutes }: { at: number; autoFetchMinutes: number }) {
  const dateFormat = useDateFormat();
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, []);
  // A newer fetch than the last tick (`now - at` < 0) is "just now" too.
  const label = now - at < 60_000 ? "just now" : formatRelativeDate(at / 1000, now);
  const when = `Last fetch: ${formatAbsoluteDate(at / 1000, dateFormat)}`;
  const title = autoFetchMinutes > 0 ? `${when}. Fetches automatically ${autoFetchLabel(autoFetchMinutes).toLowerCase()}.` : when;
  return <span title={title}>Fetched {label}</span>;
}
