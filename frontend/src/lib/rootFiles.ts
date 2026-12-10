import { ROOT_FILE_NAMES, type RepoClient, type RootFileName } from "../ipc/RepoClient";

/** The git dir's ignore file for this computer only (#1418): always "Open", created on demand. */
export const INFO_EXCLUDE = ".git/info/exclude";

/** "Open .gitignore" or, while it is missing, "Create .gitignore" (#624). */
export interface RootFileItem {
  name: RootFileName | typeof INFO_EXCLUDE;
  exists: boolean;
  label: string;
}

/**
 * The tab menu's and the palette's items for `existing` (`RepoClient.getRootFiles`), then
 * `.git/info/exclude`: none for a bare repository (`null`) or before the answer arrived
 * (`undefined`).
 */
export function rootFileItems(existing: readonly RootFileName[] | null | undefined): RootFileItem[] {
  if (existing == null) return [];
  const items: RootFileItem[] = ROOT_FILE_NAMES.map((name) => {
    const exists = existing.includes(name);
    return { name, exists, label: `${exists ? "Open" : "Create"} ${name}` };
  });
  items.push({ name: INFO_EXCLUDE, exists: true, label: `Open ${INFO_EXCLUDE}` });
  return items;
}

/**
 * Opens the work tree root's `name` in the editor, creating it empty first when it was missing.
 * Creating leaves a file that appeared in the meantime as it is. `.git/info/exclude` lies outside
 * the work tree: the host finds it (the main repository's for a linked worktree) and creates it.
 */
export async function openRootFile(client: RepoClient, repoPath: string, item: Pick<RootFileItem, "name" | "exists">): Promise<void> {
  if (item.name === INFO_EXCLUDE) return client.openInfoExclude(repoPath);
  if (!item.exists) await client.createRootFile(repoPath, item.name);
  await client.openInEditor(repoPath, item.name, null);
}
