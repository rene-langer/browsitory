import { describe, expect, it } from "vitest";
import { branchNameProblem, remoteNameProblem, tagNameProblem } from "./refName";

describe("branchNameProblem", () => {
  // Each name as `git check-ref-format --branch` judges it (#1279).
  it.each(["feat/new", "fix-123", "release/1.2.3", "", "feat/HEAD", "a./b", "a.lock.b", "a@b"])("accepts %s", (name) => {
    expect(branchNameProblem(name)).toBeNull();
  });
  it.each(["has space", "a..b", "-lead", "trail/", "x.lock", "a~b", "a:b", "end.", "a//b", "@"])("rejects %s", (name) => {
    expect(branchNameProblem(name)).not.toBeNull();
  });
  it.each([".wip", "feat/.wip", "a/.b", "a.lock/b", "a/b.lock/c"])("rejects %s, a part git rejects (#1279)", (name) => {
    expect(branchNameProblem(name)).toBe("No part of a branch name can start with . or end with .lock.");
  });
  it("rejects HEAD, which git branch refuses (#1279)", () => {
    expect(branchNameProblem("HEAD")).toBe("Branch name can't be HEAD.");
  });
});

describe("remoteNameProblem", () => {
  it.each(["origin", "my-fork", "team/fork", "fork.v2", ""])("accepts %s", (name) => {
    expect(remoteNameProblem(name)).toBeNull();
  });
  it.each(["has space", "a..b", "trail/", "/lead", "x.lock", "a/x.lock/b", ".hidden", "a/.b", "a~b", "a:b", "a//b", "a@{b"])(
    "rejects %s",
    (name) => {
      expect(remoteNameProblem(name)).not.toBeNull();
    },
  );
});

describe("tagNameProblem", () => {
  it.each(["v1.0.0", "release/2026-11", "v1_rc@2", ""])("accepts %s", (name) => {
    expect(tagNameProblem(name)).toBeNull();
  });
  it.each(["v 1", "v1~1", "a:b", "v1..2", "x@{1}", "-x", "+x", "/v1", "v1/", "a//b", "v1.", ".v1", "a/.b", "v1.lock", "a.lock/b", "@"])(
    "rejects %s",
    (name) => {
      expect(tagNameProblem(name)).not.toBeNull();
    },
  );
});
