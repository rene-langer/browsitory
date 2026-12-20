import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useEffect, useState } from "react";
import { ContextMenu, type ContextMenuItem } from "./ContextMenu";
import { ConfirmDialog } from "./ConfirmDialog";

describe("ContextMenu", () => {
  it("marks a mixed checkbox item (Wrap lines on Auto) with an A badge, not a check (#1007)", () => {
    render(
      <ContextMenu
        x={0}
        y={0}
        items={[{ label: "Wrap lines", checked: "mixed", title: "Automatic", onSelect: () => {} }]}
        onClose={() => {}}
      />,
    );
    const item = screen.getByRole("menuitemcheckbox", { name: "Wrap lines" });
    expect(item).toHaveAttribute("aria-checked", "mixed");
    expect(within(item).getByText("A")).toHaveAttribute("aria-hidden", "true");
  });

  it("renders checked items as menuitemcheckbox with aria-checked", () => {
    const onSelect = vi.fn();
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={() => {}}
        items={[
          { label: "Plain", onSelect: () => {} },
          { label: "Prune", checked: true, onSelect },
          { label: "Other", checked: false, onSelect: () => {} },
        ]}
      />,
    );
    expect(screen.getByRole("menuitem", { name: "Plain" })).toBeInTheDocument();
    expect(screen.getByRole("menuitemcheckbox", { name: "Prune" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("menuitemcheckbox", { name: "Other" })).toHaveAttribute("aria-checked", "false");
    expect(screen.getByRole("menuitem", { name: "Plain" })).not.toHaveAttribute("aria-checked");
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "Prune" }));
    expect(onSelect).toHaveBeenCalled();
  });

  it("renders items at the given position and calls onSelect then onClose when one is clicked", () => {
    const onSelect = vi.fn();
    const onClose = vi.fn();
    render(
      <ContextMenu
        x={10}
        y={20}
        onClose={onClose}
        items={[{ label: "Branch from here", onSelect }]}
      />,
    );
    const menu = screen.getByRole("menu");
    expect(menu).toHaveStyle({ left: "10px", top: "20px" });
    fireEvent.click(screen.getByRole("menuitem", { name: "Branch from here" }));
    expect(onSelect).toHaveBeenCalledOnce();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("disables an item marked disabled and does not call onSelect when clicked", () => {
    const onSelect = vi.fn();
    render(
      <ContextMenu x={0} y={0} onClose={() => {}} items={[{ label: "Rebase onto here", onSelect, disabled: true }]} />,
    );
    const item = screen.getByRole("menuitem", { name: "Rebase onto here" });
    expect(item).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(item);
    expect(onSelect).not.toHaveBeenCalled();
  });

  it("shows a disabled item's reason under its label, as its description (#664)", () => {
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={() => {}}
        items={[
          { label: "Push", onSelect: () => {}, disabled: true, title: "A merge is in progress." },
          { label: "Prune", onSelect: () => {}, title: "Remove deleted branches" },
        ]}
      />,
    );
    const push = screen.getByRole("menuitem", { name: "Push" });
    expect(push).toHaveAccessibleDescription("A merge is in progress.");
    expect(within(screen.getByRole("menu")).getByText("A merge is in progress.")).toBeVisible();
    // An enabled item's title stays a tooltip only.
    expect(screen.queryByText("Remove deleted branches")).toBeNull();
  });

  it("marks a destructive item for styling via a data attribute", () => {
    render(
      <ContextMenu x={0} y={0} onClose={() => {}} items={[{ label: "Remove remote", onSelect: () => {}, destructive: true }]} />,
    );
    expect(screen.getByRole("menuitem", { name: "Remove remote" })).toHaveAttribute("data-destructive", "true");
  });

  it("closes on Escape", () => {
    const onClose = vi.fn();
    render(<ContextMenu x={0} y={0} onClose={onClose} items={[{ label: "X", onSelect: () => {} }]} />);
    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("closes on a click outside the menu", () => {
    const onClose = vi.fn();
    render(
      <div>
        <button>outside</button>
        <ContextMenu x={0} y={0} onClose={onClose} items={[{ label: "X", onSelect: () => {} }]} />
      </div>,
    );
    fireEvent.mouseDown(screen.getByRole("button", { name: "outside" }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("leaves a mousedown on its menu-button trigger to that button's click, so the button can toggle it", () => {
    const onClose = vi.fn();
    render(<button aria-haspopup="menu">trigger</button>);
    const trigger = screen.getByRole("button", { name: "trigger" });
    render(<ContextMenu x={0} y={0} returnFocusTo={trigger} onClose={onClose} items={[{ label: "X", onSelect: () => {} }]} />);

    fireEvent.mouseDown(trigger);

    expect(onClose).not.toHaveBeenCalled();
  });

  it("leaves a press on the menu button focused when it opened (opened by a key) to that button", () => {
    const onClose = vi.fn();
    render(<button aria-haspopup="menu">trigger</button>);
    const trigger = screen.getByRole("button", { name: "trigger" });
    trigger.focus();
    render(<ContextMenu x={0} y={0} onClose={onClose} items={[{ label: "X", onSelect: () => {} }]} />);

    fireEvent.mouseDown(trigger);

    expect(onClose).not.toHaveBeenCalled();
  });

  it("leaves a press on a menu button the caller names with isTrigger to that button", () => {
    const onClose = vi.fn();
    render(
      <button aria-haspopup="menu" data-menu-key="row-1">
        trigger
      </button>,
    );
    render(
      <ContextMenu
        x={0}
        y={0}
        isTrigger={(button) => button.getAttribute("data-menu-key") === "row-1"}
        onClose={onClose}
        items={[{ label: "X", onSelect: () => {} }]}
      />,
    );

    fireEvent.mouseDown(screen.getByRole("button", { name: "trigger" }));

    expect(onClose).not.toHaveBeenCalled();
  });

  it("closes on a press on another menu's open trigger", () => {
    const onClose = vi.fn();
    render(
      <>
        <button aria-haspopup="menu">mine</button>
        <button aria-haspopup="menu" aria-expanded="true">
          other
        </button>
      </>,
    );
    const mine = screen.getByRole("button", { name: "mine" });
    render(<ContextMenu x={0} y={0} returnFocusTo={mine} onClose={onClose} items={[{ label: "X", onSelect: () => {} }]} />);

    fireEvent.mouseDown(screen.getByRole("button", { name: "other" }));

    expect(onClose).toHaveBeenCalledOnce();
  });

  it("closes on a secondary-button press on its trigger", () => {
    const onClose = vi.fn();
    render(<button aria-haspopup="menu">trigger</button>);
    const trigger = screen.getByRole("button", { name: "trigger" });
    render(<ContextMenu x={0} y={0} returnFocusTo={trigger} onClose={onClose} items={[{ label: "X", onSelect: () => {} }]} />);

    fireEvent.mouseDown(trigger, { button: 2 });

    expect(onClose).toHaveBeenCalledOnce();
  });

  it("still closes on a mousedown on a right-clicked row it returns focus to", () => {
    const onClose = vi.fn();
    render(<div data-testid="row">row</div>);
    const row = screen.getByTestId("row");
    render(<ContextMenu x={0} y={0} returnFocusTo={row} onClose={onClose} items={[{ label: "X", onSelect: () => {} }]} />);

    fireEvent.mouseDown(row);

    expect(onClose).toHaveBeenCalledOnce();
  });

  it("stays open when the pointer leaves it (outside click and Escape close it)", () => {
    const onClose = vi.fn();
    render(<ContextMenu x={0} y={0} onClose={onClose} items={[{ label: "X", onSelect: () => {} }]} />);
    fireEvent.mouseLeave(screen.getByRole("menu"));
    expect(onClose).not.toHaveBeenCalled();
  });

  it("clamps itself inside the viewport when opened near the bottom-right edge", () => {
    const rectSpy = vi
      .spyOn(HTMLElement.prototype, "getBoundingClientRect")
      .mockReturnValue({ width: 160, height: 100, top: 0, left: 0, right: 160, bottom: 100, x: 0, y: 0, toJSON: () => ({}) });
    try {
      render(
        <ContextMenu x={window.innerWidth - 10} y={window.innerHeight - 10} onClose={() => {}} items={[{ label: "X", onSelect: () => {} }]} />,
      );
      expect(screen.getByRole("menu")).toHaveStyle({
        left: `${window.innerWidth - 160 - 4}px`,
        top: `${window.innerHeight - 100 - 4}px`,
      });
    } finally {
      rectSpy.mockRestore();
    }
  });

  // WAI-ARIA APG menu pattern — AUD-2026-09-05-FE-001.
  describe("keyboard navigation", () => {
    it("focuses the first item as soon as the menu opens", () => {
      render(
        <ContextMenu
          x={0}
          y={0}
          onClose={() => {}}
          items={[
            { label: "First", onSelect: () => {} },
            { label: "Second", onSelect: () => {} },
          ]}
        />,
      );
      expect(screen.getByRole("menuitem", { name: "First" })).toHaveFocus();
    });

    it("skips a disabled item when placing initial focus", () => {
      render(
        <ContextMenu
          x={0}
          y={0}
          onClose={() => {}}
          items={[
            { label: "First", onSelect: () => {}, disabled: true },
            { label: "Second", onSelect: () => {} },
          ]}
        />,
      );
      expect(screen.getByRole("menuitem", { name: "Second" })).toHaveFocus();
    });

    it("ArrowDown/ArrowUp move focus between items, wrapping at each end", () => {
      render(
        <ContextMenu
          x={0}
          y={0}
          onClose={() => {}}
          items={[
            { label: "First", onSelect: () => {} },
            { label: "Second", onSelect: () => {} },
            { label: "Third", onSelect: () => {} },
          ]}
        />,
      );
      const menu = screen.getByRole("menu");
      expect(screen.getByRole("menuitem", { name: "First" })).toHaveFocus();

      fireEvent.keyDown(menu, { key: "ArrowDown" });
      expect(screen.getByRole("menuitem", { name: "Second" })).toHaveFocus();

      fireEvent.keyDown(menu, { key: "ArrowDown" });
      expect(screen.getByRole("menuitem", { name: "Third" })).toHaveFocus();

      fireEvent.keyDown(menu, { key: "ArrowDown" });
      expect(screen.getByRole("menuitem", { name: "First" })).toHaveFocus();

      fireEvent.keyDown(menu, { key: "ArrowUp" });
      expect(screen.getByRole("menuitem", { name: "Third" })).toHaveFocus();
    });

    it("ArrowDown stops on a disabled item (#355)", () => {
      render(
        <ContextMenu
          x={0}
          y={0}
          onClose={() => {}}
          items={[
            { label: "First", onSelect: () => {} },
            { label: "Second", onSelect: () => {}, disabled: true },
            { label: "Third", onSelect: () => {} },
          ]}
        />,
      );
      const menu = screen.getByRole("menu");
      fireEvent.keyDown(menu, { key: "ArrowDown" });
      expect(screen.getByRole("menuitem", { name: "Second" })).toHaveFocus();
    });

    it("Home/End jump to the first/last item", () => {
      render(
        <ContextMenu
          x={0}
          y={0}
          onClose={() => {}}
          items={[
            { label: "First", onSelect: () => {} },
            { label: "Second", onSelect: () => {} },
            { label: "Third", onSelect: () => {} },
          ]}
        />,
      );
      const menu = screen.getByRole("menu");
      fireEvent.keyDown(menu, { key: "End" });
      expect(screen.getByRole("menuitem", { name: "Third" })).toHaveFocus();

      fireEvent.keyDown(menu, { key: "Home" });
      expect(screen.getByRole("menuitem", { name: "First" })).toHaveFocus();
    });

    it("only one item is in the tab order at a time (roving tabindex)", () => {
      render(
        <ContextMenu
          x={0}
          y={0}
          onClose={() => {}}
          items={[
            { label: "First", onSelect: () => {} },
            { label: "Second", onSelect: () => {} },
          ]}
        />,
      );
      expect(screen.getByRole("menuitem", { name: "First" })).toHaveAttribute("tabindex", "0");
      expect(screen.getByRole("menuitem", { name: "Second" })).toHaveAttribute("tabindex", "-1");

      fireEvent.keyDown(screen.getByRole("menu"), { key: "ArrowDown" });

      expect(screen.getByRole("menuitem", { name: "First" })).toHaveAttribute("tabindex", "-1");
      expect(screen.getByRole("menuitem", { name: "Second" })).toHaveAttribute("tabindex", "0");
    });
  });
});

function Host({ items, onClose = () => {} }: { items: ContextMenuItem[]; onClose?: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button onClick={() => setOpen(true)}>Trigger</button>
      <button>After</button>
      {open && (
        <ContextMenu
          x={0}
          y={0}
          items={items}
          onClose={() => {
            onClose();
            setOpen(false);
          }}
        />
      )}
    </>
  );
}

function openFromTrigger() {
  const trigger = screen.getByRole("button", { name: "Trigger" });
  trigger.focus();
  fireEvent.click(trigger);
  return trigger;
}

describe("ContextMenu focus and keys", () => {
  it("returns focus to the trigger on Escape", () => {
    render(<Host items={[{ label: "One", onSelect: () => {} }]} />);
    const trigger = openFromTrigger();
    expect(screen.getByRole("menuitem", { name: "One" })).toHaveFocus();
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "One" }), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(trigger).toHaveFocus();
  });

  it("Tab closes the menu, refocuses the trigger and lets the browser move on", () => {
    render(<Host items={[{ label: "One", onSelect: () => {} }]} />);
    const trigger = openFromTrigger();
    const notPrevented = fireEvent.keyDown(screen.getByRole("menuitem", { name: "One" }), { key: "Tab" });
    expect(notPrevented).toBe(true);
    expect(screen.queryByRole("menu")).toBeNull();
    expect(trigger).toHaveFocus();
  });

  it("refocuses the trigger before running the item, so a dialog it opens returns there", () => {
    function DialogHost() {
      const [dialog, setDialog] = useState(false);
      return (
        <>
          <Host items={[{ label: "Ask", onSelect: () => setDialog(true) }]} />
          {dialog && (
            <ConfirmDialog
              title="Sure"
              message="Sure?"
              confirmLabel="Yes"
              onConfirm={() => setDialog(false)}
              onCancel={() => setDialog(false)}
            />
          )}
        </>
      );
    }
    render(<DialogHost />);
    const trigger = openFromTrigger();
    fireEvent.click(screen.getByRole("menuitem", { name: "Ask" }));
    fireEvent.click(screen.getByRole("button", { name: "Cancel", hidden: true }));
    expect(screen.queryByRole("dialog", { hidden: true })).toBeNull();
    expect(trigger).toHaveFocus();
  });

  it("does not move focus on an outside click", () => {
    render(<Host items={[{ label: "One", onSelect: () => {} }]} />);
    openFromTrigger();
    const after = screen.getByRole("button", { name: "After" });
    fireEvent.mouseDown(after);
    after.focus();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(after).toHaveFocus();
  });

  it("still closes when the trigger was removed meanwhile", () => {
    const trigger = document.createElement("button");
    document.body.appendChild(trigger);
    trigger.focus();
    const onClose = vi.fn();
    render(<ContextMenu x={0} y={0} items={[{ label: "One", onSelect: () => {} }]} onClose={onClose} />);
    trigger.remove();
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "One" }), { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it.each(["Enter", " "])("%j activates the focused item once and closes", (key) => {
    const onSelect = vi.fn();
    const onClose = vi.fn();
    render(<Host items={[{ label: "One", onSelect }]} onClose={onClose} />);
    const trigger = openFromTrigger();
    const prevented = !fireEvent.keyDown(screen.getByRole("menuitem", { name: "One" }), { key });
    expect(prevented).toBe(true);
    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(trigger).toHaveFocus();
  });

  it("Enter on a menu without enabled items does nothing", () => {
    const onSelect = vi.fn();
    render(<ContextMenu x={0} y={0} onClose={() => {}} items={[{ label: "Off", onSelect, disabled: true }]} />);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Enter" });
    expect(onSelect).not.toHaveBeenCalled();
  });

  it("typeahead jumps to the next item starting with the letter, a disabled one too (#355), wrapping", () => {
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={() => {}}
        items={[
          { label: "Alpha", onSelect: () => {} },
          { label: "Beta", onSelect: () => {} },
          { label: "Blocked", onSelect: () => {}, disabled: true },
          { label: "Bravo", onSelect: () => {} },
        ]}
      />,
    );
    const menu = screen.getByRole("menu");
    fireEvent.keyDown(menu, { key: "b" });
    expect(screen.getByRole("menuitem", { name: "Beta" })).toHaveFocus();
    fireEvent.keyDown(menu, { key: "B" });
    expect(screen.getByRole("menuitem", { name: "Blocked" })).toHaveFocus();
    fireEvent.keyDown(menu, { key: "b" });
    expect(screen.getByRole("menuitem", { name: "Bravo" })).toHaveFocus();
    fireEvent.keyDown(menu, { key: "b" });
    expect(screen.getByRole("menuitem", { name: "Beta" })).toHaveFocus();
    fireEvent.keyDown(menu, { key: "a", ctrlKey: true });
    expect(screen.getByRole("menuitem", { name: "Beta" })).toHaveFocus();
    fireEvent.keyDown(menu, { key: "z" });
    expect(screen.getByRole("menuitem", { name: "Beta" })).toHaveFocus();
  });

  it("swallows contextmenu events on its items (no native menu, no second row menu)", () => {
    const onRowMenu = vi.fn();
    render(
      <div onContextMenu={onRowMenu}>
        <ContextMenu x={0} y={0} onClose={() => {}} items={[{ label: "One", onSelect: () => {} }]} />
      </div>,
    );
    const allowed = fireEvent.contextMenu(screen.getByRole("menuitem", { name: "One" }));
    expect(allowed).toBe(false);
    expect(onRowMenu).not.toHaveBeenCalled();
  });

  it("focuses the first item when every item is disabled (#355), and Escape still closes", () => {
    const onClose = vi.fn();
    render(<ContextMenu x={0} y={0} onClose={onClose} items={[{ label: "Off", onSelect: () => {}, disabled: true }]} />);
    const menu = screen.getByRole("menu");
    expect(screen.getByRole("menuitem", { name: "Off" })).toHaveFocus();
    fireEvent.keyDown(menu, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("returnFocusTo overrides the captured trigger", () => {
    const other = document.createElement("button");
    document.body.appendChild(other);
    const onClose = vi.fn();
    render(
      <ContextMenu x={0} y={0} onClose={onClose} returnFocusTo={other} items={[{ label: "One", onSelect: () => {} }]} />,
    );
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "One" }), { key: "Escape" });
    expect(other).toHaveFocus();
    other.remove();
  });

  it("Escape inside the menu does not reach ancestor key handlers", () => {
    const onAncestorKey = vi.fn();
    render(
      <div onKeyDown={onAncestorKey}>
        <ContextMenu x={0} y={0} onClose={() => {}} items={[{ label: "One", onSelect: () => {} }]} />
      </div>,
    );
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "One" }), { key: "Escape" });
    expect(onAncestorKey).not.toHaveBeenCalled();
  });

  it("swallows the Menu key and Shift+F10 inside the menu", () => {
    const onAncestorKey = vi.fn();
    render(
      <div onKeyDown={onAncestorKey}>
        <ContextMenu x={0} y={0} onClose={() => {}} items={[{ label: "One", onSelect: () => {} }]} />
      </div>,
    );
    const item = screen.getByRole("menuitem", { name: "One" });
    expect(fireEvent.keyDown(item, { key: "ContextMenu" })).toBe(false);
    expect(fireEvent.keyDown(item, { key: "F10", shiftKey: true })).toBe(false);
    expect(onAncestorKey).not.toHaveBeenCalled();
    expect(screen.getByRole("menu")).toBeInTheDocument();
  });

  it("takes the trigger after the commit that opens it, e.g. once a closing palette restored focus", () => {
    // Like the command palette: its input unmounts in the same commit the menu mounts, and its
    // cleanup puts focus back where it was before the palette opened.
    function Palette() {
      useEffect(() => () => document.getElementById("origin")?.focus(), []);
      // eslint-disable-next-line jsx-a11y/no-autofocus -- stands in for the command palette's own
      return <input aria-label="palette" autoFocus />;
    }
    function Host({ menuOpen, paletteOpen }: { menuOpen: boolean; paletteOpen: boolean }) {
      return (
        <>
          <button id="origin">Origin</button>
          {paletteOpen && <Palette />}
          {menuOpen && <ContextMenu x={0} y={0} onClose={() => {}} items={[{ label: "One", onSelect: () => {} }]} />}
        </>
      );
    }
    const { rerender } = render(<Host menuOpen={false} paletteOpen />);
    expect(screen.getByRole("textbox", { name: "palette" })).toHaveFocus();
    // One commit: the palette closes and the menu opens.
    rerender(<Host menuOpen paletteOpen={false} />);
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "One" }), { key: "Escape" });
    expect(screen.getByRole("button", { name: "Origin" })).toHaveFocus();
  });
  describe("groups and shortcut hints (#645)", () => {
    const grouped: ContextMenuItem[] = [
      { label: "Open", onSelect: () => {}, group: "view" },
      { label: "Stage", onSelect: () => {}, group: "change", shortcut: "s", ariaKeyShortcuts: "S" },
      { label: "Ignore", onSelect: () => {}, group: "change" },
      { label: "Discard", onSelect: () => {}, group: "danger", destructive: true },
    ];

    it("draws a separator between neighbours of different groups only", () => {
      render(<ContextMenu x={0} y={0} onClose={() => {}} items={grouped} />);
      const sequence = [...screen.getByRole("menu").children].map((child) =>
        child.getAttribute("role") === "separator" ? "|" : child.querySelector("button")?.firstChild?.textContent,
      );
      expect(sequence).toEqual(["Open", "|", "Stage", "Ignore", "|", "Discard"]);
      expect(screen.getAllByRole("separator")).toHaveLength(2);
    });

    it("draws no separator for a menu without groups", () => {
      render(
        <ContextMenu
          x={0}
          y={0}
          onClose={() => {}}
          items={[
            { label: "One", onSelect: () => {} },
            { label: "Two", onSelect: () => {} },
          ]}
        />,
      );
      expect(screen.queryByRole("separator")).not.toBeInTheDocument();
    });

    it("shows the shortcut after the label, out of the accessible name, and names it in aria-keyshortcuts", () => {
      render(<ContextMenu x={0} y={0} onClose={() => {}} items={grouped} />);
      const stage = screen.getByRole("menuitem", { name: "Stage" });
      expect(stage).toHaveAttribute("aria-keyshortcuts", "S");
      expect(within(stage).getByText("s").tagName).toBe("KBD");
      expect(screen.getByRole("menuitem", { name: "Open" })).not.toHaveAttribute("aria-keyshortcuts");
    });

    it("skips separators in arrow-key navigation", () => {
      render(<ContextMenu x={0} y={0} onClose={() => {}} items={grouped} />);
      const open = screen.getByRole("menuitem", { name: "Open" });
      expect(open).toHaveFocus();
      fireEvent.keyDown(open, { key: "ArrowDown" });
      expect(screen.getByRole("menuitem", { name: "Stage" })).toHaveFocus();
    });
  });
});

