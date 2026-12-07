import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { within } from "@testing-library/react";
import type { SignatureInput } from "../ipc/RepoClient";
import type { MessageHistoryEntry } from "../lib/commitMessageHistory";
import { CommitBox, type CommitDraft } from "./CommitBox";
import boxStyles from "./CommitBox.module.css";
import { chooseCommitMenuItem, commitMenuItems } from "../test/commitMenu";

describe("CommitBox", () => {
  it("Commit button is disabled when disabled=true", () => {
    render(<CommitBox onCommit={vi.fn(async () => true)} disabled={true} />);

    expect(screen.getByText("Commit")).toBeDisabled();
  });

  it("Commit button is disabled with an empty message even when disabled=false", () => {
    render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);

    expect(screen.getByText("Commit")).toBeDisabled();
  });

  it("typing a message and clicking Commit calls onCommit and clears the textarea", async () => {
    const onCommit = vi.fn(async () => true);
    render(<CommitBox onCommit={onCommit} disabled={false} />);

    const textarea = screen.getByPlaceholderText("Commit message");
    fireEvent.change(textarea, { target: { value: "my message" } });
    fireEvent.click(screen.getByText("Commit"));

    expect(onCommit).toHaveBeenCalledWith("my message", []);
    await waitFor(() => expect(textarea).toHaveValue(""));
  });

  // Issue #109: the message used to be cleared before the commit's result was known.
  it("keeps the message when the commit fails and clears it when it succeeds", async () => {
    const onCommit = vi.fn<(message: string) => Promise<boolean>>().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    render(<CommitBox onCommit={onCommit} disabled={false} />);
    const box = screen.getByLabelText("Commit message");
    fireEvent.change(box, { target: { value: "feat: x" } });

    fireEvent.click(screen.getByRole("button", { name: "Commit" }));
    await waitFor(() => expect(onCommit).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByRole("button", { name: "Commit" })).toBeEnabled());
    expect(box).toHaveValue("feat: x");

    fireEvent.click(screen.getByRole("button", { name: "Commit" }));
    await waitFor(() => expect(box).toHaveValue(""));
  });

  it("keeps text typed while the commit was running", async () => {
    let finish: (ok: boolean) => void = () => {};
    const onCommit = vi.fn(() => new Promise<boolean>((resolve) => (finish = resolve)));
    render(<CommitBox onCommit={onCommit} disabled={false} />);
    const box = screen.getByLabelText("Commit message");
    fireEvent.change(box, { target: { value: "first" } });
    fireEvent.click(screen.getByRole("button", { name: "Commit" }));
    expect(screen.getByRole("button", { name: "Commit" })).toBeDisabled();

    fireEvent.change(box, { target: { value: "first, edited" } });
    finish(true);

    await waitFor(() => expect(screen.getByRole("button", { name: "Commit" })).toBeEnabled());
    expect(box).toHaveValue("first, edited");
    expect(onCommit).toHaveBeenCalledTimes(1);
  });

  it("shows Skip hooks only when hooks are installed", () => {
    const onToggleSkip = vi.fn();
    const hooks = { installed: true, skip: false, onToggleSkip, running: null, onCancel: () => {} };
    const { rerender } = render(
      <CommitBox onCommit={async () => true} disabled={false} hooks={hooks} />,
    );
    fireEvent.click(screen.getByLabelText("Skip hooks"));
    expect(onToggleSkip).toHaveBeenCalledWith(true);

    rerender(
      <CommitBox onCommit={async () => true} disabled={false} hooks={{ ...hooks, installed: false }} />,
    );
    expect(screen.queryByLabelText("Skip hooks")).toBeNull();
  });

  it("names pre-merge-commit in the Skip hooks tooltip while a merge is staged", () => {
    const hooks = { installed: true, skip: false, onToggleSkip: () => {}, running: null, onCancel: () => {} };
    const { rerender } = render(
      <CommitBox onCommit={async () => true} disabled={false} hooks={{ ...hooks, merging: true }} />,
    );
    expect(screen.getByText("Skip hooks").closest("label")).toHaveAttribute(
      "title",
      "Skip the pre-merge-commit and commit-msg hooks for the next commit (--no-verify)",
    );

    rerender(<CommitBox onCommit={async () => true} disabled={false} hooks={hooks} />);
    expect(screen.getByText("Skip hooks").closest("label")).toHaveAttribute(
      "title",
      "Skip the pre-commit and commit-msg hooks for the next commit (--no-verify)",
    );
  });

  it("shows the running hook with a cancel button that latches", () => {
    const onCancel = vi.fn();
    render(
      <CommitBox
        onCommit={async () => true}
        disabled={false}
       
        hooks={{
          installed: true,
          skip: false,
          onToggleSkip: () => {},
          running: { operationId: "commit-1", hook: "pre-commit" },
          onCancel,
        }}
      />,
    );
    expect(screen.getByRole("status")).toHaveTextContent("Running pre-commit hook…");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Cancelling…" })).toBeDisabled();
  });

  // #178: a clean merge's post-merge runs on the commit's operation, like post-commit.
  it("shows a running post-merge hook with Cancel", () => {
    const onCancel = vi.fn();
    render(
      <CommitBox
        onCommit={async () => true}
        disabled={false}
       
        hooks={{
          installed: true,
          skip: false,
          onToggleSkip: () => {},
          running: { operationId: "commit-1", hook: "post-merge" },
          onCancel,
        }}
      />,
    );
    expect(screen.getByRole("status")).toHaveTextContent("Running post-merge hook…");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalled();
  });

  it("shows a waiting signing program with the same cancel button", () => {
    const onCancel = vi.fn();
    render(
      <CommitBox
        onCommit={async () => true}
        disabled={false}
       
        hooks={{
          installed: false,
          skip: false,
          onToggleSkip: () => {},
          running: { operationId: "commit-2", hook: "signing" },
          onCancel,
        }}
      />,
    );
    expect(screen.getByRole("status")).toHaveTextContent("Waiting for the signing program…");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalled();
  });

  it("clears the message on a one-shot request only if it still holds the committed text", () => {
    const onClearMessageHandled = vi.fn();
    const { rerender } = render(<CommitBox onCommit={async () => true} disabled={false} />);
    const box = screen.getByLabelText("Commit message");
    fireEvent.change(box, { target: { value: "committed, then edited" } });
    rerender(
      <CommitBox
        onCommit={async () => true}
        disabled={false}
       
        clearMessage="committed"
        onClearMessageHandled={onClearMessageHandled}
      />,
    );
    expect(box).toHaveValue("committed, then edited");
    expect(onClearMessageHandled).toHaveBeenCalledTimes(1);

    fireEvent.change(box, { target: { value: "committed" } });
    rerender(<CommitBox onCommit={async () => true} disabled={false} clearMessage={null} />);
    rerender(
      <CommitBox
        onCommit={async () => true}
        disabled={false}
       
        clearMessage="committed"
        onClearMessageHandled={onClearMessageHandled}
      />,
    );
    expect(box).toHaveValue("");
    expect(onClearMessageHandled).toHaveBeenCalledTimes(2);
  });

  // AUD-2026-09-05-FE-002: the textarea previously relied on `placeholder` alone for its
  // accessible name (jsdom's role-name computation happens to fall back to placeholder, but
  // that's not a reliable substitute for a real label per the ARIA accessible-name spec) — an
  // explicit `aria-label` makes it robust regardless of how a given assistive-tech implementation
  // computes fallback names.
  it("exposes the textarea as a labeled 'Commit message' textbox", () => {
    render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);

    expect(screen.getByRole("textbox", { name: "Commit message" })).toBeInTheDocument();
  });

  it("Cmd/Ctrl+Enter in the textarea commits", () => {
    const onCommit = vi.fn(async () => true);
    render(<CommitBox onCommit={onCommit} disabled={false} />);

    const textarea = screen.getByPlaceholderText("Commit message");
    fireEvent.change(textarea, { target: { value: "my message" } });
    fireEvent.keyDown(textarea, { key: "Enter", metaKey: true });

    expect(onCommit).toHaveBeenCalledWith("my message", []);
  });

  it("Cmd/Ctrl+Enter does nothing when disabled", () => {
    const onCommit = vi.fn(async () => true);
    render(<CommitBox onCommit={onCommit} disabled={true} />);

    const textarea = screen.getByPlaceholderText("Commit message");
    fireEvent.change(textarea, { target: { value: "my message" } });
    fireEvent.keyDown(textarea, { key: "Enter", metaKey: true });

    expect(onCommit).not.toHaveBeenCalled();
  });

  it("pre-fills the message from initialMessage", () => {
    render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} initialMessage="Merge branch 'feature'" />);

    expect(screen.getByDisplayValue("Merge branch 'feature'")).toBeInTheDocument();
  });

  it("does not clobber a user edit if initialMessage is passed again unchanged", () => {
    const { rerender } = render(
      <CommitBox onCommit={vi.fn(async () => true)} disabled={false} initialMessage="Merge branch 'feature'" />,
    );
    fireEvent.change(screen.getByPlaceholderText("Commit message"), {
      target: { value: "edited by user" },
    });

    rerender(
      <CommitBox onCommit={vi.fn(async () => true)} disabled={false} initialMessage="Merge branch 'feature'" />,
    );

    expect(screen.getByDisplayValue("edited by user")).toBeInTheDocument();
  });

  it("clears the message when initialMessage goes from set to unset (merge ends, e.g. abort)", () => {
    const { rerender } = render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
       
        initialMessage="Merge branch 'feature'"
      />,
    );
    expect(screen.getByDisplayValue("Merge branch 'feature'")).toBeInTheDocument();

    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);

    expect(screen.getByPlaceholderText("Commit message")).toHaveValue("");
  });

  it("reseeds with the new merge's message (not the leftover from a previous, aborted merge)", () => {
    const { rerender } = render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
       
        initialMessage="Merge branch 'A'"
      />,
    );
    expect(screen.getByDisplayValue("Merge branch 'A'")).toBeInTheDocument();

    // Merge A aborts.
    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);
    expect(screen.getByPlaceholderText("Commit message")).toHaveValue("");

    // Merge B starts.
    rerender(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
       
        initialMessage="Merge branch 'B'"
      />,
    );

    expect(screen.getByDisplayValue("Merge branch 'B'")).toBeInTheDocument();
    expect(screen.queryByDisplayValue("Merge branch 'A'")).not.toBeInTheDocument();
  });

  it("does not clobber a user's edit made between an abort and the next merge's auto-seed", () => {
    const { rerender } = render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
       
        initialMessage="Merge branch 'A'"
      />,
    );

    // Merge A aborts.
    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);
    // User types something of their own before merge B starts.
    fireEvent.change(screen.getByPlaceholderText("Commit message"), {
      target: { value: "my own draft message" },
    });

    // Merge B starts.
    rerender(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
       
        initialMessage="Merge branch 'B'"
      />,
    );

    expect(screen.getByDisplayValue("my own draft message")).toBeInTheDocument();
  });

  it("re-seeds the message when merging the same branch twice in a row (commit clears lastSeeded too)", () => {
    const { rerender } = render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
       
        initialMessage="Merge branch 'feature'"
      />,
    );
    expect(screen.getByDisplayValue("Merge branch 'feature'")).toBeInTheDocument();

    // Commit the first merge. This clears both `message` and `lastSeeded` internally.
    fireEvent.click(screen.getByText("Commit"));

    // Merge ends (mergeMessage goes back to null after the commit).
    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);

    // The SAME branch is merged again, producing the identical merge message. Without also
    // clearing `lastSeeded` on commit, `message` ("") would no longer equal the stale
    // `lastSeeded` ("Merge branch 'feature'"), so the seed effect would refuse to re-seed and
    // the box would stay empty.
    rerender(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
       
        initialMessage="Merge branch 'feature'"
      />,
    );

    expect(screen.getByDisplayValue("Merge branch 'feature'")).toBeInTheDocument();
  });

  it("starts from initialDraft and reports every change through onDraftChange", async () => {
    const onDraftChange = vi.fn();
    render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
       
        initialDraft={{ message: "restored", lastSeeded: "" }}
        onDraftChange={onDraftChange}
      />,
    );

    const textarea = screen.getByRole("textbox", { name: "Commit message" });
    expect(textarea).toHaveValue("restored");

    fireEvent.change(textarea, { target: { value: "restored, then edited" } });
    expect(onDraftChange).toHaveBeenLastCalledWith({
      message: "restored, then edited",
      lastSeeded: "",
      stashed: null,
      coAuthors: [],
      stashedCoAuthors: null,
      amendAuthor: null,
    });

    fireEvent.click(screen.getByText("Commit"));
    await waitFor(() =>
      expect(onDraftChange).toHaveBeenLastCalledWith({
        message: "",
        lastSeeded: "",
        stashed: null,
        coAuthors: [],
        stashedCoAuthors: null,
        amendAuthor: null,
      }),
    );
  });

  it("still clears a restored merge pre-fill when the merge ends", () => {
    const seeded = "Merge branch 'feature'";
    const { rerender } = render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
       
        initialMessage={seeded}
        initialDraft={{ message: seeded, lastSeeded: seeded }}
      />,
    );
    expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveValue(seeded);

    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} initialDraft={{ message: seeded, lastSeeded: seeded }} />);

    expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveValue("");
  });

  it("shows why Commit is disabled and ties it to the button", () => {
    render(<CommitBox onCommit={vi.fn(async () => true)} disabled disabledReason="Stage changes to commit" />);
    expect(screen.getByRole("button", { name: "Commit" })).toHaveAccessibleDescription("Stage changes to commit");
  });

  // #1135: every mounted tab has a commit box; each button reads its own box's reason.
  it("ties each box's Commit button to its own reason when two boxes are mounted", () => {
    render(
      <>
        <div data-testid="first">
          <CommitBox onCommit={vi.fn(async () => true)} disabled disabledReason="Nothing to commit." />
        </div>
        <div data-testid="second">
          <CommitBox onCommit={vi.fn(async () => true)} disabled disabledReason="Stage changes to commit." />
        </div>
        <div data-testid="third">
          <CommitBox onCommit={vi.fn(async () => true)} disabled={false} />
        </div>
      </>,
    );
    const commitIn = (id: string) => within(screen.getByTestId(id)).getByRole("button", { name: "Commit" });
    expect(commitIn("first")).toHaveAccessibleDescription("Nothing to commit.");
    expect(commitIn("second")).toHaveAccessibleDescription("Stage changes to commit.");
    expect(commitIn("third")).toHaveAccessibleDescription("Write a commit message to commit.");
  });
});

