import { afterEach, describe, expect, it, vi } from "vitest";
import {
  readCommitAllWhenNothingStaged,
  readRecordOrigin,
  subscribeCommitOptions,
  writeCommitAllWhenNothingStaged,
  writeRecordOrigin,
} from "./commitOptions";

describe("commit options (#1349, #1350)", () => {
  afterEach(() => localStorage.clear());

  it("commits all when nothing is staged until that is turned off", () => {
    expect(readCommitAllWhenNothingStaged()).toBe(true);
    writeCommitAllWhenNothingStaged(false);
    expect(readCommitAllWhenNothingStaged()).toBe(false);
    writeCommitAllWhenNothingStaged(true);
    expect(readCommitAllWhenNothingStaged()).toBe(true);
  });

  it("records the origin per repository, off until turned on", () => {
    expect(readRecordOrigin("/a")).toBe(false);
    writeRecordOrigin("/a", true);
    expect(readRecordOrigin("/a")).toBe(true);
    expect(readRecordOrigin("/b")).toBe(false);
    writeRecordOrigin("/a", false);
    expect(readRecordOrigin("/a")).toBe(false);
  });

  it("tells subscribers about every change", () => {
    const listener = vi.fn();
    const unsubscribe = subscribeCommitOptions(listener);
    writeRecordOrigin("/a", true);
    writeCommitAllWhenNothingStaged(false);
    unsubscribe();
    writeRecordOrigin("/a", false);
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it("falls back to the defaults when storage is blocked", () => {
    const getItem = vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    expect(readCommitAllWhenNothingStaged()).toBe(true);
    expect(readRecordOrigin("/a")).toBe(false);
    getItem.mockRestore();
  });
});
