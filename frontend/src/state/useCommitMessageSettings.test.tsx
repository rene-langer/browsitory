import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { MAX_BODY_RULERS, type RepoClient } from "../ipc/RepoClient";
import { useCommitMessageSettings, useCommitMessageSettingsContext } from "./useCommitMessageSettings";
import { fakeRepoClient } from "../test/fakeRepoClient";

function clientWith(overrides: Partial<RepoClient>): RepoClient {
  return fakeRepoClient({
    getCommitMessageSettings: vi.fn(async () => ({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true })),
    setCommitMessageSettings: vi.fn(async () => {}),
    ...overrides,
  });
}

describe("useCommitMessageSettings", () => {
  it("loads persisted settings once, with defaults until then", async () => {
    const client = clientWith({
      getCommitMessageSettings: vi.fn(async () => ({ summaryLimit: 65, bodyRulers: [80], showRuler: false, spellCheck: true })),
    });
    const { result, rerender } = renderHook(() => useCommitMessageSettings(client));
    expect(result.current.settings).toEqual({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true });
    await waitFor(() => expect(result.current.settings.summaryLimit).toBe(65));
    rerender();
    expect(client.getCommitMessageSettings).toHaveBeenCalledTimes(1);
  });

  it("updates optimistically, clamps to 10..200 and persists the merged value", async () => {
    const client = clientWith({});
    const { result } = renderHook(() => useCommitMessageSettings(client));
    await waitFor(() => expect(client.getCommitMessageSettings).toHaveBeenCalled());
    act(() => result.current.update({ bodyRulers: [500] }));
    expect(result.current.settings.bodyRulers).toEqual([200]);
    act(() => result.current.update({ summaryLimit: 3.6 }));
    expect(result.current.settings.summaryLimit).toBe(10);
    await waitFor(() =>
      expect(client.setCommitMessageSettings).toHaveBeenLastCalledWith({ summaryLimit: 10, bodyRulers: [200], showRuler: true, spellCheck: true }),
    );
  });

  // #1259: several ruler columns, in order, each clamped, each once, at most MAX_BODY_RULERS.
  it("keeps the ruler columns sorted, clamped, once each and at most MAX_BODY_RULERS", async () => {
    const client = clientWith({});
    const { result } = renderHook(() => useCommitMessageSettings(client));
    await waitFor(() => expect(client.getCommitMessageSettings).toHaveBeenCalled());
    act(() => result.current.update({ bodyRulers: [72, 50, 72, 500, 3] }));
    expect(result.current.settings.bodyRulers).toEqual([10, 50, 72, 200]);
    await waitFor(() =>
      expect(client.setCommitMessageSettings).toHaveBeenLastCalledWith({
        summaryLimit: 50,
        bodyRulers: [10, 50, 72, 200],
        showRuler: true,
        spellCheck: true,
      }),
    );
    act(() => result.current.update({ bodyRulers: Array.from({ length: 12 }, (_, i) => 100 - i) }));
    expect(MAX_BODY_RULERS).toBe(8);
    expect(result.current.settings.bodyRulers).toEqual([89, 90, 91, 92, 93, 94, 95, 96]);
  });

  it("reads a column list it can't use as no ruler column, not as an error", async () => {
    const client = clientWith({
      getCommitMessageSettings: vi.fn(async () => ({ summaryLimit: 50, showRuler: true, spellCheck: false }) as never),
    });
    const { result } = renderHook(() => useCommitMessageSettings(client));
    await waitFor(() => expect(result.current.settings.spellCheck).toBe(false));
    expect(result.current.settings.bodyRulers).toEqual([]);
  });

  it("reverts and reports when persisting fails", async () => {
    const client = clientWith({ setCommitMessageSettings: vi.fn(async () => { throw new Error("disk full"); }) });
    const { result } = renderHook(() => useCommitMessageSettings(client));
    await waitFor(() => expect(client.getCommitMessageSettings).toHaveBeenCalled());
    act(() => result.current.update({ showRuler: false }));
    await waitFor(() => expect(result.current.error).toContain("disk full"));
    expect(result.current.settings.showRuler).toBe(true);
  });

  it("keeps defaults when loading fails", async () => {
    const client = clientWith({ getCommitMessageSettings: vi.fn(async () => { throw new Error("no config"); }) });
    const { result } = renderHook(() => useCommitMessageSettings(client));
    await waitFor(() => expect(client.getCommitMessageSettings).toHaveBeenCalled());
    expect(result.current.settings).toEqual({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true });
    expect(result.current.error).toBeNull();
  });

  it("falls back to defaults without a provider", () => {
    const { result } = renderHook(() => useCommitMessageSettingsContext());
    expect(result.current.settings).toEqual({ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: true });
  });
});
