import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ListRow } from "./ListRow";

describe("ListRow", () => {
  it("renders children and reflects the selected state", () => {
    render(
      <ul>
        <ListRow selected={true} onClick={vi.fn()}>
          row content
        </ListRow>
      </ul>,
    );
    const row = screen.getByText("row content").closest("li");
    expect(row).toHaveAttribute("aria-selected", "true");
  });

  it("omits aria-selected entirely when selected isn't passed", () => {
    render(
      <ul>
        <ListRow onClick={vi.fn()}>row content</ListRow>
      </ul>,
    );
    const row = screen.getByText("row content").closest("li");
    expect(row).not.toHaveAttribute("aria-selected");
  });

  it("calls onClick when clicked", () => {
    const onClick = vi.fn();
    render(
      <ul>
        <ListRow selected={false} onClick={onClick}>
          row content
        </ListRow>
      </ul>,
    );
    fireEvent.click(screen.getByText("row content"));
    expect(onClick).toHaveBeenCalledOnce();
  });

  it("calls onContextMenu when provided and right-clicked", () => {
    const onContextMenu = vi.fn();
    render(
      <ul>
        <ListRow selected={false} onClick={vi.fn()} onContextMenu={onContextMenu}>
          row content
        </ListRow>
      </ul>,
    );
    fireEvent.contextMenu(screen.getByText("row content"));
    expect(onContextMenu).toHaveBeenCalledOnce();
  });

  it("is a keyboard-operable button when onClick is given without a selection", () => {
    const onClick = vi.fn();
    render(
      <ul>
        <ListRow onClick={onClick}>row content</ListRow>
      </ul>,
    );
    const row = screen.getByRole("button", { name: "row content" });
    expect(row).toHaveAttribute("tabindex", "0");

    fireEvent.keyDown(row, { key: "Enter" });
    expect(onClick).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(row, { key: " " });
    expect(onClick).toHaveBeenCalledTimes(2);

    fireEvent.keyDown(row, { key: "a" });
    expect(onClick).toHaveBeenCalledTimes(2);
  });

  it("stays out of the tab order when the surrounding list owns selection", () => {
    render(
      <ul>
        <ListRow selected={false} onClick={vi.fn()}>
          row content
        </ListRow>
      </ul>,
    );
    const row = screen.getByText("row content").closest("li");
    expect(row).not.toHaveAttribute("tabindex");
  });

  it("gets role=\"option\" when the surrounding list owns selection, so aria-selected is valid ARIA", () => {
    render(
      <ul>
        <ListRow selected={false} onClick={vi.fn()}>
          row content
        </ListRow>
      </ul>,
    );
    const row = screen.getByText("row content").closest("li");
    expect(row).toHaveAttribute("role", "option");
  });

  it("does not get role=\"option\" in standalone (button) mode", () => {
    render(
      <ul>
        <ListRow onClick={vi.fn()}>row content</ListRow>
      </ul>,
    );
    const row = screen.getByText("row content").closest("li");
    expect(row).not.toHaveAttribute("role", "option");
  });

  it("gives a windowed list row its index and the row count, for a listitem or an option", () => {
    render(
      <ul>
        <ListRow rowIndex={11} setSize={3000}>plain row</ListRow>
        <ListRow rowIndex={12} setSize={3000} selected={false} onClick={vi.fn()}>
          option row
        </ListRow>
      </ul>,
    );
    for (const [text, position] of [["plain row", "12"], ["option row", "13"]]) {
      const row = screen.getByText(text).closest("li");
      expect(row).toHaveAttribute("data-row-index", `${Number(position) - 1}`);
      expect(row).toHaveAttribute("aria-posinset", position);
      expect(row).toHaveAttribute("aria-setsize", "3000");
    }
  });

  // #775: aria-posinset and aria-setsize aren't supported on role="button".
  it("gives a standalone (button) row only its index, not the set position ARIA", () => {
    render(
      <ul>
        <ListRow rowIndex={11} setSize={3000} onClick={vi.fn()}>
          button row
        </ListRow>
      </ul>,
    );
    const row = screen.getByText("button row").closest("li");
    expect(row).toHaveAttribute("data-row-index", "11");
    expect(row).not.toHaveAttribute("aria-posinset");
    expect(row).not.toHaveAttribute("aria-setsize");
  });

  it("applies a passed id to the row, for a container to reference via aria-activedescendant", () => {
    render(
      <ul>
        <ListRow id="row-3" selected={true} onClick={vi.fn()}>
          row content
        </ListRow>
      </ul>,
    );
    expect(document.getElementById("row-3")).toHaveTextContent("row content");
  });

  it("renders a plain non-interactive item when no onClick is given", () => {
    render(
      <ul>
        <ListRow>row content</ListRow>
      </ul>,
    );
    const row = screen.getByRole("listitem");
    expect(row).not.toHaveAttribute("tabindex");
    expect(row).not.toHaveAttribute("role");
    fireEvent.click(row);
  });

  it("applies a passed className alongside the row's own styling", () => {
    render(
      <ul>
        <ListRow selected={false} onClick={vi.fn()} className="commit-row">
          row content
        </ListRow>
      </ul>,
    );
    const row = screen.getByText("row content").closest("li");
    expect(row?.classList.contains("commit-row")).toBe(true);
    // The row's own CSS-module class must still be present alongside the passed-in one.
    expect(row?.className.trim().length).toBeGreaterThan("commit-row".length);
  });

  it("ignores Enter and Space bubbling from a nested control", () => {
    const onClick = vi.fn();
    const onDoubleClick = vi.fn();
    render(
      <ul>
        <ListRow onClick={onClick} onDoubleClick={onDoubleClick}>
          <button type="button">inner</button>
        </ListRow>
      </ul>,
    );
    const inner = screen.getByText("inner");
    fireEvent.keyDown(inner, { key: "Enter" });
    fireEvent.keyDown(inner, { key: " " });
    expect(onDoubleClick).not.toHaveBeenCalled();
    expect(onClick).not.toHaveBeenCalled();
  });
});