describe("amend", () => {
  function renderBox(
    overrides: Partial<NonNullable<Parameters<typeof CommitBox>[0]["amend"]>> = {},
    draft?: string,
  ) {
    const amend = {
      available: true,
      on: false,
      headMessage: "previous message",
      pushed: false,
      onToggle: vi.fn(),
      onAmend: vi.fn(async () => true),
      ...overrides,
    };
    const onCommit = vi.fn(async () => true);
    const utils = render(
      <CommitBox
        onCommit={onCommit}
        disabled={true}
        disabledReason="Stage changes to commit"
       
        initialDraft={draft === undefined ? undefined : { message: draft, lastSeeded: "" }}
        amend={amend}
      />,
    );
    return { ...utils, amend, onCommit };
  }

  it("shows the toggle and calls onToggle", () => {
    const { amend } = renderBox();
    chooseCommitMenuItem("Amend last commit");
    expect(amend.onToggle).toHaveBeenCalledWith(true);
  });

  it("prefills HEAD's message, relabels the button and allows an empty index", () => {
    const { amend } = renderBox({ on: true });
    expect(screen.getByLabelText("Commit message")).toHaveValue("previous message");
    const button = screen.getByRole("button", { name: "Amend" });
    expect(button).toBeEnabled();
    fireEvent.click(button);
    expect(amend.onAmend).toHaveBeenCalledWith("previous message", { author: null, trailers: [] });
  });

  it("restores the typed draft exactly when toggled off", () => {
    const props = { onCommit: vi.fn(), disabled: true };
    const amend = {
      available: true,
      headMessage: "previous message",
      pushed: false,
      onToggle: vi.fn(),
      onAmend: vi.fn(async () => true),
    };
    const { rerender } = render(<CommitBox {...props} amend={{ ...amend, on: false }} />);
    fireEvent.change(screen.getByLabelText("Commit message"), {
      target: { value: "half-typed\nwork" },
    });
    rerender(<CommitBox {...props} amend={{ ...amend, on: true }} />);
    expect(screen.getByLabelText("Commit message")).toHaveValue("previous message");
    rerender(<CommitBox {...props} amend={{ ...amend, on: false }} />);
    expect(screen.getByLabelText("Commit message")).toHaveValue("half-typed\nwork");
  });

  it("warns when HEAD is already pushed", () => {
    renderBox({ on: true, pushed: true });
    expect(screen.getByText("Already pushed — you'll need to force push.")).toBeInTheDocument();
  });

  it("focuses the message field once the amend prefill is in, then reports it handled", () => {
    const onFocusMessageHandled = vi.fn();
    const props = { onCommit: vi.fn(), disabled: true, focusMessage: true, onFocusMessageHandled };
    const amend = { available: true, on: true, pushed: false, onToggle: vi.fn(), onAmend: vi.fn() };
    const { rerender } = render(<CommitBox {...props} amend={{ ...amend, headMessage: null }} />);
    expect(screen.getByLabelText("Commit message")).not.toHaveFocus();
    expect(onFocusMessageHandled).not.toHaveBeenCalled();
    rerender(<CommitBox {...props} amend={{ ...amend, headMessage: "previous message" }} />);
    expect(screen.getByLabelText("Commit message")).toHaveValue("previous message");
    expect(screen.getByLabelText("Commit message")).toHaveFocus();
    expect(onFocusMessageHandled).toHaveBeenCalledTimes(1);
  });

  it("hides the toggle when amend is unavailable", () => {
    renderBox({ available: false });
    expect(commitMenuItems()).not.toContain("Amend last commit");
  });
});

