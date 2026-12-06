export type BranchTreeNode<T> =
  | { kind: "folder"; name: string; path: string; children: BranchTreeNode<T>[] }
  | { kind: "leaf"; name: string; path: string; value: T };

type FolderBuilder<T> = { children: Map<string, FolderBuilder<T> | { value: T }> };

function isFolderBuilder<T>(node: FolderBuilder<T> | { value: T }): node is FolderBuilder<T> {
  return "children" in node;
}

/**
 * A leaf's date for the newest-first order (#1317), seconds; `undefined` when unknown (sorted
 * last).
 */
export type BranchDate<T> = (value: T) => number | undefined;

// Splits each item's `path` on "/" into nested folders — e.g. "feat/foo" and "feat/bar" share a
// "feat" folder — mirroring how a filesystem tree view groups slash-delimited names. By name:
// folders first, then leaves. With `date`: newest first, a folder at its newest leaf's date.
export function buildBranchTree<T>(items: { path: string; value: T }[], date?: BranchDate<T>): BranchTreeNode<T>[] {
  const root: FolderBuilder<T> = { children: new Map() };

  for (const { path, value } of items) {
    const segments = path.split("/");
    let node = root;
    for (let i = 0; i < segments.length - 1; i += 1) {
      const segment = segments[i];
      const existing = node.children.get(segment);
      const next = existing !== undefined && isFolderBuilder(existing) ? existing : { children: new Map() };
      node.children.set(segment, next);
      node = next;
    }
    node.children.set(segments[segments.length - 1], { value });
  }

  const nodes = toNodes(root, "");
  return date === undefined ? nodes : byDate(nodes, date);
}

function toNodes<T>(builder: FolderBuilder<T>, prefix: string): BranchTreeNode<T>[] {
  const folders: BranchTreeNode<T>[] = [];
  const leaves: BranchTreeNode<T>[] = [];

  for (const [name, child] of builder.children) {
    const path = prefix === "" ? name : `${prefix}/${name}`;
    if (isFolderBuilder(child)) {
      folders.push({ kind: "folder", name, path, children: toNodes(child, path) });
    } else {
      leaves.push({ kind: "leaf", name, path, value: child.value });
    }
  }

  folders.sort((a, b) => a.name.localeCompare(b.name));
  leaves.sort((a, b) => a.name.localeCompare(b.name));
  return [...folders, ...leaves];
}

/** `nodes` (in name order) newest first, at every level; equal dates keep the name order. */
function byDate<T>(nodes: BranchTreeNode<T>[], date: BranchDate<T>): BranchTreeNode<T>[] {
  const dated = nodes.map((node) => ({
    node: node.kind === "leaf" ? node : { ...node, children: byDate(node.children, date) },
    newest: newestOf(node, date),
  }));
  // A stable sort: ties keep the order `nodes` came in.
  dated.sort((a, b) => (b.newest ?? -Infinity) - (a.newest ?? -Infinity) || 0);
  return dated.map(({ node }) => node);
}

function newestOf<T>(node: BranchTreeNode<T>, date: BranchDate<T>): number | undefined {
  if (node.kind === "leaf") return date(node.value);
  return node.children.reduce<number | undefined>((best, child) => {
    const time = newestOf(child, date);
    return time !== undefined && (best === undefined || time > best) ? time : best;
  }, undefined);
}
