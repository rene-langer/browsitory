import type { StashEntry } from "../ipc/RepoClient";

/** Branch from stash's name dialog (#1300). */
export function BranchFromStashDialog(props: {
  stash: StashEntry;
  branchNames: readonly string[];
  disabled: boolean;
  disabledReason: string | null;
  onCreate: (name: string) => Promise<string | null>;
  onCancel: () => void;
}) {
  void props;
  return null;
}
