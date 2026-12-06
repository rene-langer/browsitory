import type { RepoClient } from "../ipc/RepoClient";
import type { SelectedRow } from "../state/useAppState";

export function FileBlamePane(props: {
  client: RepoClient;
  repoPath: string;
  path: string;
  line?: number;
  onClose: () => void;
  onSelectRow: (row: SelectedRow) => void;
}) {
  void props;
  return null;
}