// #992: a long menu scrolls inside the window, a reason shared by a group shows once, and the copy
// actions sit in a submenu.
describe("ContextMenu: long menus (#992)", () => {
  it("is never taller than the window: it scrolls instead", () => {
    render(<ContextMenu x={0} y={0} onClose={() => {}} items={[{ label: "One", onSelect: () => {} }]} />);
    const menu = screen.getByRole("menu");
    // jsdom writes the calc() terms in its own order.
    expect(["calc(100vh - 8px)", "calc(-8px + 100vh)"]).toContain(menu.style.maxHeight);
    expect(menu.style.overflowY).toBe("auto");
  });

  it("shows a reason that every item of a group shares once, as each item's description", () => {
    const reason = "Check out the commit's branch first.";
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={() => {}}
        items={[
          { label: "Branch from here", onSelect: () => {}, group: "refs" },
          { label: "Squash with parent", onSelect: () => {}, disabled: true, title: reason, group: "edit" },
          { label: "Fixup into parent", onSelect: () => {}, disabled: true, title: reason, group: "edit" },
          { label: "Move up", onSelect: () => {}, disabled: true, title: reason, group: "edit" },
          { label: "Drop", onSelect: () => {}, disabled: true, title: "Another reason.", group: "drop" },
        ]}
      />,
    );
    const menu = screen.getByRole("menu");
    expect(within(menu).getAllByText(reason)).toHaveLength(1);
    for (const name of ["Squash with parent", "Fixup into parent", "Move up"]) {
      expect(screen.getByRole("menuitem", { name })).toHaveAccessibleDescription(reason);
    }
    expect(screen.getByRole("menuitem", { name: "Drop" })).toHaveAccessibleDescription("Another reason.");
    expect(within(menu).getByText("Another reason.")).toBeInTheDocument();
  });

  it("keeps a reason per item when the group's items differ", () => {
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={() => {}}
        items={[
          { label: "Reword…", onSelect: () => {}, group: "edit" },
          { label: "Squash with parent", onSelect: () => {}, disabled: true, title: "No parent.", group: "edit" },
          { label: "Fixup into parent", onSelect: () => {}, disabled: true, title: "No parent.", group: "edit" },
        ]}
      />,
    );
    expect(within(screen.getByRole("menu")).getAllByText("No parent.")).toHaveLength(2);
  });

  function renderWithSubmenu(onClose = vi.fn()) {
    const onCopySha = vi.fn();
    const onCopyDate = vi.fn();
    const trigger = document.createElement("button");
    document.body.appendChild(trigger);
    trigger.focus();
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={onClose}
        items={[
          { label: "Branch from here", onSelect: () => {} },
          {
            label: "Copy",
            onSelect: () => {},
            submenu: [
              { label: "Copy SHA", onSelect: onCopySha },
              { label: "Copy date", onSelect: onCopyDate },
            ],
          },
        ]}
      />,
    );
    return { onCopySha, onCopyDate, onClose, trigger };
  }

  it("opens a submenu from its item by click, runs a choice and closes the whole menu", () => {
    const { onCopySha, onClose, trigger } = renderWithSubmenu();
    const copy = screen.getByRole("menuitem", { name: "Copy" });
    expect(copy).toHaveAttribute("aria-haspopup", "menu");
    expect(copy).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("menuitem", { name: "Copy SHA" })).toBeNull();
    fireEvent.click(copy);
    expect(copy).toHaveAttribute("aria-expanded", "true");
    const submenu = screen.getByRole("menu", { name: "Copy" });
    expect(within(submenu).getByRole("menuitem", { name: "Copy SHA" })).toHaveFocus();
    fireEvent.click(within(submenu).getByRole("menuitem", { name: "Copy SHA" }));
    expect(onCopySha).toHaveBeenCalledOnce();
    expect(onClose).toHaveBeenCalledOnce();
    expect(trigger).toHaveFocus();
    trigger.remove();
  });

  it("opens the submenu with ArrowRight or Enter and goes back with ArrowLeft or Escape", () => {
    const { onCopyDate, onClose, trigger } = renderWithSubmenu();
    const copy = screen.getByRole("menuitem", { name: "Copy" });
    copy.focus();
    fireEvent.keyDown(copy, { key: "ArrowRight" });
    const sha = screen.getByRole("menuitem", { name: "Copy SHA" });
    expect(sha).toHaveFocus();
    fireEvent.keyDown(sha, { key: "ArrowDown" });
    expect(screen.getByRole("menuitem", { name: "Copy date" })).toHaveFocus();
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "Copy date" }), { key: "ArrowLeft" });
    expect(screen.queryByRole("menu", { name: "Copy" })).toBeNull();
    expect(copy).toHaveFocus();
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.keyDown(copy, { key: "Enter" });
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "Copy SHA" }), { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "Copy" })).toBeNull();
    expect(copy).toHaveFocus();
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.keyDown(copy, { key: "ArrowRight" });
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "Copy SHA" }), { key: "ArrowDown" });
    fireEvent.keyDown(screen.getByRole("menuitem", { name: "Copy date" }), { key: "Enter" });
    expect(onCopyDate).toHaveBeenCalledOnce();
    expect(onClose).toHaveBeenCalledOnce();
    expect(trigger).toHaveFocus();
    trigger.remove();
  });
});

