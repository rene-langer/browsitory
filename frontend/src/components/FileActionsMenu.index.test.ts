import { describe, expect, it, vi } from "vitest";
import { fileMenuItems, selectionMenuItems } from "./FileActionsMenu";

const tracked = { path: "src/a.ts", oldPath: null, staged: false, kind: "Modified" as const };
const untracked = { path: "logs/run.log", oldPath: null, staged: false, kind: "New" as const };

describe("FileActionsMenu index actions (#1394, #1399)", () => {
  const all = { exclude: true, stopTracking: true, setExecutable: true };
  const labels = (items: ReturnType<typeof fileMenuItems>) => items.map((item) => item.label);

  it("offers the ignore choices again under Ignore on this computer only, for .git/info/exclude", () => {
    const onPick = vi.fn();
    const items = fileMenuItems(untracked, onPick, undefined, null, false, false, all);
    expect(labels(items)).toEqual([
      "Discard changes…",
      "Stash file…",
      "Ignore file",
      "Ignore all *.log",
      "Ignore folder logs/",
      "Ignore on this computer only",
    ]);
    const local = items[5];
    expect(local.group).toBe(items[2].group);
    expect(local.submenu?.map((item) => item.label)).toEqual(["Ignore file", "Ignore all *.log", "Ignore folder logs/"]);
    local.submenu?.[1].onSelect();
    expect(onPick).toHaveBeenCalledWith({ kind: "exclude", pattern: "*.log" });
    local.submenu?.[0].onSelect();
    expect(onPick).toHaveBeenLastCalledWith({ kind: "exclude", pattern: "/logs/run.log" });
  });

  it("offers an untracked folder's Ignore folder on this computer only, escaped", () => {
    const onPick = vi.fn();
    const folder = { path: "[id]/", oldPath: null, staged: false, kind: "New" as const, untrackedFolder: true };
    const items = fileMenuItems(folder, onPick, undefined, null, false, false, all);
    expect(labels(items)).toEqual(["Stage folder", "Ignore folder", "Ignore folder on this computer only", "Delete folder…"]);
    items[2].onSelect();
    expect(onPick).toHaveBeenCalledWith({ kind: "exclude", pattern: "/\\[id]/" });
  });

  it("offers Stop tracking… and the executable mark on a tracked file in Changes", () => {
    const onPick = vi.fn();
    const items = fileMenuItems({ ...tracked, indexExecutable: false }, onPick, undefined, null, false, false, all);
    expect(labels(items)).toEqual(["Discard changes…", "Stash file…", "Stop tracking…", "Mark as executable"]);
    items[2].onSelect();
    expect(onPick).toHaveBeenCalledWith({ kind: "stopTracking" });
    items[3].onSelect();
    expect(onPick).toHaveBeenLastCalledWith({ kind: "setExecutable", executable: true });
  });

  it("offers Stop tracking… and Mark as not executable on a staged executable file", () => {
    const onPick = vi.fn();
    const staged = { path: "run.sh", oldPath: null, staged: true, kind: "Modified" as const, indexExecutable: true };
    const items = fileMenuItems(staged, onPick, undefined, null, false, false, all);
    expect(labels(items)).toEqual(["Stash file…", "Stop tracking…", "Mark as not executable"]);
    items[2].onSelect();
    expect(onPick).toHaveBeenCalledWith({ kind: "setExecutable", executable: false });
  });

  it("offers no executable mark without an index mode, and no Stop tracking for what isn't tracked", () => {
    expect(labels(fileMenuItems(tracked, vi.fn(), undefined, null, false, false, all))).toEqual([
      "Discard changes…",
      "Stash file…",
      "Stop tracking…",
    ]);
    const stagedDeletion = { path: "gone.txt", oldPath: null, staged: true, kind: "Deleted" as const };
    expect(labels(fileMenuItems(stagedDeletion, vi.fn(), undefined, null, false, false, all))).toEqual(["Stash file…"]);
    const added = { ...untracked, path: "new.txt", intentToAdd: true };
    expect(labels(fileMenuItems(added, vi.fn(), undefined, null, false, false, all))).toEqual([
      "Discard changes…",
      "Stash file…",
    ]);
    expect(labels(fileMenuItems(untracked, vi.fn(), undefined, null, false, false, all))).not.toContain("Stop tracking…");
    const conflicted = { path: "c.txt", oldPath: null, staged: false, kind: "Conflicted" as const };
    expect(fileMenuItems(conflicted, vi.fn(), undefined, null, false, false, all)).toEqual([]);
  });

  it("offers none of them when their actions are absent", () => {
    expect(labels(fileMenuItems({ ...tracked, indexExecutable: false }, vi.fn()))).toEqual(["Discard changes…", "Stash file…"]);
    expect(labels(fileMenuItems(untracked, vi.fn(), undefined, null, false, false, { stopTracking: true }))).toEqual([
      "Discard changes…",
      "Stash file…",
      "Ignore file",
      "Ignore all *.log",
      "Ignore folder logs/",
    ]);
  });
});