describe("ListRow onOpenMenu", () => {
  afterEach(() => vi.restoreAllMocks());

  function rect(left: number, top: number, width: number, height: number) {
    return {
      left,
      top,
      right: left + width,
      bottom: top + height,
      width,
      height,
      x: left,
      y: top,
      toJSON: () => ({}),
    } as DOMRect;
  }

  function renderRow(onOpenMenu = vi.fn(), selected?: boolean) {
    render(
      <ul>
        <ListRow onClick={vi.fn()} selected={selected} onOpenMenu={onOpenMenu}>
          row content <button>inner</button> <input aria-label="field" />
        </ListRow>
      </ul>,
    );
    return { onOpenMenu, row: screen.getByText(/row content/).closest("li") as HTMLElement };
  }

  it.each([[{ key: "ContextMenu" }], [{ key: "F10", shiftKey: true }]])("opens at the row's bottom-left on %j", (init) => {
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(rect(10, 20, 200, 22));
    const { onOpenMenu, row } = renderRow();
    const prevented = !fireEvent.keyDown(row, init);
    expect(prevented).toBe(true);
    expect(onOpenMenu).toHaveBeenCalledWith({ x: 10, y: 42 }, undefined);
  });

  it("opens from a key pressed on a nested button", () => {
    const { onOpenMenu } = renderRow();
    fireEvent.keyDown(screen.getByRole("button", { name: "inner" }), { key: "ContextMenu" });
    expect(onOpenMenu).toHaveBeenCalledTimes(1);
  });

  it("ignores the key inside a text field", () => {
    const { onOpenMenu } = renderRow();
    fireEvent.keyDown(screen.getByRole("textbox", { name: "field" }), { key: "F10", shiftKey: true });
    expect(onOpenMenu).not.toHaveBeenCalled();
  });

  it("opens at the pointer on right-click", () => {
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(rect(0, 0, 300, 30));
    const { onOpenMenu, row } = renderRow();
    const allowed = fireEvent.contextMenu(row, { clientX: 50, clientY: 12 });
    expect(allowed).toBe(false);
    expect(onOpenMenu).toHaveBeenCalledWith({ x: 50, y: 12 }, row);
  });

  it("advertises the menu keys, but is not itself a menu button (Enter activates the row)", () => {
    const { row } = renderRow();
    expect(row).not.toHaveAttribute("aria-haspopup");
    expect(row).toHaveAttribute("aria-keyshortcuts", "Shift+F10 ContextMenu");
  });

  it("passes the row as the trigger on right-click only (a key leaves focus where it is)", () => {
    const { onOpenMenu, row } = renderRow();
    fireEvent.contextMenu(row);
    expect(onOpenMenu).toHaveBeenLastCalledWith(expect.anything(), row);
    fireEvent.keyDown(row, { key: "ContextMenu" });
    expect(onOpenMenu).toHaveBeenLastCalledWith(expect.anything(), undefined);
  });

  it("leaves keys to the container on a container-owned row", () => {
    const { onOpenMenu, row } = renderRow(vi.fn(), false);
    expect(row).not.toHaveAttribute("aria-keyshortcuts");
    fireEvent.keyDown(row, { key: "ContextMenu" });
    expect(onOpenMenu).not.toHaveBeenCalled();
    fireEvent.contextMenu(row);
    expect(onOpenMenu).toHaveBeenCalledTimes(1);
  });

  it("still activates with Enter when it has a menu", () => {
    const onClick = vi.fn();
    render(
      <ul>
        <ListRow onClick={onClick} onOpenMenu={vi.fn()}>
          row
        </ListRow>
      </ul>,
    );
    fireEvent.keyDown(screen.getByRole("button", { name: "row" }), { key: "Enter" });
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});

// #355: a standalone row's own controls sit beside its button, never inside it (a button's
// children are presentational, so a nested control is neither announced nor its own name).
describe("ListRow leading and actions", () => {
  function renderRow({ onClick = vi.fn(), onOpenMenu = vi.fn(), onAction = vi.fn() } = {}) {
    render(
      <ul>
        <ListRow
          rowIndex={4}
          onClick={onClick}
          onOpenMenu={onOpenMenu}
          leading={<input type="checkbox" aria-label="Select v1" onClick={(event) => event.stopPropagation()} />}
          actions={
            <button
              type="button"
              onClick={(event) => {
                event.stopPropagation();
                onAction();
              }}
            >
              Actions for v1
            </button>
          }
        >
          <span>v1</span>
        </ListRow>
      </ul>,
    );
    const item = screen.getByRole("listitem");
    const rowButton = screen.getByRole("button", { name: "v1" });
    return { onClick, onOpenMenu, onAction, item, rowButton };
  }

  it("renders the leading control and the actions outside the row's button", () => {
    const { item, rowButton } = renderRow();
    expect(item).not.toHaveAttribute("role");
    expect(item).not.toHaveAttribute("tabindex");
    expect(item).toHaveAttribute("data-row-index", "4");
    expect(rowButton).toHaveAttribute("tabindex", "0");
    expect(rowButton).toHaveAttribute("aria-keyshortcuts", "Shift+F10 ContextMenu");
    expect(item).toContainElement(rowButton);
    expect(rowButton).not.toContainElement(screen.getByRole("button", { name: "Actions for v1" }));
    expect(rowButton).not.toContainElement(screen.getByRole("checkbox", { name: "Select v1" }));
    expect(item).toContainElement(screen.getByRole("button", { name: "Actions for v1" }));
    expect(item).toContainElement(screen.getByRole("checkbox", { name: "Select v1" }));
  });

  it("activates from the row's button by Enter or Space, and from a click anywhere on the row", () => {
    const { onClick, onAction, item, rowButton } = renderRow();
    fireEvent.keyDown(rowButton, { key: "Enter" });
    fireEvent.keyDown(rowButton, { key: " " });
    expect(onClick).toHaveBeenCalledTimes(2);
    fireEvent.click(item);
    expect(onClick).toHaveBeenCalledTimes(3);
    fireEvent.click(screen.getByRole("button", { name: "Actions for v1" }));
    expect(onAction).toHaveBeenCalledOnce();
    expect(onClick).toHaveBeenCalledTimes(3);
  });

  it("opens the menu from a key on the row's button or its actions, and right-click returns focus to the row's button", () => {
    const { onOpenMenu, item, rowButton } = renderRow();
    fireEvent.keyDown(rowButton, { key: "ContextMenu" });
    fireEvent.keyDown(screen.getByRole("button", { name: "Actions for v1" }), { key: "F10", shiftKey: true });
    expect(onOpenMenu).toHaveBeenCalledTimes(2);
    expect(onOpenMenu).toHaveBeenLastCalledWith(expect.anything(), undefined);
    fireEvent.contextMenu(item);
    expect(onOpenMenu).toHaveBeenLastCalledWith(expect.anything(), rowButton);
  });

  it("marks the row's button unavailable, not the list item", () => {
    render(
      <ul>
        <ListRow onClick={vi.fn()} disabled describedBy="why" actions={<button type="button">More</button>}>
          blocked
        </ListRow>
      </ul>,
    );
    expect(screen.getByRole("button", { name: "blocked" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("button", { name: "blocked" })).toHaveAttribute("aria-describedby", "why");
    expect(screen.getByRole("listitem")).not.toHaveAttribute("aria-disabled");
  });
});
