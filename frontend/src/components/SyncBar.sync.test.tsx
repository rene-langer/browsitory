import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { RemoteInfo, UpstreamInfo } from "../ipc/RepoClient";
import { SyncBar } from "./SyncBar";

const remote: RemoteInfo = { name: "origin", fetchUrl: "x", pushUrl: null, authMode: null, authUsername: null };
const upstream: UpstreamInfo = {
  localBranch: "main",
  remoteName: "origin",
  remoteBranch: "main",
  ahead: 1,
  behind: 2,
  pushBranch: "main",
  trackingName: "origin/main",
};

function renderBar(overrides: Partial<React.ComponentProps<typeof SyncBar>> = {}) {
  const props = {
    remotes: [remote],
    upstream,
    detachedAt: null,
    operationDisabled: false,
    operationDisabledReason: null,
    onFetch: vi.fn(),
    onPull: vi.fn(),
    onPush: vi.fn(),
    onSync: vi.fn(),
    prune: false,
    onFetchAll: vi.fn(),
    onTogglePrune: vi.fn(),
    onPublish: vi.fn(),
    pullStrategy: { current: null, onPullWith: vi.fn() },
    ...overrides,
  };
  render(<SyncBar {...props} />);
  return props;
}

describe("SyncBar's Sync (#1392)", () => {
  it("offers Sync in the Pull menu, naming the branch and its upstream", () => {
    const props = renderBar();
    fireEvent.click(screen.getByRole("button", { name: "Pull options" }));
    const sync = screen.getByRole("menuitem", { name: "Sync main with origin/main" });
    expect(sync).toHaveAttribute("title", "Pull, then push the branch's commits to origin/main");
    fireEvent.click(sync);
    expect(props.onSync).toHaveBeenCalled();
  });

  it("leaves Sync out without an upstream", () => {
    renderBar({ upstream: null, pullStrategy: { current: null, onPullWith: vi.fn() } });
    expect(screen.queryByRole("menuitem", { name: /^Sync/ })).toBeNull();
  });
});

describe("SyncBar with a local upstream (#1412)", () => {
  const local: UpstreamInfo = {
    localBranch: "feature",
    remoteName: ".",
    remoteBranch: "main",
    ahead: 1,
    behind: 1,
    pushRemote: ".",
    pushBranch: "main",
    trackingName: "main",
  };

  it("names the upstream as git does, not ./main", () => {
    renderBar({ upstream: local });
    expect(screen.getByRole("button", { name: "Pull" })).toHaveAttribute("title", expect.stringMatching(/^Pull from main/));
    expect(screen.getByText("1 ahead, 1 behind main")).toBeInTheDocument();
    expect(screen.queryByText(/\.\/main/)).toBeNull();
  });

  it("fetches the first remote, never the remote '.'", () => {
    const props = renderBar({ upstream: local });
    fireEvent.click(screen.getByRole("button", { name: "Fetch" }));
    expect(props.onFetch).toHaveBeenCalledWith("origin");
  });

  it("names a refspec-mapped upstream by its tracking ref", () => {
    renderBar({ upstream: { ...upstream, trackingName: "mirror/main" } });
    expect(screen.getByText("1 ahead, 2 behind mirror/main")).toBeInTheDocument();
  });
});