describe("amend draft safety", () => {
  const base = { onCommit: vi.fn(async () => true), disabled: true };
  const amend = {
    available: true,
    headMessage: "previous message",
    pushed: false,
    onToggle: vi.fn(),
    onAmend: vi.fn(async () => true),
  };

  it("amends once per submit and disables Amend while it runs", async () => {
    let finish: (ok: boolean) => void = () => {};
    const onAmend = vi.fn(() => new Promise<boolean>((resolve) => (finish = resolve)));
    render(<CommitBox {...base} amend={{ ...amend, on: true, onAmend }} />);
    const box = await screen.findByDisplayValue("previous message");

    fireEvent.keyDown(box, { key: "Enter", ctrlKey: true });
    fireEvent.keyDown(box, { key: "Enter", ctrlKey: true });
    expect(onAmend).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "Amend" })).toBeDisabled();

    finish(false);
    await waitFor(() => expect(screen.getByRole("button", { name: "Amend" })).toBeEnabled());
  });

  it("survives a remount while amending and still restores the original draft", () => {
    let saved: CommitDraft | undefined;
    const onDraftChange = (draft: CommitDraft) => {
      saved = draft;
    };
    const first = render(
      <CommitBox {...base} amend={{ ...amend, on: false }} onDraftChange={onDraftChange} />,
    );
    fireEvent.change(screen.getByLabelText("Commit message"), { target: { value: "my draft" } });
    first.rerender(<CommitBox {...base} amend={{ ...amend, on: true }} onDraftChange={onDraftChange} />);
    fireEvent.change(screen.getByLabelText("Commit message"), { target: { value: "edited amend" } });
    first.unmount();

    const second = render(
      <CommitBox
        {...base}
        amend={{ ...amend, on: true }}
        initialDraft={saved}
        onDraftChange={onDraftChange}
      />,
    );
    expect(screen.getByLabelText("Commit message")).toHaveValue("edited amend");
    second.rerender(<CommitBox {...base} amend={{ ...amend, on: false }} initialDraft={saved} />);
    expect(screen.getByLabelText("Commit message")).toHaveValue("my draft");
  });

  it("keeps the typed amend message on submit and restores the draft once amend ends", () => {
    const onAmend = vi.fn(async () => true);
    const { rerender } = render(<CommitBox {...base} amend={{ ...amend, on: false, onAmend }} />);
    fireEvent.change(screen.getByLabelText("Commit message"), { target: { value: "my draft" } });
    rerender(<CommitBox {...base} amend={{ ...amend, on: true, onAmend }} />);
    fireEvent.change(screen.getByLabelText("Commit message"), { target: { value: "new text" } });
    fireEvent.click(screen.getByRole("button", { name: "Amend" }));
    expect(onAmend).toHaveBeenCalledWith("new text", { author: null, trailers: [] });
    // Failure: amend still on, typed text kept.
    expect(screen.getByLabelText("Commit message")).toHaveValue("new text");
    // Success: amend mode turns off, original draft returns.
    rerender(<CommitBox {...base} amend={{ ...amend, on: false, onAmend }} />);
    expect(screen.getByLabelText("Commit message")).toHaveValue("my draft");
  });

  it("ignores amend mode while unavailable", () => {
    render(<CommitBox {...base} amend={{ ...amend, available: false, on: true }} />);
    expect(screen.getByRole("button", { name: "Commit" })).toBeInTheDocument();
    expect(screen.getByLabelText("Commit message")).toHaveValue("");
  });
});

