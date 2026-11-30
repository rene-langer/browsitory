import { afterEach, describe, expect, it } from "vitest";
import { writeGraphOrder } from "../lib/graphPreferences";
import { toGraphSelection } from "./graphSelection";

afterEach(() => localStorage.clear());

describe("toGraphSelection", () => {
  it("walks no remote branch for a never-saved remote selection, first parents only when collapsed", () => {
    expect(toGraphSelection({ local: null, remote: null })).toEqual({ local: null, remote: [] });
    expect(toGraphSelection({ local: ["main"], remote: ["origin/main"] }, true)).toEqual({
      local: ["main"],
      remote: ["origin/main"],
      firstParent: true,
    });
  });

  // #1255: the graph, Go to and search walk in the order the preference names; the default
  // order is sent as no order at all.
  it("adds the graph's order unless it is the default", () => {
    expect(toGraphSelection({ local: null, remote: null }, false, "AuthorDate")).toEqual({
      local: null,
      remote: [],
      order: "AuthorDate",
    });
    expect(toGraphSelection({ local: null, remote: null }, true, "CommitDate")).toEqual({
      local: null,
      remote: [],
      firstParent: true,
      order: "CommitDate",
    });
    expect(toGraphSelection({ local: null, remote: null }, false, "Default")).toEqual({ local: null, remote: [] });
  });

  it("reads the order from the graph preference when not given one", () => {
    writeGraphOrder("CommitDate");

    expect(toGraphSelection({ local: null, remote: null })).toEqual({ local: null, remote: [], order: "CommitDate" });
  });
});
