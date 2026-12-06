import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { removeShortcutChord, resetAllShortcuts } from "../lib/keymap";
import type { RemoteInfo, UpstreamInfo } from "../ipc/RepoClient";
import { SyncBar } from "./SyncBar";
import styles from "./SyncBar.module.css";
import syncBarCss from "./SyncBar.module.css?raw";

const remote: RemoteInfo = { name: "origin", fetchUrl: "x", pushUrl: null, authMode: null, authUsername: null };
const upstream: UpstreamInfo = {
  localBranch: "main",
  remoteName: "origin",
  remoteBranch: "main",
  ahead: 2,
  behind: 1,
};

function renderBar(overrides: Partial<React.ComponentProps<typeof SyncBar>> = {}) {
  const props = {
    remotes: [remote],
    upstream,
    detachedAt: null,
    operationDisabled: false,
    operationDisabledReason: null,
    onFetch: vi.fn(),
    onPull: vi.fn(),
    onPush: vi.fn(),
    prune: false,
    onFetchAll: vi.fn(),
    onTogglePrune: vi.fn(),
    onPublish: vi.fn(),
    ...overrides,
  };
  render(<SyncBar {...props} />);
  return props;
}

describe("SyncBar", () => {
  it("shows ahead and behind counts", () => {
    renderBar();

    expect(screen.getByText("↑2")).toBeInTheDocument();
    expect(screen.getByText("↓1")).toBeInTheDocument();
  });

  it("puts ↓n on Pull and ↑n on Push, each only when it isn't zero (#1006)", () => {
    renderBar({ upstream: { ...upstream, ahead: 2, behind: 0 } });
    const push = screen.getByRole("button", { name: "Push" });
    const pull = screen.getByRole("button", { name: "Pull" });
    expect(within(push).getByText("↑2")).toBeInTheDocument();
    expect(pull).toHaveTextContent(/^Pull$/);
    expect(screen.queryByText("↓0")).toBeNull();
    // Said in words for assistive tech, as before.
    expect(screen.getByText("2 ahead, 0 behind origin/main").closest('[role="status"]')).not.toBeNull();
  });

  it("says ahead and behind in words as the status's text, which a live region announces (#1006)", () => {
    renderBar();
    const words = screen.getByText("2 ahead, 1 behind origin/main");
    expect(words.closest('[role="status"]')).not.toBeNull();
    expect(words.closest('[role="status"]')).not.toHaveAttribute("aria-label");
  });

  it("puts ↓n on Pull when it has a menu too (#1006)", () => {
    renderBar({ upstream: { ...upstream, ahead: 0, behind: 3 }, pullStrategy: { current: null, onPullWith: vi.fn() } });
    expect(within(screen.getByRole("button", { name: "Pull" })).getByText("↓3")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Push" })).toHaveTextContent(/^Push$/);
  });

  it("hides counts when the tracking ref was never fetched", () => {
    renderBar({ upstream: { ...upstream, ahead: null, behind: null } });

    expect(screen.queryByText(/↑/)).toBeNull();
  });

  it("fetches and pushes against the upstream's remote and pulls the upstream", () => {
    const props = renderBar();

    fireEvent.click(screen.getByRole("button", { name: /Fetch/ }));
    fireEvent.click(screen.getByRole("button", { name: /Pull/ }));
    fireEvent.click(screen.getByRole("button", { name: /Push/ }));

    expect(props.onFetch).toHaveBeenCalledWith("origin");
    expect(props.onPull).toHaveBeenCalledTimes(1);
    expect(props.onPush).toHaveBeenCalledWith("origin");
  });

  it("fetches the only remote when there is no upstream, disables Pull, and offers to publish", () => {
    const props = renderBar({ upstream: null });

    fireEvent.click(screen.getByRole("button", { name: /Fetch/ }));

    expect(props.onFetch).toHaveBeenCalledWith("origin");
    expect(screen.getByRole("button", { name: /Pull/ })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("button", { name: /Push/ })).not.toHaveAttribute("aria-disabled");
  });

  it("disables everything with no remotes", () => {
    renderBar({ remotes: [], upstream: null });

    expect(screen.getByRole("button", { name: /Fetch/ })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("button", { name: /Push/ })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("button", { name: /Push/ })).toHaveAccessibleDescription("No remote configured.");
  });

  it("opens fetch actions: Fetch all remotes and the Prune checkbox", () => {
    const props = renderBar({ prune: true });
    const chevron = screen.getByRole("button", { name: "More fetch actions" });
    expect(chevron).toHaveAttribute("aria-haspopup", "menu");
    expect(chevron).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(chevron);
    expect(chevron).toHaveAttribute("aria-expanded", "true");
    fireEvent.click(screen.getByRole("menuitem", { name: "Fetch all remotes" }));
    expect(props.onFetchAll).toHaveBeenCalled();
    expect(screen.queryByRole("menu")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "More fetch actions" }));
    const prune = screen.getByRole("menuitemcheckbox", { name: "Prune" });
    expect(prune).toHaveAttribute("aria-checked", "true");
    expect(prune).toHaveAttribute("title", "Remove remote-tracking branches that were deleted on the remote");
    fireEvent.click(prune);
    expect(props.onTogglePrune).toHaveBeenCalledWith(false);
  });

  it("offers the pull strategies in Pull's menu, checking the one in effect (#652)", () => {
    const onPullWith = vi.fn();
    renderBar({ pullStrategy: { current: "Rebase", onPullWith } });

    fireEvent.click(screen.getByRole("button", { name: "Pull options" }));
    expect(screen.getByRole("menuitemcheckbox", { name: "Pull with rebase" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("menuitemcheckbox", { name: "Pull with merge" })).toHaveAttribute("aria-checked", "false");
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Pull, fast-forward only" }));
    expect(onPullWith).toHaveBeenCalledWith("FastForwardOnly");
  });

  it("disables Pull's menu with Pull", () => {
    renderBar({ upstream: null, pullStrategy: { current: null, onPullWith: vi.fn() } });
    expect(screen.getByRole("button", { name: "Pull" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("button", { name: "Pull options" })).toHaveAttribute("aria-disabled", "true");
  });

  it("disables fetch actions exactly when Fetch is disabled", () => {
    renderBar({ remotes: [], upstream: null });
    expect(screen.getByRole("button", { name: "More fetch actions" })).toHaveAttribute("aria-disabled", "true");
  });

  it("disables fetch actions while another operation runs", () => {
    renderBar({ operationDisabled: true, operationDisabledReason: "Busy." });
    expect(screen.getByRole("button", { name: "More fetch actions" })).toHaveAttribute("aria-disabled", "true");
  });

  it("publishes through the push dialog when the branch has no upstream", () => {
    const props = renderBar({ upstream: null });
    const push = screen.getByRole("button", { name: "Push" });
    expect(push).not.toHaveAttribute("aria-disabled");
    expect(push).toHaveAttribute("title", "Push this branch to a remote and set its upstream… (Ctrl+Shift+K)");
    fireEvent.click(push);
    expect(props.onPublish).toHaveBeenCalled();
    expect(props.onPush).not.toHaveBeenCalled();
  });

  it("names the push target, or says Push will ask when push.default does not choose one", () => {
    renderBar({ upstream: { ...upstream, localBranch: "fx", remoteBranch: "feature-x", pushBranch: "feature-x" } });
    expect(screen.getByRole("button", { name: "Push" })).toHaveAttribute("title", "Push to origin/feature-x (Ctrl+Shift+K)");
  });

  it("asks where to push when push.default does not choose a target", () => {
    const props = renderBar({ upstream: { ...upstream, localBranch: "fx", remoteBranch: "feature-x", pushBranch: null } });
    const push = screen.getByRole("button", { name: "Push" });
    expect(push).toHaveAttribute("title", "Choose where to push fx on origin… (Ctrl+Shift+K)");
    fireEvent.click(push);
    expect(props.onPush).toHaveBeenCalledWith("origin");
  });

  it("pushes to the upstream's push remote and names it there (#1295)", () => {
    const props = renderBar({
      upstream: { ...upstream, localBranch: "fx", remoteBranch: "main", pushRemote: "fork", pushBranch: "fx" },
    });
    const push = screen.getByRole("button", { name: "Push" });
    expect(push).toHaveAttribute("title", "Push to fork/fx (Ctrl+Shift+K)");
    fireEvent.click(push);
    expect(props.onPush).toHaveBeenCalledWith("fork");
  });

  it("asks where to push on the push remote when push.default chooses nothing there (#1295)", () => {
    const props = renderBar({
      upstream: { ...upstream, localBranch: "fx", remoteName: "fork", remoteBranch: "main", pushRemote: "origin", pushBranch: null },
    });
    const push = screen.getByRole("button", { name: "Push" });
    expect(push).toHaveAttribute("title", "Choose where to push fx on origin… (Ctrl+Shift+K)");
    fireEvent.click(push);
    expect(props.onPush).toHaveBeenCalledWith("origin");
  });

  it("publishes a branch without an upstream to push.autoSetupRemote's remote, without the dialog (#1296)", () => {
    const props = renderBar({ upstream: null, autoPushRemote: "fork" });
    const push = screen.getByRole("button", { name: "Push" });
    expect(push).toHaveAttribute("title", "Push this branch to fork and set its upstream (Ctrl+Shift+K)");
    fireEvent.click(push);
    expect(props.onPush).toHaveBeenCalledWith("fork");
    expect(props.onPublish).not.toHaveBeenCalled();
  });

  it("keeps Push disabled without upstream on a detached HEAD", () => {
    renderBar({ upstream: null, detachedAt: "abc1234" });
    expect(screen.getByRole("button", { name: "Push" })).toHaveAttribute("aria-disabled", "true");
  });

  it("disables all actions while another operation runs, with the reason as their description (#664)", () => {
    const props = renderBar({ operationDisabled: true, operationDisabledReason: "A transfer is in progress." });

    for (const name of ["Fetch", "Pull", "Push"]) {
      const button = screen.getByRole("button", { name });
      expect(button).toHaveAttribute("aria-disabled", "true");
      expect(button).not.toHaveAttribute("title");
      expect(button).toHaveAccessibleDescription("A transfer is in progress.");
      // Still focusable, so the reason can be read; a click does nothing.
      button.focus();
      expect(button).toHaveFocus();
      fireEvent.click(button);
    }
    expect(screen.getAllByRole("tooltip", { hidden: true }).map((tip) => tip.textContent)).toContain(
      "A transfer is in progress.",
    );
    expect(props.onFetch).not.toHaveBeenCalled();
    expect(props.onPull).not.toHaveBeenCalled();
    expect(props.onPush).not.toHaveBeenCalled();
    expect(props.onPublish).not.toHaveBeenCalled();
  });

  it("shows a detached HEAD and disables push and pull", () => {
    renderBar({ detachedAt: "abc1234" });

    expect(screen.getByText("HEAD detached at abc1234")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Push/ })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("button", { name: /Pull/ })).toHaveAttribute("aria-disabled", "true");
  });
});

describe("SyncBar last fetch", () => {
  it("lets the last fetch's slot shrink to its text in a narrow window (#1006)", () => {
    const narrow = [...syncBarCss.matchAll(/@media\s*\(max-width:\s*([\d.]+)rem\)\s*\{([\s\S]*?)\n\}/g)];
    const slot = narrow.find(([, , body]) => /\.lastFetch\s*\{[^}]*min-width:\s*0\b/.test(body));
    expect(slot).toBeDefined();
    // At 900 px and in a narrow VS Code panel the fixed slot gives way.
    expect(Number(slot![1]) * 16).toBeGreaterThan(900);
  });

  it("shows nothing before the first fetch of the session", () => {
    renderBar({ lastFetchedAt: null });

    expect(screen.queryByText(/^Fetched/)).toBeNull();
  });

  it("keeps the last fetch's place before the first fetch, so the bar doesn't shift when it shows (#1006)", () => {
    renderBar({ lastFetchedAt: null });
    const slot = document.querySelector(`.${styles.lastFetch}`);
    expect(slot).not.toBeNull();
    expect(slot).toHaveTextContent("");
  });

  it("shows when the last fetch ran and keeps the label current", () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date("2026-11-08T12:00:00Z"));
      renderBar({ lastFetchedAt: Date.now() - 10_000, autoFetchMinutes: 10 });

      const label = screen.getByText("Fetched just now");
      expect(label).toHaveAttribute("title", expect.stringContaining("Fetches automatically every 10 minutes"));

      act(() => {
        vi.advanceTimersByTime(3 * 60_000);
      });
      expect(screen.getByText("Fetched 3 minutes ago")).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("says automatic fetching is off in the tooltip when it is", () => {
    renderBar({ lastFetchedAt: Date.now() - 2 * 3600_000, autoFetchMinutes: 0 });

    const label = screen.getByText("Fetched 2 hours ago");
    expect(label.getAttribute("title")).not.toContain("automatically");
  });
});

describe("SyncBar leading slot", () => {
  it("renders the leading node", () => {
    renderBar({ leading: <span>lead</span> });
    expect(screen.getByText("lead")).toBeInTheDocument();
  });

  it("disables Pull while a diverged pull waits for an answer (#636)", () => {
    renderBar({ pullPending: true });
    const pull = screen.getByRole("button", { name: "Pull" });
    expect(pull).toHaveAttribute("aria-disabled", "true");
    expect(pull).toHaveAccessibleDescription("Choose how to finish the diverged pull first.");
  });

  it("stashes all, or opens the stash dialog, and follows the stash rule (#637)", () => {
    const stash = { reason: null, onStash: vi.fn(), onStashWithOptions: vi.fn() };
    renderBar({ stash });
    fireEvent.click(screen.getByRole("button", { name: "Stash" }));
    expect(stash.onStash).toHaveBeenCalledOnce();
    fireEvent.click(screen.getByRole("button", { name: "More stash options" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Stash…" }));
    expect(stash.onStashWithOptions).toHaveBeenCalledOnce();
  });

  // #990: the palette's name for it.
  it("names the menu's stash-everything item as the palette does", () => {
    const stash = { reason: null, onStash: vi.fn(), onStashWithOptions: vi.fn() };
    renderBar({ stash });
    fireEvent.click(screen.getByRole("button", { name: "More stash options" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Stash all changes" }));
    expect(stash.onStash).toHaveBeenCalledOnce();
  });

  it("offers Apply patch… in Stash's menu, also when there is nothing to stash (#1006)", () => {
    const onApplyPatch = vi.fn();
    renderBar({
      stash: { reason: "No changes to stash.", onStash: vi.fn(), onStashWithOptions: vi.fn() },
      applyPatch: { reason: null, onApplyPatch },
    });
    expect(screen.getByRole("button", { name: "Stash" })).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(screen.getByRole("button", { name: "More stash options" }));
    expect(screen.getByRole("menuitem", { name: "Stash all changes" })).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(screen.getByRole("menuitem", { name: "Apply patch…" }));
    expect(onApplyPatch).toHaveBeenCalledOnce();
  });

  it("offers Apply patch from clipboard… after Apply patch… in Stash's menu (#1321)", () => {
    const onApplyPatchFromClipboard = vi.fn();
    renderBar({
      stash: { reason: "No changes to stash.", onStash: vi.fn(), onStashWithOptions: vi.fn() },
      applyPatch: { reason: null, onApplyPatch: vi.fn(), onApplyPatchFromClipboard },
    });
    fireEvent.click(screen.getByRole("button", { name: "More stash options" }));
    const labels = screen.getAllByRole("menuitem").map((item) => item.textContent);
    expect(labels.indexOf("Apply patch from clipboard…")).toBe(labels.indexOf("Apply patch…") + 1);
    fireEvent.click(screen.getByRole("menuitem", { name: "Apply patch from clipboard…" }));
    expect(onApplyPatchFromClipboard).toHaveBeenCalledOnce();
  });

  it("disables Stash and its menu with the reason", () => {
    renderBar({ stash: { reason: "A rebase is in progress.", onStash: vi.fn(), onStashWithOptions: vi.fn() } });
    const stash = screen.getByRole("button", { name: "Stash" });
    expect(stash).toHaveAttribute("aria-disabled", "true");
    expect(stash).toHaveAccessibleDescription("A rebase is in progress.");
    expect(screen.getByRole("button", { name: "More stash options" })).toHaveAttribute("aria-disabled", "true");
  });

  describe("the user's keys (#898)", () => {
    afterEach(() => {
      resetAllShortcuts();
      localStorage.clear();
    });

    it("leaves the keys out of a title when the shortcut has none", () => {
      removeShortcutChord("push", { mod: true, shift: true, key: "k" });
      removeShortcutChord("fetch", { shift: true, key: "F5" });
      renderBar({ upstream: { ...upstream, pushBranch: "main" } });
      expect(screen.getByRole("button", { name: "Push" })).toHaveAttribute("title", "Push to origin/main");
      expect(screen.getByRole("button", { name: "Fetch" })).toHaveAttribute("title", "Fetch from origin");
    });
  });
});
