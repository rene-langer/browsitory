import { useRef, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode } from "react";
import { isMenuKey, menuAnchor, rectAnchor } from "../../lib/menuKeys";
import styles from "./ListRow.module.css";

type MenuAnchor = { x: number; y: number };

// `onContextMenu` (the raw event) and `onOpenMenu` (an anchor, keyboard included) are exclusive.
type MenuProps =
  | { onContextMenu?: (event: MouseEvent) => void; onOpenMenu?: never }
  | {
      /**
       * `trigger` is the row for a right-click, where focus should return when the menu closes
       * (WebKit does not focus on right-click); `undefined` for a key, which leaves focus where
       * it already is (the row or one of its buttons).
       */
      onOpenMenu?: (anchor: MenuAnchor, trigger: HTMLElement | undefined) => void;
      onContextMenu?: never;
    };

/**
 * A row inside a list. Which interaction semantics it renders is decided entirely by the props
 * it is given, so a consumer can never accidentally get an affordance it doesn't implement:
 *
 * - **No `onClick`** — a plain, non-interactive `<li>`: no pointer cursor, no hover tint, no
 *   role. Used by lists whose rows are just containers for their own controls (RebasePlanner's
 *   plan rows, ReflogPanel's entries), which previously had to pass a no-op `onClick` and then
 *   undo the clickable styling in their own CSS module.
 * - **`onClick` without `selected`** — a standalone activatable row, i.e. a real control:
 *   `role="button"`, `tabIndex={0}`, an Enter/Space key handler and a visible focus ring, so it
 *   behaves and is announced exactly like the `<button>` it replaces (RepoPicker's recent
 *   repositories).
 * - **`onClick` with `selected`** — a row in a list whose *container* owns selection and
 *   keyboard navigation (CommitGraph's `<ul tabIndex={0}>` with arrow/j/k keys). The row stays
 *   out of the tab order on purpose: a thousand-commit history must not become a thousand tab
 *   stops, and the container is the single tab stop that moves the selection. Gets
 *   `role="option"` so `aria-selected` is valid ARIA (it's otherwise meaningless on a plain
 *   `listitem`) — the container must carry a matching `role="listbox"` for this to form a
 *   complete pattern.
 *
 * ## Interactive controls inside a `role="option"` row
 *
 * ARIA's listbox/option pattern expects an option's children to be content (text, graphics)
 * that contributes to the option's accessible name — not independent widgets. Nested `<button>`s
 * stay clickable and Tab-reachable, but assistive tech arrowing through the listbox does not
 * reliably announce or reach them. `CommitGraph` never hit this (its rows are text and graphics
 * only); `DiffPane`'s file rows, which carry Blame/Stage/Unstage buttons, are the first.
 *
 * The decision there — and the one to copy — was **not** to change this primitive, and not to
 * lift the controls out of the row (a sibling of an `<li>` inside a `<ul>` has to be another
 * `<li>`, which breaks the list semantics this pattern depends on). Instead the row's controls
 * stay as the mouse/direct-Tab affordance they already are, and the *container* gains a key
 * binding for the same action on the selected row — `s` to stage/unstage in `DiffPane`,
 * alongside the `j`/`k`/arrow navigation the container already owns (advertised with
 * `aria-keyshortcuts`). The container is the single tab stop, so that keeps the whole flow
 * keyboard-reachable without inventing a second focus model inside each row.
 *
 * ## Controls of a standalone row: `leading` and `actions`
 *
 * A button's children are presentational: a control nested in a `role="button"` row is not
 * announced as its own widget, and its label becomes part of the row's name (#355). So a
 * standalone row that has controls of its own (a checkbox, a "…" menu button) passes them as
 * `leading` (before the content) and `actions` (after it). The row is then a plain `<li>` that
 * keeps the pointer behaviour (a click anywhere on it activates, a right-click opens its menu),
 * and its content is a `role="button"` element beside those controls, the row's Tab stop.
 * Never nest a control in a standalone row's `children`.
 *
 * ## Context menus: `onOpenMenu`
 *
 * A row with a context menu passes `onOpenMenu` (instead of `onContextMenu`) and gets an anchor
 * to open it at: the pointer for a right-click, the row's bottom-left corner for a keyboard-
 * generated `contextmenu` (see `menuAnchor`). A standalone row also opens it from the Menu key
 * or Shift+F10, pressed on the row or on one of its nested buttons (not inside a text field,
 * e.g. an inline rename input), and advertises that with `aria-keyshortcuts`. Container-owned
 * rows only get the right-click: their container owns the keys (as `CommitGraph` does).
 */
