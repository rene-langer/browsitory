import type { ArchiveOutcome, RepoClient } from "../ipc/RepoClient";

/** Stub (#1303). */
export function ExportArchiveDialog(_props: {
  repoPath: string;
  client: RepoClient;
  commitId: string;
  label: string | null;
  folder: string | null;
  onExported: (outcome: ArchiveOutcome) => void;
  onCancel: () => void;
}) {
  return null;
}
