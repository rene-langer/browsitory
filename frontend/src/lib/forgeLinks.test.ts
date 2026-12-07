import { describe, expect, it } from "vitest";
import type { RemoteInfo, RemoteWeb } from "../ipc/RepoClient";
import { branchUrl, commitUrl, fileUrl, forgeName, lineUrl, linkWeb, upstreamBranchUrl } from "./forgeLinks";

const SHA = "0123456789abcdef0123456789abcdef01234567";
const github: RemoteWeb = { provider: "GitHub", url: "https://github.com/acme/app" };
const gitlab: RemoteWeb = { provider: "GitLab", url: "https://gitlab.com/group/sub/app" };
const bitbucket: RemoteWeb = { provider: "Bitbucket", url: "https://bitbucket.org/team/app" };
const gitea: RemoteWeb = { provider: "Gitea", url: "https://codeberg.org/ada/app" };

function remote(name: string, web: RemoteWeb | null): RemoteInfo {
  return { name, fetchUrl: `https://example.com/${name}.git`, pushUrl: null, authMode: null, authUsername: null, web };
}

describe("forge links (#1347)", () => {
  it("builds each provider's commit, file, line and branch URLs", () => {
    expect([commitUrl(github, SHA), fileUrl(github, SHA, "src/a.ts"), lineUrl(github, SHA, "src/a.ts", 42), branchUrl(github, "main")]).toEqual([
      `https://github.com/acme/app/commit/${SHA}`,
      `https://github.com/acme/app/blob/${SHA}/src/a.ts`,
      `https://github.com/acme/app/blob/${SHA}/src/a.ts#L42`,
      "https://github.com/acme/app/tree/main",
    ]);
    expect([commitUrl(gitlab, SHA), fileUrl(gitlab, SHA, "src/a.ts"), lineUrl(gitlab, SHA, "src/a.ts", 42), branchUrl(gitlab, "main")]).toEqual([
      `https://gitlab.com/group/sub/app/-/commit/${SHA}`,
      `https://gitlab.com/group/sub/app/-/blob/${SHA}/src/a.ts`,
      `https://gitlab.com/group/sub/app/-/blob/${SHA}/src/a.ts#L42`,
      "https://gitlab.com/group/sub/app/-/tree/main",
    ]);
    expect([
      commitUrl(bitbucket, SHA),
      fileUrl(bitbucket, SHA, "src/a.ts"),
      lineUrl(bitbucket, SHA, "src/a.ts", 42),
      branchUrl(bitbucket, "main"),
    ]).toEqual([
      `https://bitbucket.org/team/app/commits/${SHA}`,
      `https://bitbucket.org/team/app/src/${SHA}/src/a.ts`,
      `https://bitbucket.org/team/app/src/${SHA}/src/a.ts#lines-42`,
      "https://bitbucket.org/team/app/branch/main",
    ]);
    expect([commitUrl(gitea, SHA), fileUrl(gitea, SHA, "src/a.ts"), lineUrl(gitea, SHA, "src/a.ts", 42), branchUrl(gitea, "main")]).toEqual([
      `https://codeberg.org/ada/app/commit/${SHA}`,
      `https://codeberg.org/ada/app/src/commit/${SHA}/src/a.ts`,
      `https://codeberg.org/ada/app/src/commit/${SHA}/src/a.ts#L42`,
      "https://codeberg.org/ada/app/src/branch/main",
    ]);
  });

  it("percent-encodes each segment of a path or branch name, keeping the slashes", () => {
    expect(fileUrl(github, SHA, "docs/read me#1?.md")).toBe(`https://github.com/acme/app/blob/${SHA}/docs/read%20me%231%3F.md`);
    expect(branchUrl(github, "feature/ü&x")).toBe("https://github.com/acme/app/tree/feature/%C3%BC%26x");
  });

  it("names the forge, Codeberg and Forgejo by their host", () => {
    expect(forgeName(github)).toBe("GitHub");
    expect(forgeName(gitlab)).toBe("GitLab");
    expect(forgeName(bitbucket)).toBe("Bitbucket");
    expect(forgeName(gitea)).toBe("Codeberg");
    expect(forgeName({ provider: "Gitea", url: "https://forgejo.example.net/a/b" })).toBe("Forgejo");
    expect(forgeName({ provider: "Gitea", url: "https://git.example.org/a/b" })).toBe("Gitea");
  });

  it("links to the upstream remote's page, else origin's, else the first page", () => {
    const remotes = [remote("fork", gitlab), remote("origin", github), remote("plain", null)];
    expect(linkWeb(remotes, "fork")).toEqual(gitlab);
    expect(linkWeb(remotes, "plain")).toEqual(github);
    expect(linkWeb(remotes, null)).toEqual(github);
    expect(linkWeb([remote("plain", null), remote("fork", gitlab)], null)).toEqual(gitlab);
    expect(linkWeb([remote("plain", null)], "plain")).toBeNull();
    expect(linkWeb([{ ...remote("old", null), web: undefined }], null)).toBeNull();
  });

  it("finds a local branch's upstream page on the remote with the longest matching name", () => {
    const remotes = [remote("origin", github), remote("origin/mirror", gitlab), remote("plain", null)];
    expect(upstreamBranchUrl(remotes, "origin/feature/x")).toBe("https://github.com/acme/app/tree/feature/x");
    expect(upstreamBranchUrl(remotes, "origin/mirror/main")).toBe("https://gitlab.com/group/sub/app/-/tree/main");
    expect(upstreamBranchUrl(remotes, "plain/main")).toBeNull();
    expect(upstreamBranchUrl(remotes, "gone/main")).toBeNull();
  });
});
