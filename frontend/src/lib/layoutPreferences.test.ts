import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  readCommitBoxPosition,
  readDetailsPosition,
  useCommitBoxPosition,
  useDetailsPosition,
  writeCommitBoxPosition,
  writeDetailsPosition,
} from "./layoutPreferences";

afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

// #1263: the main view's columns and the commit box's place, per-machine preferences.
describe("layout preferences", () => {
  it("default to today's layout: details beside the graph, the commit box below the changes", () => {
    expect(readDetailsPosition()).toBe("beside");
    expect(readCommitBoxPosition()).toBe("bottom");
  });

  it("keep each choice and read an unknown stored value as the default", () => {
    writeDetailsPosition("below");
    writeCommitBoxPosition("top");
    expect(readDetailsPosition()).toBe("below");
    expect(readCommitBoxPosition()).toBe("top");

    localStorage.setItem("layout-details", "sideways");
    localStorage.setItem("layout-commit-box", "middle");
    expect(readDetailsPosition()).toBe("beside");
    expect(readCommitBoxPosition()).toBe("bottom");
  });

  it("tell every view of a change", () => {
    const details = renderHook(() => useDetailsPosition());
    const box = renderHook(() => useCommitBoxPosition());
    act(() => writeDetailsPosition("below"));
    act(() => writeCommitBoxPosition("top"));
    expect(details.result.current).toBe("below");
    expect(box.result.current).toBe("top");
  });

  it("keep a choice for the session when storage is blocked", () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    writeDetailsPosition("below");
    expect(readDetailsPosition()).toBe("below");
  });
});