export function ListRow({
  id,
  selected,
  onClick,
  onDoubleClick,
  onContextMenu,
  onOpenMenu,
  onMouseEnter,
  onMouseLeave,
  onPointerDown,
  className: className_,
  "data-commit-id": dataCommitId,
  rowIndex,
  setSize,
  disabled,
  describedBy,
  dropTarget,
  dragging,
  leading,
  actions,
  children,
}: {
  id?: string;
  selected?: boolean;
  onClick?: (event?: MouseEvent) => void;
  // Standalone rows only (see below) — a row whose container owns selection has no use for a
  // second, "activate" action distinct from `onClick`.
  onDoubleClick?: (event?: MouseEvent) => void;
  onMouseEnter?: () => void;
  onMouseLeave?: () => void;
  /** Where a row starts a `usePointerDrag` drag (#744). */
  onPointerDown?: (event: PointerEvent<HTMLLIElement>) => void;
  className?: string;
  // Lets the command palette find a commit row to open its context menu.
  "data-commit-id"?: string;
  /**
   * A row of a windowed list (#685): its index among all rows (`data-row-index`, and
   * `aria-posinset` counted from 1) and the number of rows (`aria-setsize`), so assistive
   * technology still announces "12 of 3000" although only the visible rows exist. A standalone
   * (button) row gets only `data-row-index`: ARIA doesn't support the other two on a button.
   */
  rowIndex?: number;
  setSize?: number;
  /** `aria-disabled`: shown, and reachable, but its action can't run (the palette's, #644). */
  disabled?: boolean;
  /** `aria-describedby`, e.g. the visible reason a disabled row can't run. */
  describedBy?: string;
  /**
   * Makes the row a drop target of a `usePointerDrag` drag (#744): `dropTargetProps(scope, key)`,
   * plus `data-drop-position` while a drag hovers it and says where the drop would land.
   */
  dropTarget?: { scope: string; key: string; position?: "before" | "after" | "on" | "refused" };
  /** `data-dragging`: this row is the one being dragged, for its styling. */
  dragging?: boolean;
  /** A standalone row's controls before its content, kept outside its button (#355). */
  leading?: ReactNode;
  /** A standalone row's controls after its content (its "…"), kept outside its button (#355). */
  actions?: ReactNode;
  children: ReactNode;
} & MenuProps) {
  const interactive = onClick !== undefined;
  // `selected` present means the surrounding list tracks a selection and therefore already
  // handles keyboard navigation itself — see the doc comment above.
  const standalone = interactive && selected === undefined;
  const containerOwnsSelection = interactive && selected !== undefined;
  // A standalone row with controls of its own: its button is an element beside them.
  const split = standalone && (leading !== undefined || actions !== undefined);
  const rowButton = useRef<HTMLSpanElement>(null);

  const handleKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (onOpenMenu !== undefined && isMenuKey(event)) {
      // The row's nested buttons (swatch, "…") open the row's menu too; text fields keep the key.
      if ((event.target as HTMLElement).closest("input, textarea, select") !== null) return;
      event.preventDefault();
      onOpenMenu(rectAnchor(event.currentTarget as HTMLElement), undefined);
      return;
    }
    if (onClick === undefined) return;
    // Keys bubbling from nested controls (swatch toggle, "..." button) belong to those controls.
    const button = split ? rowButton.current : event.currentTarget;
    if (event.target !== button) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      // Mirrors mouse behavior for a row with a distinct double-click "activate" action (e.g. a
      // tree row where a single click only selects): Enter activates rather than merely
      // selecting, since a keyboard user has no way to "double-press" Enter.
      if (onDoubleClick !== undefined) onDoubleClick();
      else onClick();
    }
  };

  const className = [styles.row, interactive ? styles.interactive : null, split ? styles.split : null, className_]
    .filter((part) => part !== null && part !== undefined && part !== "")
    .join(" ");
  const keyShortcuts = onOpenMenu !== undefined && standalone ? "Shift+F10 ContextMenu" : undefined;

  return (
    // A split row has no role of its own: its inner role="button" span is the keyboard's stop.
    // eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
    <li
      id={id}
      data-commit-id={dataCommitId}
      data-row-index={rowIndex}
      data-drop-scope={dropTarget?.scope}
      data-drop-key={dropTarget?.key}
      data-drop-position={dropTarget?.position}
      data-dragging={dragging === true ? true : undefined}
      // Not supported on role="button" (#775): a standalone row keeps only its index.
      aria-posinset={rowIndex === undefined || standalone ? undefined : rowIndex + 1}
      aria-setsize={standalone ? undefined : setSize}
      className={className}
      role={split ? undefined : standalone ? "button" : containerOwnsSelection ? "option" : undefined}
      tabIndex={standalone && !split ? 0 : undefined}
      aria-selected={selected}
      aria-disabled={disabled === true && !split ? true : undefined}
      aria-describedby={split ? undefined : describedBy}
      aria-keyshortcuts={split ? undefined : keyShortcuts}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
      onKeyDown={standalone ? handleKeyDown : undefined}
      onContextMenu={
        onOpenMenu !== undefined
          ? (event) => {
              event.preventDefault();
              // Focus goes back to the row's Tab stop: its button in a split row.
              const trigger = split ? (rowButton.current ?? undefined) : event.currentTarget;
              onOpenMenu(menuAnchor(event, event.currentTarget), trigger);
            }
          : onContextMenu
      }
      onMouseEnter={onMouseEnter}
      onMouseLeave={onMouseLeave}
      onPointerDown={onPointerDown}
    >
      {split ? (
        <>
          {leading}
          <span
            ref={rowButton}
            role="button"
            tabIndex={0}
            className={styles.rowButton}
            aria-disabled={disabled === true ? true : undefined}
            aria-describedby={describedBy}
            aria-keyshortcuts={keyShortcuts}
          >
            {children}
          </span>
          {actions}
        </>
      ) : (
        <>
          {leading}
          {children}
          {actions}
        </>
      )}
    </li>
  );
}
