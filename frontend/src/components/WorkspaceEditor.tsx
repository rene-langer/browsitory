import { useEffect, useState } from "react";
import type { RepoClient, Workspace } from "../ipc/RepoClient";
import { InlineError } from "./primitives/InlineError";
import { Panel } from "./primitives/Panel";
import styles from "./WorkspaceEditor.module.css";

function basename(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const segments = trimmed.split(/[\\/]/);
  return segments[segments.length - 1] || trimmed;
}

export function WorkspaceEditor({
  client,
  existing,
  aliases,
  onSave,
  onCancel,
}: {
  client: RepoClient;
  /** Tab names by repository path (#625): a member with one is listed by it. */
  aliases?: ReadonlyMap<string, string>;
  existing?: Workspace;
  onSave: (name: string, root: string, members: string[]) => Promise<void>;
  onCancel: () => void;
}) {
  const [root, setRoot] = useState<string | null>(existing?.rootPath ?? null);
  const [candidates, setCandidates] = useState<string[] | null>(null);
  // Each found member's canonical path: tab names are kept by it (#230), while the members stay
  // as the scan finds them, which differs under a root reached through a link (#1251).
  const [canonicalPaths, setCanonicalPaths] = useState<ReadonlyMap<string, string>>(() => new Map());
  const [selected, setSelected] = useState<Set<string>>(new Set(existing?.memberPaths ?? []));
  const [name, setName] = useState(existing?.name ?? "");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (root === null) return;
    client
      .scanReposInRoot(root)
      .then(async (found) => {
        // Without them the members are still listed, by folder name.
        const canonical = await client.canonicalRepoPaths(found).catch(() => []);
        const byPath = new Map<string, string>();
        found.forEach((path, index) => {
          const resolved = canonical[index];
          if (resolved) byPath.set(path, resolved);
        });
        setCanonicalPaths(byPath);
        setCandidates(found);
        if (existing === undefined) {
          setSelected(new Set(found));
        } else {
          const savedMembers = new Set(existing.memberPaths);
          setSelected(new Set(found.filter((path) => savedMembers.has(path))));
        }
      })
      .catch((err: unknown) => setError(String(err)));
    // Only re-scan when `root` itself changes (picked once in create mode, fixed in edit mode)
    // — `existing`/`client` are stable identities for the component's lifetime.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [root]);

  const handleChooseRoot = () => {
    client
      .pickRepoFolder()
      .then((picked) => {
        if (picked === null) return;
        setRoot(picked);
        setName(basename(picked));
      })
      .catch((err: unknown) => setError(String(err)));
  };

  const toggle = (path: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const handleSave = () => {
    if (root === null) return;
    onSave(name, root, Array.from(selected)).catch((err: unknown) => setError(String(err)));
  };

  return (
    <Panel title={existing === undefined ? "New workspace" : "Edit workspace"}>
      {error !== null && <InlineError message={error} onDismiss={() => setError(null)} />}
      {root === null ? (
        <div className={styles.actions}>
          <button type="button" onClick={handleChooseRoot}>
            Choose root folder
          </button>
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
        </div>
      ) : (
        <>
          <p title={root}>{root}</p>
          {candidates !== null && (
            <ul className={styles.list}>
              {candidates.map((path) => (
                <li key={path} className={styles.row}>
                  <input
                    type="checkbox"
                    id={`member-${path}`}
                    aria-label={path}
                    checked={selected.has(path)}
                    onChange={() => toggle(path)}
                  />
                  <label htmlFor={`member-${path}`} title={path}>
                    {aliases?.get(canonicalPaths.get(path) ?? path) ?? basename(path)}
                  </label>
                </li>
              ))}
            </ul>
          )}
          <label>
            Workspace name
            <input
              aria-label="Workspace name"
              value={name}
              onChange={(event) => setName(event.target.value)}
            />
          </label>
          <div className={styles.actions}>
            <button
              type="button"
              disabled={candidates === null || selected.size === 0 || name.trim() === ""}
              onClick={handleSave}
            >
              Save
            </button>
            <button type="button" onClick={onCancel}>
              Cancel
            </button>
          </div>
        </>
      )}
    </Panel>
  );
}