describe("selectionMenuItems index and conflict actions (#1394, #1399, #1395)", () => {
  const summary = {
    staged: false,
    actionable: 3,
    untracked: 1,
    excludable: 1,
    stopTrackable: 2,
    notExecutable: 1,
    executable: 1,
    resolvable: 2,
    markable: 2,
  };

  it("lists them after the existing actions and reports each pick", () => {
    const onPick = vi.fn();
    const items = selectionMenuItems(summary, onPick, null, null);
    expect(items.map((item) => item.label)).toEqual([
      "Stage 3 files",
      "Discard 3 files…",
      "Ignore 1 untracked file",
      "Ignore 1 untracked file on this computer only",
      "Stop tracking 2 files…",
      "Mark 1 file as executable",
      "Mark 1 file as not executable",
      "Stash 3 files…",
      "Use ours for 2 files",
      "Use theirs for 2 files",
      "Mark 2 files resolved",
    ]);
    const pick = (label: string) => items.find((item) => item.label === label)!.onSelect();
    pick("Ignore 1 untracked file on this computer only");
    expect(onPick).toHaveBeenLastCalledWith({ kind: "excludeSelection" });
    pick("Stop tracking 2 files…");
    expect(onPick).toHaveBeenLastCalledWith({ kind: "stopTrackingSelection" });
    pick("Mark 1 file as executable");
    expect(onPick).toHaveBeenLastCalledWith({ kind: "markExecutableSelection" });
    pick("Mark 1 file as not executable");
    expect(onPick).toHaveBeenLastCalledWith({ kind: "markNotExecutableSelection" });
    pick("Use ours for 2 files");
    expect(onPick).toHaveBeenLastCalledWith({ kind: "useOursSelection" });
    pick("Use theirs for 2 files");
    expect(onPick).toHaveBeenLastCalledWith({ kind: "useTheirsSelection" });
    pick("Mark 2 files resolved");
    expect(onPick).toHaveBeenLastCalledWith({ kind: "markResolvedSelection" });
  });

  it("offers Stop tracking and the executable marks for a staged selection too", () => {
    const staged = { staged: true, actionable: 2, untracked: 0, stopTrackable: 2, notExecutable: 0, executable: 2 };
    expect(selectionMenuItems(staged, vi.fn(), null, null).map((item) => item.label)).toEqual([
      "Unstage 2 files",
      "Stop tracking 2 files…",
      "Mark 2 files as not executable",
      "Stash 2 files…",
    ]);
  });

  it("shows each only for a count above zero, and none of them without their counts", () => {
    const none = { ...summary, excludable: 0, stopTrackable: 0, notExecutable: 0, executable: 0, resolvable: 0, markable: 0 };
    const plain = { staged: false, actionable: 3, untracked: 1 };
    const expected = ["Stage 3 files", "Discard 3 files…", "Ignore 1 untracked file", "Stash 3 files…"];
    expect(selectionMenuItems(none, vi.fn(), null, null).map((item) => item.label)).toEqual(expected);
    expect(selectionMenuItems(plain, vi.fn(), null, null).map((item) => item.label)).toEqual(expected);
  });

  it("disables them while another action is running", () => {
    const items = selectionMenuItems(summary, vi.fn(), "Another action is in progress.", null);
    for (const label of [
      "Ignore 1 untracked file on this computer only",
      "Stop tracking 2 files…",
      "Mark 1 file as executable",
      "Mark 1 file as not executable",
      "Use ours for 2 files",
      "Use theirs for 2 files",
      "Mark 2 files resolved",
    ]) {
      const item = items.find((candidate) => candidate.label === label)!;
      expect(item.disabled).toBe(true);
      expect(item.title).toBe("Another action is in progress.");
    }
  });
});