describe("CommitBox message aids", () => {
  describe("summary counter and ruler", () => {
    it("counts summary characters and warns past the soft limit without blocking", async () => {
      const onCommit = vi.fn(async () => true);
      render(
        <CommitBox
          onCommit={onCommit}
          disabled={false}
         
          messageSettings={{ summaryLimit: 10, bodyRulers: [72], showRuler: true, spellCheck: true }}
        />,
      );
      const box = screen.getByRole("textbox", { name: "Commit message" });
      fireEvent.focus(box);
      const counter = screen.getByLabelText("Summary length");
      expect(counter).toHaveTextContent("Summary 0/10");
      fireEvent.change(box, { target: { value: "0123456789\nbody that is long enough to pass any limit" } });
      expect(counter).toHaveTextContent("Summary 10/10");
      expect(counter).not.toHaveAttribute("data-over");
      expect(counter).not.toHaveAttribute("title");
      fireEvent.change(box, { target: { value: "0123456789é\n" } });
      expect(counter).toHaveTextContent("Summary 11/10");
      expect(counter).toHaveAttribute("data-over", "true");
      expect(counter).toHaveAttribute("title", "Many tools cut summaries longer than 10 characters.");
      fireEvent.click(screen.getByRole("button", { name: "Commit" }));
      expect(onCommit).toHaveBeenCalled();
      await waitFor(() => expect(box).toHaveValue(""));
    });

    it("counts code points, not UTF-16 units, of the first line only", () => {
      render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);
      const box = screen.getByRole("textbox", { name: "Commit message" });
      fireEvent.change(box, { target: { value: "🎉 ok" } });
      expect(screen.getByLabelText("Summary length")).toHaveTextContent("Summary 4/50");
      fireEvent.change(box, { target: { value: "ab\r\nsecond line" } });
      expect(screen.getByLabelText("Summary length")).toHaveTextContent("Summary 2/50");
    });

    it("draws the ruler at the configured column in a monospace field, or not at all", () => {
      const { rerender } = render(
        <CommitBox
          onCommit={vi.fn(async () => true)}
          disabled={false}
         
          messageSettings={{ summaryLimit: 50, bodyRulers: [80], showRuler: true, spellCheck: true }}
        />,
      );
      const box = screen.getByRole("textbox", { name: "Commit message" });
      expect(box).toHaveAttribute("data-ruler", "true");
      expect(box).toHaveAttribute("data-ruler-columns", "80");
      rerender(
        <CommitBox
          onCommit={vi.fn(async () => true)}
          disabled={false}
         
          messageSettings={{ summaryLimit: 50, bodyRulers: [80], showRuler: false, spellCheck: true }}
        />,
      );
      expect(box).not.toHaveAttribute("data-ruler");
      expect(box).not.toHaveAttribute("data-ruler-columns");
    });
  });

  // #1259: each column its own line.
  it("draws one ruler line per configured column", () => {
    render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
        messageSettings={{ summaryLimit: 50, bodyRulers: [50, 72], showRuler: true, spellCheck: true }}
      />,
    );
    const box = screen.getByRole("textbox", { name: "Commit message" });
    expect(box).toHaveAttribute("data-ruler", "true");
    expect(box).toHaveAttribute("data-ruler-columns", "50 72");
    expect(box.style.getPropertyValue("--ruler-lines").split("linear-gradient(")).toHaveLength(3);
    expect(box.style.getPropertyValue("--ruler-positions")).toBe(
      "calc(var(--space-2) + 50ch) 0, calc(var(--space-2) + 72ch) 0",
    );
  });

  it("draws no ruler line without a column", () => {
    render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
        messageSettings={{ summaryLimit: 50, bodyRulers: [], showRuler: true, spellCheck: true }}
      />,
    );
    const box = screen.getByRole("textbox", { name: "Commit message" });
    expect(box).not.toHaveAttribute("data-ruler");
    expect(box).not.toHaveAttribute("data-ruler-columns");
  });

  // #1259: the webview's spell checker, on unless Preferences turns it off.
  it("asks the webview to check spelling unless turned off", () => {
    const { rerender } = render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);
    const box = screen.getByRole("textbox", { name: "Commit message" });
    expect(box).toHaveAttribute("spellcheck", "true");
    rerender(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
        messageSettings={{ summaryLimit: 50, bodyRulers: [72], showRuler: true, spellCheck: false }}
      />,
    );
    expect(box).toHaveAttribute("spellcheck", "false");
  });

  describe("co-authors", () => {
    const recent = async (): Promise<SignatureInput[]> => [
      { name: "Ada", email: "ada@x.org" },
      { name: "Bob", email: "bob@x.org" },
    ];

    it("adds co-authors from recent authors and commits them as trailers", async () => {
      const onCommit = vi.fn(async () => true);
      render(<CommitBox onCommit={onCommit} disabled={false} loadRecentAuthors={recent} />);
      fireEvent.change(screen.getByRole("textbox", { name: "Commit message" }), { target: { value: "Fix" } });
      chooseCommitMenuItem("Add co-author…");
      const list = await screen.findByRole("listbox", { name: "Recent authors" });
      await within(list).findByRole("option", { name: "Ada <ada@x.org>" });
      fireEvent.change(screen.getByRole("combobox", { name: "Filter authors" }), { target: { value: "bo" } });
      expect(within(list).queryByRole("option", { name: /Ada/ })).toBeNull();
      fireEvent.click(within(list).getByRole("option", { name: "Bob <bob@x.org>" }));
      expect(screen.queryByRole("listbox", { name: "Recent authors" })).toBeNull();
      const chips = screen.getByRole("list", { name: "Co-authors" });
      expect(within(chips).getByText("Bob <bob@x.org>")).toBeInTheDocument();

      fireEvent.click(screen.getByRole("button", { name: "Commit" }));
      expect(onCommit).toHaveBeenCalledWith("Fix", [{ key: "Co-authored-by", value: "Bob <bob@x.org>" }]);
      await waitFor(() => expect(screen.queryByRole("list", { name: "Co-authors" })).toBeNull());
    });

    it("keeps the chips when the commit fails", async () => {
      const onCommit = vi.fn(async () => false);
      render(
        <CommitBox
          onCommit={onCommit}
          disabled={false}
         
          loadRecentAuthors={recent}
          initialDraft={{ message: "x", lastSeeded: "", coAuthors: [{ name: "Ada", email: "ada@x.org" }] }}
        />,
      );
      fireEvent.click(screen.getByRole("button", { name: "Commit" }));
      await waitFor(() => expect(screen.getByRole("button", { name: "Commit" })).toBeEnabled());
      expect(screen.getByText("Ada <ada@x.org>")).toBeInTheDocument();
    });

    it("picks with the keyboard, skips chosen authors and adds a typed Name <email>", async () => {
      const onDraftChange = vi.fn();
      render(
        <CommitBox
          onCommit={vi.fn(async () => true)}
          disabled={false}
         
          loadRecentAuthors={recent}
          onDraftChange={onDraftChange}
          initialDraft={{ message: "", lastSeeded: "", coAuthors: [{ name: "Ada", email: "ADA@x.org" }] }}
        />,
      );
      chooseCommitMenuItem("Add co-author…");
      const list = await screen.findByRole("listbox", { name: "Recent authors" });
      await within(list).findByRole("option", { name: "Bob <bob@x.org>" });
      expect(within(list).queryByRole("option", { name: /Ada/ })).toBeNull();
      const filter = screen.getByRole("combobox", { name: "Filter authors" });
      fireEvent.keyDown(filter, { key: "Enter" });
      expect(screen.getByText("Bob <bob@x.org>")).toBeInTheDocument();

      chooseCommitMenuItem("Add co-author…");
      const filter2 = await screen.findByRole("combobox", { name: "Filter authors" });
      fireEvent.change(filter2, { target: { value: "Cy Young <cy@x.org>" } });
      fireEvent.keyDown(filter2, { key: "Enter" });
      expect(screen.getByText("Cy Young <cy@x.org>")).toBeInTheDocument();
      expect(onDraftChange).toHaveBeenLastCalledWith(
        expect.objectContaining({
          coAuthors: [
            { name: "Ada", email: "ADA@x.org" },
            { name: "Bob", email: "bob@x.org" },
            { name: "Cy Young", email: "cy@x.org" },
          ],
        }),
      );

      chooseCommitMenuItem("Add co-author…");
      fireEvent.keyDown(await screen.findByRole("combobox", { name: "Filter authors" }), { key: "Escape" });
      expect(screen.queryByRole("listbox")).toBeNull();
      expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveFocus();
    });

    it("says when recent authors can't be loaded", async () => {
      render(
        <CommitBox
          onCommit={vi.fn(async () => true)}
          disabled={false}
         
          loadRecentAuthors={async () => {
            throw new Error("boom");
          }}
        />,
      );
      chooseCommitMenuItem("Add co-author…");
      expect(await screen.findByText("Couldn't load recent authors.")).toBeInTheDocument();
    });

    it("removes a co-author chip", () => {
      render(
        <CommitBox
          onCommit={vi.fn(async () => true)}
          disabled={false}
         
          initialDraft={{ message: "x", lastSeeded: "", coAuthors: [{ name: "Ada", email: "ada@x.org" }] }}
          loadRecentAuthors={async () => []}
        />,
      );
      fireEvent.click(screen.getByRole("button", { name: "Remove co-author Ada" }));
      expect(screen.queryByText("Ada <ada@x.org>")).toBeNull();
    });

    it("hides co-authors and sends no trailers while a merge message is seeded", async () => {
      const onCommit = vi.fn(async () => true);
      render(
        <CommitBox
          onCommit={onCommit}
          disabled={false}
         
          initialMessage="Merge branch 'x'"
          initialDraft={{ message: "", lastSeeded: "", coAuthors: [{ name: "Ada", email: "ada@x.org" }] }}
          loadRecentAuthors={async () => []}
        />,
      );
      expect(commitMenuItems()).not.toContain("Add co-author…");
      expect(screen.queryByText("Ada <ada@x.org>")).toBeNull();
      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("Merge branch 'x'"));
      fireEvent.click(screen.getByRole("button", { name: "Commit" }));
      expect(onCommit).toHaveBeenCalledWith("Merge branch 'x'", []);
    });

    // #142 (owner decision): a squash message is git's too, but the user may still add co-authors.
    it("shows co-authors for a seeded squash message and commits them as trailers (#142)", async () => {
      const onCommit = vi.fn(async () => true);
      render(
        <CommitBox
          onCommit={onCommit}
          disabled={false}
         
          initialMessage="Squashed commit"
          initialMessageIsSquash
         
          initialDraft={{ message: "", lastSeeded: "", coAuthors: [{ name: "Ada", email: "ada@x.org" }] }}
          loadRecentAuthors={async () => []}
        />,
      );
      expect(commitMenuItems()).toContain("Add co-author…");
      expect(within(screen.getByRole("list", { name: "Co-authors" })).getByText("Ada <ada@x.org>")).toBeInTheDocument();
      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("Squashed commit"));
      fireEvent.click(screen.getByRole("button", { name: "Commit" }));
      expect(onCommit).toHaveBeenCalledWith("Squashed commit", [{ key: "Co-authored-by", value: "Ada <ada@x.org>" }]);
    });

    it("clears the chips with the message on a clear request after a retried commit", () => {
      const props = {
        onCommit: async () => true,
        disabled: false,
        loadRecentAuthors: async () => [],
        initialDraft: { message: "Fix", lastSeeded: "", coAuthors: [{ name: "Ada", email: "ada@x.org" }] },
      };
      const { rerender } = render(<CommitBox {...props} />);
      rerender(<CommitBox {...props} clearMessage="Fix" onClearMessageHandled={() => {}} />);
      expect(screen.getByLabelText("Commit message")).toHaveValue("");
      expect(screen.queryByText("Ada <ada@x.org>")).toBeNull();
    });
  });

  describe("amend author and co-authors", () => {
    function amendBox(
      onAmend = vi.fn(async () => true),
      headAuthor: SignatureInput | null = { name: "Me", email: "me@x.org" },
      extra: Partial<React.ComponentProps<typeof CommitBox>> = {},
    ) {
      const amend = { available: true, on: true, headMessage: "Old", pushed: false, onToggle: vi.fn(), onAmend, headAuthor };
      const utils = render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} amend={amend} {...extra} />);
      return { onAmend, amend, ...utils };
    }

    it("amends with the author unchanged as null, and with an edited author parsed", async () => {
      const { onAmend } = amendBox();
      const author = await screen.findByRole("textbox", { name: "Author" });
      expect(author).toHaveValue("Me <me@x.org>");
      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("Old"));
      fireEvent.click(screen.getByRole("button", { name: "Amend" }));
      expect(onAmend).toHaveBeenLastCalledWith("Old", { author: null, trailers: [] });
      await waitFor(() => expect(screen.getByRole("button", { name: "Amend" })).toBeEnabled());
      fireEvent.change(author, { target: { value: "Ada Lovelace <ada@x.org>" } });
      fireEvent.click(screen.getByRole("button", { name: "Amend" }));
      expect(onAmend).toHaveBeenLastCalledWith("Old", { author: { name: "Ada Lovelace", email: "ada@x.org" }, trailers: [] });
    });

    it("blocks amend on an unparseable author", async () => {
      const { onAmend } = amendBox();
      fireEvent.change(await screen.findByRole("textbox", { name: "Author" }), { target: { value: "Ada" } });
      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("Old"));
      fireEvent.click(screen.getByRole("button", { name: "Amend" }));
      expect(screen.getByText("Use the form Name <email>.")).toBeInTheDocument();
      expect(screen.getByRole("textbox", { name: "Author" })).toHaveAttribute("aria-invalid", "true");
      expect(onAmend).not.toHaveBeenCalled();
    });

    it("leaves the author empty with a placeholder when HEAD's author is unknown", async () => {
      const { onAmend } = amendBox(vi.fn(async () => true), null);
      const author = await screen.findByRole("textbox", { name: "Author" });
      expect(author).toHaveValue("");
      expect(author).toHaveAttribute("placeholder", "Keep original author");
      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("Old"));
      fireEvent.click(screen.getByRole("button", { name: "Amend" }));
      expect(onAmend).toHaveBeenLastCalledWith("Old", { author: null, trailers: [] });
    });

    it("starts amend without the commit's chips, sends its own, and gives the chips back after", async () => {
      const onAmend = vi.fn(async () => true);
      const base = {
        onCommit: vi.fn(async () => true),
        disabled: false,
        loadRecentAuthors: async () => [{ name: "Bob", email: "bob@x.org" }],
        initialDraft: { message: "draft", lastSeeded: "", coAuthors: [{ name: "Ada", email: "ada@x.org" }] },
      };
      const amend = { available: true, on: false, headMessage: "Old", pushed: false, onToggle: vi.fn(), onAmend, headAuthor: null };
      const { rerender } = render(<CommitBox {...base} amend={amend} />);
      expect(screen.getByText("Ada <ada@x.org>")).toBeInTheDocument();
      rerender(<CommitBox {...base} amend={{ ...amend, on: true }} />);
      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("Old"));
      expect(screen.queryByText("Ada <ada@x.org>")).toBeNull();
      chooseCommitMenuItem("Add co-author…");
      fireEvent.click(await screen.findByRole("option", { name: "Bob <bob@x.org>" }));
      fireEvent.click(screen.getByRole("button", { name: "Amend" }));
      expect(onAmend).toHaveBeenLastCalledWith("Old", {
        author: null,
        trailers: [{ key: "Co-authored-by", value: "Bob <bob@x.org>" }],
      });
      rerender(<CommitBox {...base} amend={{ ...amend, on: false }} />);
      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("draft"));
      expect(screen.getByText("Ada <ada@x.org>")).toBeInTheDocument();
      expect(screen.queryByText("Bob <bob@x.org>")).toBeNull();
      expect(screen.queryByRole("textbox", { name: "Author" })).toBeNull();
    });
  });

  describe("recent messages (#443)", () => {
    const entries = (): MessageHistoryEntry[] => [
      { summary: "Fix the parser", source: "recorded", load: () => Promise.resolve("Fix the parser\n\nBody text") },
      {
        summary: "Add tests",
        source: "branch",
        shortId: "abc1234",
        load: () => Promise.resolve("Add tests\n\nFull body"),
      },
    ];

    it("is hidden without a history source", () => {
      render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);
      expect(screen.queryByRole("button", { name: "Recent messages" })).toBeNull();
    });

    it("lists the entries as a menu and fills the box with the picked full message", async () => {
      const load = vi.fn(entries);
      render(
        <CommitBox onCommit={vi.fn(async () => true)} disabled={false} loadMessageHistory={load} />,
      );
      fireEvent.focus(screen.getByLabelText("Commit message"));
      const button = screen.getByRole("button", { name: "Recent messages" });
      expect(button).toHaveAttribute("aria-haspopup", "menu");
      expect(button).toHaveAttribute("aria-expanded", "false");
      fireEvent.click(button);
      expect(button).toHaveAttribute("aria-expanded", "true");
      expect(load).toHaveBeenCalledTimes(1);
      const menu = screen.getByRole("menu");
      const items = within(menu).getAllByRole("menuitem");
      expect(items.map((item) => item.textContent)).toEqual(["Fix the parser", "Add tests"]);
      expect(items[0]).toHaveFocus();
      expect(items[1]).toHaveAttribute("title", "Commit abc1234 on this branch");

      // Keyboard: ArrowDown then Enter picks the branch commit's full message.
      fireEvent.keyDown(menu, { key: "ArrowDown" });
      expect(items[1]).toHaveFocus();
      fireEvent.keyDown(menu, { key: "Enter" });
      expect(screen.queryByRole("menu")).toBeNull();
      const box = screen.getByLabelText("Commit message");
      await waitFor(() => expect(box).toHaveValue("Add tests\n\nFull body"));
      expect(box).toHaveFocus();
    });

    it("says when there is nothing to recall", () => {
      render(
        <CommitBox
          onCommit={vi.fn(async () => true)}
          disabled={false}
         
          loadMessageHistory={() => []}
        />,
      );
      fireEvent.focus(screen.getByLabelText("Commit message"));
      fireEvent.click(screen.getByRole("button", { name: "Recent messages" }));
      expect(screen.getByRole("menuitem", { name: "No earlier messages" })).toHaveAttribute("aria-disabled", "true");
    });

    it("undoes the replacement with Ctrl/Cmd+Z or Restore message, until the field is edited", async () => {
      render(
        <CommitBox onCommit={vi.fn(async () => true)} disabled={false} loadMessageHistory={entries} />,
      );
      const box = screen.getByLabelText("Commit message");
      fireEvent.change(box, { target: { value: "half-typed" } });
      expect(screen.queryByRole("button", { name: "Restore message" })).toBeNull();

      fireEvent.click(screen.getByRole("button", { name: "Recent messages" }));
      fireEvent.click(screen.getByRole("menuitem", { name: "Fix the parser" }));
      await waitFor(() => expect(box).toHaveValue("Fix the parser\n\nBody text"));
      fireEvent.keyDown(box, { key: "z", ctrlKey: true });
      expect(box).toHaveValue("half-typed");
      expect(screen.queryByRole("button", { name: "Restore message" })).toBeNull();

      fireEvent.click(screen.getByRole("button", { name: "Recent messages" }));
      fireEvent.click(screen.getByRole("menuitem", { name: "Fix the parser" }));
      await waitFor(() => expect(box).toHaveValue("Fix the parser\n\nBody text"));
      fireEvent.click(screen.getByRole("button", { name: "Restore message" }));
      expect(box).toHaveValue("half-typed");
      expect(box).toHaveFocus();

      // An edit after a pick ends the undo offer; Ctrl+Z is then the field's own again.
      fireEvent.click(screen.getByRole("button", { name: "Recent messages" }));
      fireEvent.click(screen.getByRole("menuitem", { name: "Fix the parser" }));
      await waitFor(() => expect(box).toHaveValue("Fix the parser\n\nBody text"));
      fireEvent.change(box, { target: { value: "Fix the parser\n\nBody text!" } });
      expect(screen.queryByRole("button", { name: "Restore message" })).toBeNull();
      const event = new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true, cancelable: true });
      box.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(false);
      expect(box).toHaveValue("Fix the parser\n\nBody text!");
    });

    it("falls back to the summary when a branch commit's message can't be loaded", async () => {
      render(
        <CommitBox
          onCommit={vi.fn(async () => true)}
          disabled={false}
         
          loadMessageHistory={() => [
            { summary: "Gone", source: "branch", shortId: "deadbee", load: () => Promise.reject(new Error("x")) },
          ]}
        />,
      );
      fireEvent.focus(screen.getByLabelText("Commit message"));
      fireEvent.click(screen.getByRole("button", { name: "Recent messages" }));
      fireEvent.click(screen.getByRole("menuitem", { name: "Gone" }));
      await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue("Gone"));
    });

    it("Escape closes the menu and returns focus to its button", () => {
      render(
        <CommitBox onCommit={vi.fn(async () => true)} disabled={false} loadMessageHistory={entries} />,
      );
      fireEvent.focus(screen.getByLabelText("Commit message"));
      const button = screen.getByRole("button", { name: "Recent messages" });
      button.focus();
      fireEvent.click(button);
      fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
      expect(screen.queryByRole("menu")).toBeNull();
      expect(button).toHaveFocus();
    });
  });
});

