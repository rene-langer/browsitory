import { useEffect, useRef, useState } from "react";
import type { ForcePushLease, ForcePushPreview, ForcePushTarget, LostCommits } from "../ipc/RepoClient";
import { ConfirmDialog } from "./primitives/ConfirmDialog";

type Loaded = { kind: "loading" } | { kind: "loaded"; preview: ForcePushPreview } | { kind: "failed"; message: string };

/**
 * The force push confirmation (#989, #1493). It reads what the push replaces once, when it
 * opens: per remote branch, the lease and the commits the remote loses, split into earlier
 * versions of your own commits and commits you never had. Confirming sends exactly those leases,
 * so a fetch while it is open makes the push refuse instead of silently moving the lease; and a
 * remote branch with commits you never had can't be force-pushed from here (git's
 * `--force-if-includes`).
 */
export function ForcePushDialog({
  target,
  branch,
  loadPreview,
  disabledReason,
  onConfirm,
  onCancel,
}: {
  /** `<remote>/<branch>` the push replaces, for the title and text. */
  target: string;
  /** The local branch pushed. */
  branch: string | null;
  loadPreview: () => Promise<ForcePushPreview>;
  /** Why the repository can't run it now (#514), or `null`. */
  disabledReason: string | null;
  onConfirm: (leases: ForcePushLease[]) => void;
  onCancel: () => void;
}) {
  const [loaded, setLoaded] = useState<Loaded>({ kind: "loading" });
  const loadRef = useRef(loadPreview);
  useEffect(() => {
    let live = true;
    loadRef
      .current()
      .then((preview) => live && setLoaded({ kind: "loaded", preview }))
      .catch((error: unknown) => {
        const message = error instanceof Error ? error.message : String((error as { message?: unknown })?.message ?? error);
        if (live) setLoaded({ kind: "failed", message });
      });
    return () => {
      live = false;
    };
  }, []);
  const targets = loaded.kind === "loaded" ? loaded.preview.targets : [];
  const foreign = targets.find((t) => t.foreign.count > 0);
  const reason =
    disabledReason ??
    (loaded.kind === "loading"
      ? "Checking what the remote branch loses…"
      : loaded.kind === "failed"
        ? `Couldn't check what the remote branch loses: ${loaded.message}`
        : foreign !== undefined
          ? "Pull or review the commits you never had first."
          : null);
  return (
    <ConfirmDialog
      title={`Force push to ${target}`}
      message={
        <>
          <p>
            Replaces {target} with your local {branch ?? "branch"}. It uses <code>--force-with-lease</code>: if {target}{" "}
            changed since this was shown, the push is refused.
          </p>
          {targets.map((t) => (
            <TargetLoss key={t.destination} target={t} fallback={target} />
          ))}
          <p>Undo can&apos;t take back a push.</p>
        </>
      }
      confirmLabel="Force push"
      tone="danger"
      confirmDisabled={reason !== null}
      confirmReason={reason}
      onConfirm={() => {
        if (reason !== null) return;
        onConfirm(targets.map((t) => ({ destination: t.destination, tip: t.tip })));
      }}
      onCancel={onCancel}
    />
  );
}

/** What one remote branch loses: your earlier versions, then the commits you never had. */
function TargetLoss({ target, fallback }: { target: ForcePushTarget; fallback: string }) {
  const name = target.tracking ?? fallback;
  const { rewritten, foreign } = target;
  if (rewritten.count === 0 && foreign.count === 0) {
    return <p>{name} has no commits your branch doesn&apos;t have.</p>;
  }
  return (
    <>
      {rewritten.count > 0 && (
        <>
          <p>
            {rewritten.count === 1
              ? `${name} loses the earlier version of your commit:`
              : `${name} loses the ${rewritten.count} earlier versions of your commits:`}
          </p>
          <CommitList lost={rewritten} />
        </>
      )}
      {foreign.count > 0 && (
        <>
          <p>
            {`${name} has ${foreign.count === 1 ? "1 commit" : `${foreign.count} commits`} you never had locally, by ${authors(foreign)}. A force push would remove ${foreign.count === 1 ? "it" : "them"}: pull or review ${foreign.count === 1 ? "it" : "them"} first.`}
          </p>
          <CommitList lost={foreign} />
        </>
      )}
    </>
  );
}

function authors(lost: LostCommits): string {
  return [...new Set(lost.commits.map((c) => c.author))].join(", ");
}

function CommitList({ lost }: { lost: LostCommits }) {
  const more = lost.count - lost.commits.length;
  return (
    <ul>
      {lost.commits.map((c) => (
        <li key={c.id}>
          <code>{c.id.slice(0, 7)}</code> {c.summary} ({c.author})
        </li>
      ))}
      {more > 0 && <li>and {more} more</li>}
    </ul>
  );
}
