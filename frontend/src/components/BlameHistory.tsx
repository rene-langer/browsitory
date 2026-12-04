import type { Blame, RepoClient } from "../ipc/RepoClient";
import type { SelectedRow } from "../state/useAppState";

/** A file's blame with "Blame before this change" (#1302). */
export function BlameHistory(props: {
  client: RepoClient;
  repoPath: string;
  blame: Blame;
  path: string;
  onSelectRow: (row: SelectedRow) => void;
}) {
  void props;
  return null;
}