describe("CommitBox target and Commit and push (#651)", () => {
  const amend = {
    available: true,
    on: false,
    headMessage: null,
    pushed: false,
    onToggle: vi.fn(),
    onAmend: vi.fn(async () => true),
  };
  function renderTarget(props: Partial<React.ComponentProps<typeof CommitBox>> = {}) {
    const onCommit = vi.fn(async () => true);
    const onCommitAndPush = vi.fn(async () => true);
    const utils = render(
      <CommitBox
        onCommit={onCommit}
        disabled={false}
       
        stagedCount={3}
        branchName="main"
        commitAndPush={{ onCommitAndPush, disabledReason: null }}
        {...props}
      />,
    );
    const type = (text: string) => fireEvent.change(screen.getByLabelText("Commit message"), { target: { value: text } });
    return { ...utils, onCommit, onCommitAndPush, type };
  }

  it("names the staged file count and the branch on the button", () => {
    renderTarget();
    expect(screen.getByRole("button", { name: "Commit 3 files to main" })).toBeInTheDocument();
  });

  it("says one file, and leaves out the branch on a detached HEAD", () => {
    const { rerender } = renderTarget({ stagedCount: 1 });
    expect(screen.getByRole("button", { name: "Commit 1 file to main" })).toBeInTheDocument();
    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} stagedCount={2} branchName={null} />);
    expect(screen.getByRole("button", { name: "Commit 2 files" })).toBeInTheDocument();
  });

  it("names only the branch when nothing is staged (a merge's commit)", () => {
    renderTarget({ stagedCount: 0 });
    expect(screen.getByRole("button", { name: "Commit to main" })).toBeInTheDocument();
  });

  it("marks the commit button for the end-to-end tests", () => {
    renderTarget();
    expect(screen.getByRole("button", { name: "Commit 3 files to main" })).toHaveAttribute("data-action", "commit");
  });

  it("says why Commit is disabled while the message is empty", () => {
    const { type } = renderTarget();
    const button = screen.getByRole("button", { name: "Commit 3 files to main" });
    expect(button).toBeDisabled();
    expect(button).toHaveAccessibleDescription("Write a commit message to commit.");

    type("feat: x");
    expect(button).toBeEnabled();
    expect(screen.queryByText("Write a commit message to commit.")).toBeNull();
  });

  it("shows the disabled reason rather than the empty-message hint", () => {
    renderTarget({ disabled: true, disabledReason: "Stage changes to commit" });
    expect(screen.getByText("Stage changes to commit")).toBeInTheDocument();
    expect(screen.queryByText("Write a commit message to commit.")).toBeNull();
  });

  it("commits and pushes from the button's menu, and clears the message once landed", async () => {
    const { type, onCommit, onCommitAndPush } = renderTarget();
    type("feat: x");
    fireEvent.click(screen.getByRole("button", { name: "More commit options" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Commit and push" }));

    expect(onCommitAndPush).toHaveBeenCalledWith("feat: x", []);
    expect(onCommit).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue(""));
  });

  it("keeps the message when Commit and push doesn't land the commit", async () => {
    const onCommitAndPush = vi.fn(async () => false);
    const { type } = renderTarget({ commitAndPush: { onCommitAndPush, disabledReason: null } });
    type("feat: x");
    fireEvent.click(screen.getByRole("button", { name: "More commit options" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Commit and push" }));

    await waitFor(() => expect(onCommitAndPush).toHaveBeenCalled());
    await waitFor(() => expect(screen.getByRole("button", { name: "Commit 3 files to main" })).toBeEnabled());
    expect(screen.getByLabelText("Commit message")).toHaveValue("feat: x");
  });

  it("disables Commit and push with its reason", () => {
    const onCommitAndPush = vi.fn(async () => true);
    const { type } = renderTarget({ commitAndPush: { onCommitAndPush, disabledReason: "No remote configured." } });
    type("feat: x");
    fireEvent.click(screen.getByRole("button", { name: "More commit options" }));
    const item = screen.getByRole("menuitem", { name: "Commit and push" });
    expect(item).toHaveAttribute("aria-disabled", "true");
    expect(item).toHaveAttribute("title", "No remote configured.");
  });

  it("turns amend mode on from the menu", () => {
    const onToggle = vi.fn();
    const { type } = renderTarget({ amend: { ...amend, onToggle } });
    type("feat: x");
    fireEvent.click(screen.getByRole("button", { name: "More commit options" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Amend last commit" }));
    expect(onToggle).toHaveBeenCalledWith(true);
  });

  it("has no menu while amending: the button amends", () => {
    renderTarget({ amend: { ...amend, on: true, headMessage: "previous" } });
    expect(screen.getByRole("button", { name: "Amend" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "More commit options" })).toBeNull();
  });
});

describe("compact commit box (#1003, #1005)", () => {
  const recent = async (): Promise<SignatureInput[]> => [{ name: "Ada", email: "ada@x.org" }];
  const amendProps = (overrides: Partial<NonNullable<React.ComponentProps<typeof CommitBox>["amend"]>> = {}) => ({
    available: true,
    on: false,
    headMessage: "previous message",
    pushed: false,
    onToggle: vi.fn(),
    onAmend: vi.fn(async () => true),
    ...overrides,
  });
  function renderBox(props: Partial<React.ComponentProps<typeof CommitBox>> = {}) {
    const outside = document.createElement("button");
    document.body.append(outside);
    const utils = render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
        loadRecentAuthors={recent}
        loadMessageHistory={() => []}
        amend={amendProps()}
        {...props}
      />,
    );
    return { ...utils, outside, box: screen.getByRole("textbox", { name: "Commit message" }) };
  }

  it("is a one-line message and Commit until it has focus", () => {
    const { box, outside } = renderBox();
    expect(box).toHaveAttribute("rows", "1");
    expect(screen.queryByText("Summary 0/50")).toBeNull();
    expect(screen.queryByRole("button", { name: "Recent messages" })).toBeNull();
    expect(screen.getByRole("button", { name: "Commit" })).toBeInTheDocument();

    fireEvent.focus(box);
    expect(box).not.toHaveAttribute("rows", "1");
    expect(screen.getByText("Summary 0/50")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Recent messages" })).toBeInTheDocument();

    fireEvent.blur(box, { relatedTarget: outside });
    expect(box).toHaveAttribute("rows", "1");
    expect(screen.queryByText("Summary 0/50")).toBeNull();
    outside.remove();
  });

  it("stays open while it holds a message", () => {
    const { box, outside } = renderBox();
    fireEvent.focus(box);
    fireEvent.change(box, { target: { value: "feat: x" } });
    fireEvent.blur(box, { relatedTarget: outside });
    expect(box).not.toHaveAttribute("rows", "1");
    expect(screen.getByText("Summary 7/50")).toBeInTheDocument();
    outside.remove();
  });

  it("keeps Skip hooks on screen while collapsed", () => {
    renderBox({
      hooks: { installed: true, skip: false, onToggleSkip: vi.fn(), running: null, onCancel: vi.fn() },
    });
    expect(screen.getByRole("checkbox", { name: "Skip hooks" })).toBeInTheDocument();
  });

  it("offers Amend last commit and Add co-author… in the Commit menu, not as their own controls", () => {
    renderBox();
    expect(screen.queryByRole("checkbox", { name: "Amend last commit" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Add co-author" })).toBeNull();
    // The menu opens with an empty message too: amend and co-authors don't need one.
    expect(screen.getByRole("button", { name: "More commit options" })).toBeEnabled();
    expect(commitMenuItems()).toEqual(["Amend last commit", "Add co-author…"]);
  });

  it("adds a co-author from the menu and goes back to the message on Escape", async () => {
    const onCommit = vi.fn(async () => true);
    const { box } = renderBox({ onCommit });
    fireEvent.change(box, { target: { value: "Fix" } });
    chooseCommitMenuItem("Add co-author…");
    fireEvent.click(await screen.findByRole("option", { name: "Ada <ada@x.org>" }));
    expect(within(screen.getByRole("list", { name: "Co-authors" })).getByText("Ada <ada@x.org>")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Commit" }));
    expect(onCommit).toHaveBeenCalledWith("Fix", [{ key: "Co-authored-by", value: "Ada <ada@x.org>" }]);
    await waitFor(() => expect(box).toHaveValue(""));

    chooseCommitMenuItem("Add co-author…");
    fireEvent.keyDown(await screen.findByRole("combobox", { name: "Filter authors" }), { key: "Escape" });
    expect(screen.queryByRole("listbox", { name: "Recent authors" })).toBeNull();
    expect(box).toHaveFocus();
  });

  it("stops amending with Cancel amend, and adds co-authors from the Amend menu", () => {
    const amend = amendProps({ on: true });
    renderBox({ amend });
    expect(screen.getByRole("button", { name: "Amend" })).toBeInTheDocument();
    expect(commitMenuItems()).toEqual(["Add co-author…"]);
    fireEvent.click(screen.getByRole("button", { name: "Cancel amend" }));
    expect(amend.onToggle).toHaveBeenCalledWith(false);
  });

  it("says why Commit is disabled in muted text, not as a warning (#1005)", () => {
    renderBox({ disabled: true, disabledReason: "Nothing to commit." });
    const reason = screen.getByText("Nothing to commit.");
    expect(reason).toHaveClass(boxStyles.hint);
    expect(reason).not.toHaveClass(boxStyles.reason);
    expect(screen.getByRole("button", { name: "Commit" })).toHaveAccessibleDescription("Nothing to commit.");
  });
});

// #1276: `commit.template` starts an empty box, as it starts `git commit`'s editor.
describe("commit template", () => {
  const TEMPLATE = "\nWhy:\n\nRefs: #";
  const commitButton = () => screen.getByRole("button", { name: "Commit" });
  const box = () => screen.getByRole("textbox", { name: "Commit message" });

  it("fills an empty box with the template and treats it unchanged as no message", () => {
    const onCommit = vi.fn(async () => true);
    render(<CommitBox onCommit={onCommit} disabled={false} template={TEMPLATE} />);

    expect(box()).toHaveValue(TEMPLATE);
    expect(commitButton()).toBeDisabled();
    expect(screen.getByText("Write a commit message to commit.")).toBeInTheDocument();

    // Only whitespace added: still the template, as git compares it after its cleanup.
    fireEvent.change(box(), { target: { value: `${TEMPLATE}\n  ` } });
    expect(commitButton()).toBeDisabled();
    fireEvent.keyDown(box(), { key: "Enter", ctrlKey: true });
    expect(onCommit).not.toHaveBeenCalled();
  });

  it("commits an edited template and starts the next message from the template again", async () => {
    const onCommit = vi.fn(async () => true);
    render(<CommitBox onCommit={onCommit} disabled={false} template={TEMPLATE} />);

    fireEvent.change(box(), { target: { value: `Fix the thing${TEMPLATE}` } });
    expect(commitButton()).toBeEnabled();
    fireEvent.click(commitButton());

    expect(onCommit).toHaveBeenCalledWith(`Fix the thing${TEMPLATE}`, []);
    await waitFor(() => expect(box()).toHaveValue(TEMPLATE));
  });

  it("keeps a message the user typed before, restored from the draft", () => {
    render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
        template={TEMPLATE}
        initialDraft={{ message: "half-typed", lastSeeded: "" }}
      />,
    );
    expect(box()).toHaveValue("half-typed");
  });

  it("fills an empty box when the template arrives later", () => {
    const { rerender } = render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);
    expect(box()).toHaveValue("");
    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} template={TEMPLATE} />);
    expect(box()).toHaveValue(TEMPLATE);
  });

  it("doesn't put a template that arrives later over typed text", () => {
    const { rerender } = render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} />);
    fireEvent.change(box(), { target: { value: "my own" } });
    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} template={TEMPLATE} />);
    expect(box()).toHaveValue("my own");
  });

  it("doesn't fill the box again after the user emptied it", () => {
    const { rerender } = render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} template={TEMPLATE} />);
    fireEvent.change(box(), { target: { value: "" } });
    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} template={TEMPLATE} />);
    expect(box()).toHaveValue("");
  });

  it("gives way to a merge message, and comes back when the merge ends", () => {
    const merge = "Merge branch 'feature'";
    const { rerender } = render(
      <CommitBox onCommit={vi.fn(async () => true)} disabled={false} template={TEMPLATE} initialMessage={merge} />,
    );
    expect(box()).toHaveValue(merge);
    // The merge message isn't the template: it commits as it is.
    expect(commitButton()).toBeEnabled();

    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} template={TEMPLATE} />);
    expect(box()).toHaveValue(TEMPLATE);
  });

  it("keeps a typed message when a merge starts and ends", () => {
    const merge = "Merge branch 'feature'";
    const { rerender } = render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} template={TEMPLATE} />);
    fireEvent.change(box(), { target: { value: "mine" } });
    rerender(
      <CommitBox onCommit={vi.fn(async () => true)} disabled={false} template={TEMPLATE} initialMessage={merge} />,
    );
    expect(box()).toHaveValue("mine");
    rerender(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} template={TEMPLATE} />);
    expect(box()).toHaveValue("mine");
  });

  it("still offers co-authors with a template", () => {
    render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
        template={TEMPLATE}
        loadRecentAuthors={vi.fn(async () => [])}
      />,
    );
    expect(commitMenuItems()).toContain("Add co-author…");
  });
});