// #355: a disabled item is reachable from the keyboard, so its reason can be read.
describe("ContextMenu disabled items (#355)", () => {
  const reason = "A merge is in progress.";

  it("renders a disabled item focusable with aria-disabled and ignores its activation", () => {
    const onSelect = vi.fn();
    const onClose = vi.fn();
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={onClose}
        items={[
          { label: "Fetch", onSelect: () => {} },
          { label: "Push", onSelect, disabled: true, title: reason },
        ]}
      />,
    );
    const push = screen.getByRole("menuitem", { name: "Push" });
    expect(push).toHaveAttribute("aria-disabled", "true");
    expect(push).not.toHaveAttribute("disabled");
    expect(push).toHaveAccessibleDescription(reason);

    fireEvent.keyDown(screen.getByRole("menu"), { key: "ArrowDown" });
    expect(push).toHaveFocus();
    fireEvent.keyDown(push, { key: "Enter" });
    fireEvent.keyDown(push, { key: " " });
    fireEvent.click(push);
    expect(onSelect).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(push).toHaveFocus();
  });

  it("ArrowDown and ArrowUp stop on disabled items", () => {
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={() => {}}
        items={[
          { label: "First", onSelect: () => {} },
          { label: "Second", onSelect: () => {}, disabled: true, title: reason },
          { label: "Third", onSelect: () => {} },
        ]}
      />,
    );
    const menu = screen.getByRole("menu");
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(screen.getByRole("menuitem", { name: "Second" })).toHaveFocus();
    expect(screen.getByRole("menuitem", { name: "Second" })).toHaveAttribute("tabindex", "0");
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(screen.getByRole("menuitem", { name: "Third" })).toHaveFocus();
    fireEvent.keyDown(menu, { key: "ArrowUp" });
    expect(screen.getByRole("menuitem", { name: "Second" })).toHaveFocus();
  });

  it("Home and End reach disabled first and last items", () => {
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={() => {}}
        items={[
          { label: "Undo", onSelect: () => {}, disabled: true, title: reason },
          { label: "Copy", onSelect: () => {} },
          { label: "Redo", onSelect: () => {}, disabled: true, title: reason },
        ]}
      />,
    );
    const menu = screen.getByRole("menu");
    expect(screen.getByRole("menuitem", { name: "Copy" })).toHaveFocus();
    fireEvent.keyDown(menu, { key: "End" });
    expect(screen.getByRole("menuitem", { name: "Redo" })).toHaveFocus();
    fireEvent.keyDown(menu, { key: "Home" });
    expect(screen.getByRole("menuitem", { name: "Undo" })).toHaveFocus();
  });

  it("a disabled item that opens a submenu does not open it", () => {
    render(
      <ContextMenu
        x={0}
        y={0}
        onClose={() => {}}
        items={[
          {
            label: "Copy",
            onSelect: () => {},
            disabled: true,
            title: reason,
            submenu: [{ label: "Copy SHA", onSelect: () => {} }],
          },
        ]}
      />,
    );
    const copy = screen.getByRole("menuitem", { name: "Copy" });
    expect(copy).toHaveFocus();
    fireEvent.keyDown(copy, { key: "ArrowRight" });
    fireEvent.click(copy);
    expect(screen.queryByRole("menuitem", { name: "Copy SHA" })).toBeNull();
  });
});
