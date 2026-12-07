import { describe, expect, it, vi } from "vitest";
import type { BranchInfo, RemoteInfo } from "../ipc/RepoClient";
import type { ForgeLinks } from "../state/forgeLinksContext";
import { localBranchMenuItems, remoteBranchMenuItems } from "./branchMenuItems";

const remotes: RemoteInfo[] = [
  {
    name: "origin",
    fetchUrl: "git@gitlab.com:group/app.git",
    pushUrl: null,
    authMode: null,
    authUsername: null,
    web: { provider: "GitLab", url: "https://gitlab.com/group/app" },
  },
  { name: "mirror", fetchUrl: "/srv/mirror.git", pushUrl: null, authMode: null, authUsername: null, web: null },
];
const forge = (): ForgeLinks => ({ remotes, web: remotes[0].web!, name: "GitLab", open: vi.fn(), copy: vi.fn() });
const blockers = { blocked: false, reason: null };
const graphFilter = { active: false, onShowAll: vi.fn() };

function localItems(branch: BranchInfo, links: ForgeLinks | null) {
  return localBranchMenuItems({
    branch,
    branches: [branch, { name: "main", isCurrent: true }],
    blockers,
    remoteCount: 2,
    upstream: null,
    onSwitchBranch: vi.fn(),
    onStartRename: vi.fn(),
    onMergeBranch: vi.fn(),
    onRebaseOnto: vi.fn(),
    onPushCurrentBranch: vi.fn(async () => {}),
    onOpenSetUpstream: vi.fn(),
    onClearUpstream: vi.fn(),
    onOpenPushDialog: vi.fn(),
    onIsolateGraphBranch: vi.fn(),
    shownInGraph: true,
    onToggleShownInGraph: vi.fn(),
    graphFilter,
    onCopy: vi.fn(),
    onDelete: vi.fn(),
    forge: links,
  });
}

function remoteItems(remoteName: string, links: ForgeLinks | null) {
  return remoteBranchMenuItems({
    remoteName,
    branchName: "feature/x",
    branches: [{ name: "main", isCurrent: true }],
    blockers,
    onCheckout: vi.fn(),
    onSetUpstream: vi.fn(async () => {}),
    onRebaseOnto: vi.fn(),
    onIsolateGraphBranch: vi.fn(),
    shownInGraph: true,
    onToggleShownInGraph: vi.fn(),
    graphFilter,
    onCopy: vi.fn(),
    onOpenDeleteRemoteBranch: vi.fn(),
    forge: links,
  });
}

describe("branch menus' forge links (#1347)", () => {
  it("opens a local branch's upstream on its remote's forge, next to Copy branch name", () => {
    const links = forge();
    const items = localItems({ name: "topic", isCurrent: false, upstream: "origin/feature/x" }, links);
    const labels = items.map((item) => item.label);
    expect(labels.indexOf("Open branch on GitLab")).toBe(labels.indexOf("Copy branch name") + 1);
    const open = items.find((item) => item.label === "Open branch on GitLab")!;
    expect(open.group).toBe("view");
    open.onSelect();
    expect(links.open).toHaveBeenCalledWith("https://gitlab.com/group/app/-/tree/feature/x");
  });

  it("has no branch link without an upstream on a forge remote, or without forge links", () => {
    const labels = (branch: BranchInfo, links: ForgeLinks | null) => localItems(branch, links).map((item) => item.label);
    expect(labels({ name: "topic", isCurrent: false, upstream: null }, forge())).not.toContain("Open branch on GitLab");
    expect(labels({ name: "topic", isCurrent: false, upstream: "mirror/topic" }, forge())).not.toContain("Open branch on GitLab");
    expect(labels({ name: "topic", isCurrent: false, upstream: "origin/topic" }, null)).not.toContain("Open branch on GitLab");
  });

  it("opens a remote branch on its remote's forge", () => {
    const links = forge();
    const items = remoteItems("origin", links);
    items.find((item) => item.label === "Open branch on GitLab")!.onSelect();
    expect(links.open).toHaveBeenCalledWith("https://gitlab.com/group/app/-/tree/feature/x");
    expect(remoteItems("mirror", forge()).map((item) => item.label)).not.toContain("Open branch on GitLab");
  });
});
