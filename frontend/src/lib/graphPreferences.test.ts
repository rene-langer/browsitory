import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  readGraphDateColumn,
  readGraphOrder,
  readShowGraphStashes,
  subscribeGraphOrder,
  useGraphDateColumn,
  useGraphOrder,
  useShowGraphStashes,
  writeGraphDateColumn,
  writeGraphOrder,
  writeShowGraphStashes,
} from "./graphPreferences";

afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

// #1255 and #1254: the graph's order, the date its date column shows and whether it draws the
// stashes, per-machine preferences kept like the commit list's other view options.
describe("graph preferences", () => {
  it("default to the order the graph always had, the commit date and the stashes shown", () => {
    expect(readGraphOrder()).toBe("Default");
    expect(readGraphDateColumn()).toBe("Commit");
    expect(readShowGraphStashes()).toBe(true);
  });

  it("keep each choice", () => {
    writeGraphOrder("AuthorDate");
    writeGraphDateColumn("Author");
    writeShowGraphStashes(false);

    expect(readGraphOrder()).toBe("AuthorDate");
    expect(readGraphDateColumn()).toBe("Author");
    expect(readShowGraphStashes()).toBe(false);

    writeGraphOrder("CommitDate");
    writeShowGraphStashes(true);
    expect(readGraphOrder()).toBe("CommitDate");
    expect(readShowGraphStashes()).toBe(true);
  });

  it("read a stored value they don't know as the default", () => {
    localStorage.setItem("graph-order", "Random");
    localStorage.setItem("graph-date-column", "Reflog");
    localStorage.setItem("graph-stashes", "maybe");

    expect(readGraphOrder()).toBe("Default");
    expect(readGraphDateColumn()).toBe("Commit");
    expect(readShowGraphStashes()).toBe(true);
  });

  it("re-render their users and tell the order's subscribers when a choice changes", () => {
    const order = renderHook(() => useGraphOrder());
    const column = renderHook(() => useGraphDateColumn());
    const stashes = renderHook(() => useShowGraphStashes());
    const listener = vi.fn();
    const unsubscribe = subscribeGraphOrder(listener);

    act(() => {
      writeGraphOrder("AuthorDate");
      writeGraphDateColumn("Author");
      writeShowGraphStashes(false);
    });

    expect(order.result.current).toBe("AuthorDate");
    expect(column.result.current).toBe("Author");
    expect(stashes.result.current).toBe(false);
    expect(listener).toHaveBeenCalled();
    unsubscribe();
    listener.mockClear();
    act(() => writeGraphOrder("Default"));
    expect(listener).not.toHaveBeenCalled();
  });

  it("still apply a choice blocked storage can't keep", () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    const order = renderHook(() => useGraphOrder());

    act(() => writeGraphOrder("CommitDate"));

    expect(order.result.current).toBe("CommitDate");
  });
});
