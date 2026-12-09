import { describe, expect, it } from "vitest";
import type { RemoteInfo, UpstreamInfo } from "../ipc/RepoClient";
import { upstreamFetchRemote, upstreamName } from "./upstream";

const remote = (name: string): RemoteInfo => ({ name, fetchUrl: "x", pushUrl: null, authMode: null, authUsername: null });
const upstream: UpstreamInfo = { localBranch: "main", remoteName: "origin", remoteBranch: "main" };

describe("upstreamName (#1412)", () => {
  it("names the upstream as git does: by its tracking ref's short name", () => {
    expect(upstreamName({ ...upstream, trackingName: "origin/main" })).toBe("origin/main");
    expect(upstreamName({ ...upstream, remoteName: ".", remoteBranch: "base", trackingName: "base" })).toBe("base");
    expect(upstreamName({ ...upstream, remoteBranch: "feature", trackingName: "mirror/feature" })).toBe("mirror/feature");
  });

  it("falls back to <remote>/<branch> when no tracking ref is known", () => {
    expect(upstreamName(upstream)).toBe("origin/main");
    expect(upstreamName({ ...upstream, trackingName: null })).toBe("origin/main");
    expect(upstreamName({ ...upstream, remoteName: ".", remoteBranch: "base", trackingName: null })).toBe("base");
  });
});

describe("upstreamFetchRemote (#1412)", () => {
  it("fetches the upstream's remote, else the first remote", () => {
    expect(upstreamFetchRemote(upstream, [remote("fork"), remote("origin")])).toBe("origin");
    expect(upstreamFetchRemote(null, [remote("fork"), remote("origin")])).toBe("fork");
    expect(upstreamFetchRemote(null, [])).toBeNull();
  });

  it("never fetches the remote '.' of a local upstream: the first remote instead", () => {
    const local = { ...upstream, remoteName: ".", remoteBranch: "base" };
    expect(upstreamFetchRemote(local, [remote("origin")])).toBe("origin");
    expect(upstreamFetchRemote(local, [])).toBeNull();
  });
});