describe("Sign off (#1299)", () => {
  const amendOn = {
    available: true,
    on: true,
    headMessage: "previous message",
    pushed: false,
    onToggle: vi.fn(),
    onAmend: vi.fn(async () => true),
  };

  it("is a checkbox in the commit button's menu showing the repository's choice", () => {
    const onToggle = vi.fn();
    render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} signOff={{ on: false, onToggle }} />);

    fireEvent.click(screen.getByRole("button", { name: "More commit options" }));
    const item = screen.getByRole("menuitemcheckbox", { name: /Sign off/ });
    expect(item).toHaveAttribute("aria-checked", "false");
    fireEvent.click(item);

    expect(onToggle).toHaveBeenCalledWith(true);
  });

  it("shows on when signing off and turns it off", () => {
    const onToggle = vi.fn();
    render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} signOff={{ on: true, onToggle }} />);

    fireEvent.click(screen.getByRole("button", { name: "More commit options" }));
    const item = screen.getByRole("menuitemcheckbox", { name: /Sign off/ });
    expect(item).toHaveAttribute("aria-checked", "true");
    fireEvent.click(item);

    expect(onToggle).toHaveBeenCalledWith(false);
  });

  it("is in the menu while amending too", () => {
    render(
      <CommitBox
        onCommit={vi.fn(async () => true)}
        disabled={false}
        amend={amendOn}
        signOff={{ on: false, onToggle: vi.fn() }}
      />,
    );

    expect(commitMenuItems().some((name) => name.startsWith("Sign off"))).toBe(true);
  });

  it("isn't offered without the prop", () => {
    render(<CommitBox onCommit={vi.fn(async () => true)} disabled={false} amend={{ ...amendOn, on: false }} />);

    expect(commitMenuItems().some((name) => name.startsWith("Sign off"))).toBe(false);
  });
});

