import { describe, expect, it } from "vitest";
import { findInText, findStatusText } from "./findText";

describe("findInText (#1345)", () => {
  it("finds every match left to right, ignoring case unless asked", () => {
    expect(findInText("Needle, needle, NEEDLE", "needle", false)).toEqual([
      { start: 0, end: 6 },
      { start: 8, end: 14 },
      { start: 16, end: 22 },
    ]);
    expect(findInText("Needle, needle, NEEDLE", "needle", true)).toEqual([{ start: 8, end: 14 }]);
  });

  it("doesn't overlap matches", () => {
    expect(findInText("aaaa", "aa", false)).toEqual([
      { start: 0, end: 2 },
      { start: 2, end: 4 },
    ]);
  });

  it("takes the query literally", () => {
    expect(findInText("a.b a*b (x)", "a*b", false)).toEqual([{ start: 4, end: 7 }]);
    expect(findInText("a.b axb", ".", false)).toEqual([{ start: 1, end: 2 }]);
    expect(findInText("call(x)", "(x)", false)).toEqual([{ start: 4, end: 7 }]);
  });

  it("ignores the case of letters beyond ASCII, keeping the offsets", () => {
    expect(findInText("ÄRGER ärger", "ärger", false)).toEqual([
      { start: 0, end: 5 },
      { start: 6, end: 11 },
    ]);
    expect(findInText("😀 Über", "über", false)).toEqual([{ start: 3, end: 7 }]);
  });

  it("finds nothing for an empty query", () => {
    expect(findInText("anything", "", false)).toEqual([]);
  });
});

describe("findStatusText (#1345)", () => {
  it("says which match of how many, or that there is none", () => {
    expect(findStatusText({ query: "x", count: 17, current: 2, capped: false, notLoadedLines: 0, notLoadedFiles: 0 })).toBe(
      "3 of 17",
    );
    expect(findStatusText({ query: "x", count: 0, current: null, capped: false, notLoadedLines: 0, notLoadedFiles: 0 })).toBe(
      "No matches",
    );
    expect(
      findStatusText({ query: "x", count: 10000, current: 0, capped: true, notLoadedLines: 0, notLoadedFiles: 0 }),
    ).toBe("1 of more than 10,000");
  });

  it("says nothing before a query", () => {
    expect(findStatusText({ query: "", count: 0, current: null, capped: false, notLoadedLines: 5, notLoadedFiles: 1 })).toBe("");
  });

  it("names what wasn't searched because it isn't loaded", () => {
    expect(
      findStatusText({ query: "x", count: 1, current: 0, capped: false, notLoadedLines: 2500, notLoadedFiles: 0 }),
    ).toBe("1 of 1. Not searched: 2,500 lines not loaded");
    expect(
      findStatusText({ query: "x", count: 0, current: null, capped: false, notLoadedLines: 1, notLoadedFiles: 2 }),
    ).toBe("No matches. Not searched: 2 files and 1 line not loaded");
    expect(
      findStatusText({ query: "x", count: 0, current: null, capped: false, notLoadedLines: 0, notLoadedFiles: 1 }),
    ).toBe("No matches. Not searched: 1 file not loaded");
  });

  it("writes the numbers as the dates are written (#1461)", () => {
    const status = { query: "x", count: 10000, current: 1233, capped: true, notLoadedLines: 2500, notLoadedFiles: 0 };
    expect(findStatusText(status, "Iso", "de-DE")).toBe("1,234 of more than 10,000. Not searched: 2,500 lines not loaded");
    expect(findStatusText(status, "System", "de-DE")).toBe(
      "1.234 of more than 10.000. Not searched: 2.500 lines not loaded",
    );
  });
});
