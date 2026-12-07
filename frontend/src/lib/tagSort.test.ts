import { beforeEach, describe, expect, it } from "vitest";
import type { TagInfo } from "../ipc/RepoClient";
import { readTagOrder, sortTags, writeTagOrder } from "./tagSort";

const tag = (name: string, creatorTimestamp: number | null, versionRank: number, annotated = false): TagInfo => ({
  name,
  targetId: "t",
  commitId: "c",
  annotated,
  message: annotated ? "message" : null,
  taggerName: annotated ? "Tagger" : null,
  timestamp: annotated ? creatorTimestamp : null,
  creatorTimestamp,
  versionRank,
});

// `tagged_repo()` of crates/git-core/tests/tag_sort.rs as `list_tags` returns it without
// `tag.sort`, and the orders git printed for it (`git tag -l --sort=…`, git 2.56.1).
const FIXTURE: TagInfo[] = [
  tag("1.2.3", 3000, 0),
  tag("Zeta", 2000, 1),
  tag("outer", 3500, 2, true),
  tag("release", 4000, 3, true),
  tag("tree-annotated", 500, 4, true),
  tag("tree-light", null, 5),
  tag("v01.2", 1000, 6),
  tag("v1.0", 1000, 8),
  tag("v1.0.0", 1000, 9),
  tag("v1.02", 1000, 7),
  tag("v1.10.0", 2500, 11, true),
  tag("v1.10.0.1", 3000, 12),
  tag("v1.9.0", 1000, 10),
  tag("v2.0.0", 3000, 13),
  tag("v2.0.0-beta1", 1500, 14, true),
  tag("v2.0.0-pre", 3000, 15),
  tag("v2.0.0-rc1", 2500, 16, true),
  tag("v2.0.0-rc2", 2000, 17),
];
const GIT_REFNAME = [
  "1.2.3", "Zeta", "outer", "release", "tree-annotated", "tree-light", "v01.2", "v1.0", "v1.0.0", "v1.02",
  "v1.10.0", "v1.10.0.1", "v1.9.0", "v2.0.0", "v2.0.0-beta1", "v2.0.0-pre", "v2.0.0-rc1", "v2.0.0-rc2",
];
const GIT_MINUS_V_REFNAME = [
  "v2.0.0-rc2", "v2.0.0-rc1", "v2.0.0-pre", "v2.0.0-beta1", "v2.0.0", "v1.10.0.1", "v1.10.0", "v1.9.0",
  "v1.0.0", "v1.0", "v1.02", "v01.2", "tree-light", "tree-annotated", "release", "outer", "Zeta", "1.2.3",
];
const GIT_MINUS_CREATORDATE = [
  "release", "outer", "1.2.3", "v1.10.0.1", "v2.0.0", "v2.0.0-pre", "v1.10.0", "v2.0.0-rc1", "Zeta",
  "v2.0.0-rc2", "v2.0.0-beta1", "v01.2", "v1.0", "v1.0.0", "v1.02", "v1.9.0", "tree-annotated", "tree-light",
];

const names = (tags: TagInfo[]) => tags.map((t) => t.name);
const shuffled = [...FIXTURE].reverse();

describe("sortTags (#1351)", () => {
  it("sorts by name as git tag --sort=refname", () => {
    expect(names(sortTags(shuffled, "name"))).toEqual(GIT_REFNAME);
  });

  it("sorts by version, newest first, as git tag --sort=-v:refname", () => {
    expect(names(sortTags(shuffled, "version"))).toEqual(GIT_MINUS_V_REFNAME);
  });

  it("sorts by date, newest first, as git tag --sort=-creatordate", () => {
    expect(names(sortTags(shuffled, "date"))).toEqual(GIT_MINUS_CREATORDATE);
  });

  it("keeps the backend's order (git's tag.sort) without a choice", () => {
    expect(names(sortTags(shuffled, null))).toEqual(names(shuffled));
  });

  it("compares names by code point, as git compares bytes", () => {
    const sorted = sortTags(
      ["b", "\u{1F600}", "Zeta", "！", "a", "ä", "z"].map((name, i) => tag(name, null, i)),
      "name",
    );
    expect(names(sorted)).toEqual(["Zeta", "a", "b", "z", "ä", "！", "\u{1F600}"]);
  });

  it("returns a new list and leaves the given one as it was", () => {
    const given = [...shuffled];
    sortTags(given, "version");
    expect(names(given)).toEqual(names(shuffled));
  });
});

describe("the remembered tag order (#1351)", () => {
  beforeEach(() => localStorage.clear());

  it("is remembered per repository, and none means git's order", () => {
    expect(readTagOrder("/repo/a")).toBeNull();
    writeTagOrder("/repo/a", "version");
    writeTagOrder("/repo/b", "date");
    expect(readTagOrder("/repo/a")).toBe("version");
    expect(readTagOrder("/repo/b")).toBe("date");
    writeTagOrder("/repo/a", null);
    expect(readTagOrder("/repo/a")).toBeNull();
    expect(readTagOrder("/repo/b")).toBe("date");
  });

  it("reads an unknown stored value as no choice", () => {
    writeTagOrder("/repo/a", "name");
    for (const key of Object.keys(localStorage)) localStorage.setItem(key, "sideways");
    expect(readTagOrder("/repo/a")).toBeNull();
  });
});