// #1349: with nothing staged the button commits every tracked change (Commit all), and the menu
// makes a commit with no changes.
describe("Commit all and Commit with no changes (#1349)", () => {
  function renderBox(props: Partial<React.ComponentProps<typeof CommitBox>> = {}) {
    const onCommit = vi.fn(async () => true);
    const onCommitAndPush = vi.fn(async () => true);
    const utils = render(
      <CommitBox
        onCommit={onCommit}
        disabled={false}
        stagedCount={0}
        branchName="main"
        commitAll
        commitAndPush={{ onCommitAndPush, disabledReason: null }}
        {...props}
      />,
    );
    const type = (text: string) => fireEvent.change(screen.getByLabelText("Commit message"), { target: { value: text } });
    return { ...utils, onCommit, onCommitAndPush, type };
  }

  it("reads Commit all, says what it does, and commits all tracked changes", async () => {
    const { type, onCommit } = renderBox();
    type("fix: everything");
    const button = screen.getByRole("button", { name: "Commit all to main" });
    expect(button).toHaveAttribute("title", "Stage every change to a tracked file and commit, as git commit -a");

    fireEvent.click(button);

    expect(onCommit).toHaveBeenCalledWith("fix: everything", [], "all");
    await waitFor(() => expect(screen.getByLabelText("Commit message")).toHaveValue(""));
  });

  it("commits all with Ctrl+Enter too", () => {
    const { type, onCommit } = renderBox();
    type("fix: everything");

    fireEvent.keyDown(screen.getByLabelText("Commit message"), { key: "Enter", ctrlKey: true });

    expect(onCommit).toHaveBeenCalledWith("fix: everything", [], "all");
  });

  it("commits all and pushes from the menu", () => {
    const { type, onCommitAndPush } = renderBox();
    type("fix: everything");

    chooseCommitMenuItem("Commit and push");

    expect(onCommitAndPush).toHaveBeenCalledWith("fix: everything", [], "all");
  });

  it("stays an ordinary Commit without commitAll", () => {
    const { type, onCommit } = renderBox({ commitAll: false, stagedCount: 2 });
    type("feat: x");

    fireEvent.click(screen.getByRole("button", { name: "Commit 2 files to main" }));

    expect(onCommit).toHaveBeenCalledWith("feat: x", []);
  });

  it("makes a commit with no changes from the menu once a message is typed", () => {
    const { type, onCommit } = renderBox({ commitAll: false, disabled: true });
    fireEvent.click(screen.getByRole("button", { name: "More commit options" }));
    expect(screen.getByRole("menuitem", { name: "Commit with no changes (empty)" })).toHaveAttribute(
      "aria-disabled",
      "true",
    );
    fireEvent.click(screen.getByRole("button", { name: "More commit options" }));
    type("chore: trigger CI");

    chooseCommitMenuItem("Commit with no changes (empty)");

    expect(onCommit).toHaveBeenCalledWith("chore: trigger CI", [], "empty");
  });

  it("makes a commit with no changes and pushes it", () => {
    const { type, onCommitAndPush } = renderBox({ commitAll: false, disabled: true });
    type("chore: trigger CI");

    chooseCommitMenuItem("Commit with no changes and push");

    expect(onCommitAndPush).toHaveBeenCalledWith("chore: trigger CI", [], "empty");
  });

  it("doesn't offer a commit with no changes while something is staged", () => {
    const { type } = renderBox({ commitAll: false, stagedCount: 1 });
    type("feat: x");

    fireEvent.click(screen.getByRole("button", { name: "More commit options" }));

    expect(screen.getByRole("menuitem", { name: "Commit with no changes (empty)" })).toHaveAttribute(
      "aria-disabled",
      "true",
    );
  });

  it("runs the palette's request with the typed message, or asks for one", async () => {
    const onCommit = vi.fn(async () => true);
    const onCommitRequestHandled = vi.fn();
    const box = (commitRequest: "all" | "empty" | null) => (
      <CommitBox
        onCommit={onCommit}
        disabled
        stagedCount={0}
        commitRequest={commitRequest}
        onCommitRequestHandled={onCommitRequestHandled}
      />
    );
    const { rerender } = render(box("empty"));
    expect(onCommit).not.toHaveBeenCalled();
    expect(screen.getByLabelText("Commit message")).toHaveFocus();
    expect(onCommitRequestHandled).toHaveBeenCalledTimes(1);

    fireEvent.change(screen.getByLabelText("Commit message"), { target: { value: "chore: mark" } });
    rerender(box(null));
    rerender(box("empty"));

    await waitFor(() => expect(onCommit).toHaveBeenCalledWith("chore: mark", [], "empty"));
    expect(onCommitRequestHandled).toHaveBeenCalledTimes(2);
  });
});
