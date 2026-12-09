/** `refs/remotes/origin/main` → `origin/main`, `refs/heads/main` → `main`, as the branch list shows them. */
export function shortRefName(ref: string): string {
  return ref.replace(/^refs\/(remotes|heads)\//, "");
}

/**
 * What a merge merges (#1393), as the merge dialog and its messages name it: a branch or a
 * remote-tracking branch by its short name, a tag by its name, a commit (a full id) by its
 * short id.
 */
export function mergeTargetName(target: string): string {
  if (/^([0-9a-f]{40}|[0-9a-f]{64})$/i.test(target)) return target.slice(0, 7);
  return target.replace(/^refs\/(remotes|heads|tags)\//, "");
}
