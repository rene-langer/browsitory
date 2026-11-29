import { act, fireEvent, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderTree } from "../test/branchTreeProps";
import { BranchTreeWithDialogs } from "../test/BranchTreeWithDialogs";

// #143: the branch tree is a WAI-ARIA tree (APG tree view pattern): one Tab stop, arrow keys
// between the rows, Left/Right to collapse and expand, and its rows' own controls out of the
// Tab order, with key or menu equivalents.

const origin = [{ name: "origin", fetchUrl: "x", pushUrl: null, authMode: null, authUsername: null }];

/** Fires `key` on the focused element, as a key press does. */
function press(key: string, init: Partial<KeyboardEventInit> = {}) {
  const target = document.activeElement;
  if (target === null) throw new Error("nothing focused");
  fireEvent.keyDown(target, { key, ...init });
}

function item(name: string) {
  return screen.getByRole("treeitem", { name });
}

function focusItem(name: string) {
  act(() => item(name).focus());
}

function tabStops() {
  return within(screen.getByRole("tree", { name: "Branches" }))
    .getAllByRole("treeitem")
    .filter((element) => element.getAttribute("tabindex") === "0");
}

describe("BranchTree as an ARIA tree (#143)", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("renders the branches as a tree of levels and expanded folders", () => {
    renderTree();
    const tree = screen.getByRole("tree", { name: "Branches" });
    const items = within(tree).getAllByRole("treeitem");
    expect(items.map((element) => element.getAttribute("aria-label") ?? element.textContent)).toEqual([
      "Local",
      "feat",
      "foo",
      "main (current)",
    ]);
    expect(items.map((element) => element.getAttribute("aria-level"))).toEqual(["1", "2", "3", "2"]);
    expect(item("Local")).toHaveAttribute("aria-expanded", "true");
    expect(item("feat")).toHaveAttribute("aria-expanded", "true");
    expect(item("foo")).not.toHaveAttribute("aria-expanded");
    expect(item("main (current)")).not.toHaveAttribute("aria-expanded");
    expect(within(item("Local")).getAllByRole("group").length).toBeGreaterThan(0);
  });

  it("is one Tab stop: a single treeitem is tabbable, the swatches and '…' buttons are not", () => {
    renderTree({ remotes: origin });
    expect(tabStops()).toEqual([item("Local")]);
    const buttons = within(screen.getByRole("tree", { name: "Branches" })).getAllByRole("button");
    expect(buttons.length).toBeGreaterThan(0);
    for (const button of buttons) expect(button).toHaveAttribute("tabindex", "-1");
  });

  it("names a branch row by its branch alone and describes its ahead/behind counts", () => {
    renderTree({
      branches: [{ name: "main", isCurrent: true, upstream: "origin/main", ahead: 2, behind: 1 }],
    });
    expect(item("main (current)")).toHaveAccessibleDescription("2 ahead, 1 behind origin/main");
  });

  it("moves the focus and the Tab stop with ArrowDown, ArrowUp, Home and End", () => {
    renderTree({ remotes: origin });
    focusItem("Local");
    press("ArrowDown");
    expect(item("feat")).toHaveFocus();
    expect(tabStops()).toEqual([item("feat")]);
    press("ArrowDown");
    expect(item("foo")).toHaveFocus();
    press("ArrowDown");
    expect(item("main (current)")).toHaveFocus();
    press("ArrowDown");
    expect(item("origin")).toHaveFocus();
    press("ArrowDown");
    expect(item("origin")).toHaveFocus();
    press("ArrowUp");
    expect(item("main (current)")).toHaveFocus();
    press("Home");
    expect(item("Local")).toHaveFocus();
    press("End");
    expect(item("origin")).toHaveFocus();
    expect(tabStops()).toEqual([item("origin")]);
  });

  it("collapses and expands folders with ArrowLeft and ArrowRight, and moves between parent and child", () => {
    renderTree();
    focusItem("feat");
    press("ArrowLeft");
    expect(item("feat")).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("treeitem", { name: "foo" })).toBeNull();
    expect(item("feat")).toHaveFocus();
    press("ArrowLeft");
    expect(item("Local")).toHaveFocus();
    press("ArrowRight");
    expect(item("feat")).toHaveFocus();
    press("ArrowRight");
    expect(item("feat")).toHaveAttribute("aria-expanded", "true");
    expect(item("feat")).toHaveFocus();
    press("ArrowRight");
    expect(item("foo")).toHaveFocus();
    press("ArrowRight");
    expect(item("foo")).toHaveFocus();
    press("ArrowLeft");
    expect(item("feat")).toHaveFocus();
  });

  it("toggles a folder with Enter and Space", () => {
    renderTree();
    focusItem("feat");
    press("Enter");
    expect(item("feat")).toHaveAttribute("aria-expanded", "false");
    press(" ");
    expect(item("feat")).toHaveAttribute("aria-expanded", "true");
  });

  it("switches to a branch with Enter or Space, as a double-click does", () => {
    const { props } = renderTree();
    focusItem("foo");
    press("Enter");
    expect(props.onSwitchBranch).toHaveBeenCalledWith("feat/foo");
    press(" ");
    expect(props.onSwitchBranch).toHaveBeenCalledTimes(2);
  });

  it("expands a remote with ArrowRight, loading its branches as level-2 rows", async () => {
    const onListRemoteBranches = vi.fn().mockResolvedValue(["topic"]);
    renderTree({ remotes: origin, onListRemoteBranches });
    focusItem("origin");
    expect(item("origin")).toHaveAttribute("aria-expanded", "false");
    press("ArrowRight");
    expect(item("origin")).toHaveAttribute("aria-expanded", "true");
    expect(onListRemoteBranches).toHaveBeenCalledWith("origin");
    const topic = await screen.findByRole("treeitem", { name: "topic" });
    expect(topic).toHaveAttribute("aria-level", "2");
    press("ArrowRight");
    expect(topic).toHaveFocus();
  });

  it("opens the focused row's menu with Shift+F10 or the Menu key, and Escape returns to the row", () => {
    renderTree({ remotes: origin });
    focusItem("foo");
    press("F10", { shiftKey: true });
    expect(screen.getByRole("menu")).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Switch to" })).toBeInTheDocument();
    press("Escape");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(item("foo")).toHaveFocus();

    focusItem("origin");
    press("ContextMenu");
    expect(screen.getByRole("menuitem", { name: "Fetch" })).toBeInTheDocument();
    press("Escape");
    expect(item("origin")).toHaveFocus();
  });

  it("opens no menu on a folder that has none", () => {
    renderTree();
    focusItem("feat");
    press("F10", { shiftKey: true });
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("jumps to the next row starting with a typed letter", () => {
    renderTree();
    focusItem("Local");
    press("m");
    expect(item("main (current)")).toHaveFocus();
    press("f");
    expect(item("feat")).toHaveFocus();
    press("F");
    expect(item("foo")).toHaveFocus();
  });

  it("makes a row the Tab stop when it gets the focus, by a click or otherwise", () => {
    renderTree();
    focusItem("main (current)");
    expect(tabStops()).toEqual([item("main (current)")]);
  });

  it("keeps a Tab stop when the focused row goes", () => {
    const { rerender, props } = renderTree();
    focusItem("foo");
    rerender(<BranchTreeWithDialogs {...props} branches={[{ name: "main", isCurrent: true }]} />);
    expect(tabStops()).toEqual([item("Local")]);
  });

  it("shows or hides a local branch in the graph from its menu, as its swatch does", () => {
    const { props } = renderTree();
    fireEvent.click(screen.getByRole("button", { name: "Actions for feat/foo" }));
    const show = screen.getByRole("menuitemcheckbox", { name: "Show in graph" });
    expect(show).toHaveAttribute("aria-checked", "true");
    fireEvent.click(show);
    expect(props.onSetGraphBranchSelection).toHaveBeenCalledWith(["main"]);
  });

  it("shows a remote branch in the graph from its menu, as its swatch does", async () => {
    const { props } = renderTree({ remotes: origin, onListRemoteBranches: vi.fn().mockResolvedValue(["topic"]) });
    focusItem("origin");
    press("ArrowRight");
    fireEvent.click(await screen.findByRole("button", { name: "Actions for origin/topic" }));
    const show = screen.getByRole("menuitemcheckbox", { name: "Show in graph" });
    expect(show).toHaveAttribute("aria-checked", "false");
    fireEvent.click(show);
    expect(props.onSetGraphRemoteBranchSelection).toHaveBeenCalledWith(["origin/topic"]);
  });
});
