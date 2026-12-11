import { describe, expect, it, vi } from "vitest";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { INFO_EXCLUDE, openRootFile, rootFileItems } from "./rootFiles";

describe("rootFileItems", () => {
  it("offers Open .git/info/exclude after the work tree's own files (#1418)", () => {
    expect(rootFileItems([".gitignore"]).map((item) => item.label)).toEqual([
      "Open .gitignore",
      "Create .gitattributes",
      "Open .git/info/exclude",
    ]);
  });

  it("offers nothing for a bare repository or before the answer arrived", () => {
    expect(rootFileItems(null)).toEqual([]);
    expect(rootFileItems(undefined)).toEqual([]);
  });
});

describe("openRootFile", () => {
  it("opens .git/info/exclude through its own call, which creates it when missing (#1418)", async () => {
    const openInfoExclude = vi.fn(async () => {});
    const openInEditor = vi.fn(async () => {});
    const createRootFile = vi.fn(async () => {});
    const client = fakeRepoClient({ openInfoExclude, openInEditor, createRootFile }, "empty");

    await openRootFile(client, "/repo", { name: INFO_EXCLUDE, exists: true });

    expect(openInfoExclude).toHaveBeenCalledWith("/repo");
    expect(openInEditor).not.toHaveBeenCalled();
    expect(createRootFile).not.toHaveBeenCalled();
  });
});
