import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import type { SignatureInput } from "../ipc/RepoClient";
import { placeAnchored, type Placement } from "../lib/anchoredPosition";
import { formatPerson as label, parsePerson as typedPerson } from "../lib/people";
import styles from "./CommitBox.module.css";

/** How many authors the picker lists before you type. */
const SHOWN_UNFILTERED = 20;

/**
 * "Add co-author": a small popover listing the repository's recent authors (loaded each time it
 * opens), filtered as you type. A `Name <email>` typed into the filter can be added too.
 *
 * The popover is `position: fixed` and placed with `placeAnchored` (#141): below the button when
 * it fits, otherwise above, shifted to stay inside the window. It re-measures when it opens, when
 * its content changes (the authors load asynchronously), and on window resize and any scroll.
 *
 * With `anchor` it has no button of its own (#1003): it is open while mounted, placed by
 * `anchor.ref` (the commit box's "Add co-author…" menu item opens it), and closing calls
 * `anchor.onClose` and focuses `anchor.returnFocusTo`.
 */
export function CoAuthorPicker({
  load,
  exclude,
  onPick,
  anchor,
}: {
  load: () => Promise<SignatureInput[]>;
  /** Already chosen (matched by email, case-insensitively). */
  exclude: SignatureInput[];
  onPick: (person: SignatureInput) => void;
  anchor?: {
    ref: RefObject<HTMLElement | null>;
    onClose: () => void;
    returnFocusTo: RefObject<HTMLElement | null>;
  };
}) {
  const [openState, setOpen] = useState(false);
  const open = anchor !== undefined || openState;
  // `anchor` read through a ref, so an inline one doesn't reload the authors on every render.
  const anchorProp = useRef(anchor);
  useEffect(() => {
    anchorProp.current = anchor;
  });
  // Closes the popover: unmounted by its owner when anchored.
  const hide = useCallback(() => {
    if (anchorProp.current === undefined) setOpen(false);
    else anchorProp.current.onClose();
  }, []);
  const [authors, setAuthors] = useState<SignatureInput[] | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [filter, setFilter] = useState("");
  const [active, setActive] = useState(0);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const [placement, setPlacement] = useState<Placement | null>(null);
  const listId = useId();

  // The side it is on, preferred while it still fits, so filtering doesn't make it jump.
  const sideRef = useRef<Placement["side"] | undefined>(undefined);

  // What places the popover, and what gets focus back when it closes.
  const anchorElement = useCallback(() => (anchorProp.current?.ref ?? buttonRef).current, []);
  const returnFocus = useCallback(() => (anchorProp.current?.returnFocusTo ?? buttonRef).current?.focus({ preventScroll: true }), []);
  const place = useCallback(() => {
    const button = anchorElement();
    const popover = popoverRef.current;
    if (button === null || popover === null) return;
    const rect = button.getBoundingClientRect();
    // A fixed popover would follow a button scrolled out of view: close it instead.
    if (!isVisibleIn(rect, scrollingAncestor(button))) {
      sideRef.current = undefined;
      // Back to the button only from inside the picker: focus that moved on stays where it is.
      if (rootRef.current?.contains(document.activeElement) === true) returnFocus();
      hide();
      return;
    }
    // Measured uncapped: once placed, `maxHeight` shrinks the list, and the capped height would
    // always "fit" the side it was capped to. Restored before paint.
    const cap = popover.style.maxHeight;
    popover.style.maxHeight = "none";
    const size = { width: popover.offsetWidth, height: popover.scrollHeight };
    popover.style.maxHeight = cap;
    const next = placeAnchored(
      rect,
      size,
      { width: window.innerWidth, height: window.innerHeight },
      { prefer: sideRef.current },
    );
    sideRef.current = next.side;
    setPlacement((current) =>
      current !== null &&
      current.top === next.top &&
      current.left === next.left &&
      current.maxHeight === next.maxHeight &&
      current.side === next.side
        ? current
        : next,
    );
  }, [anchorElement, returnFocus, hide]);

  useEffect(() => {
    if (!open) return;
    // Capture: the diff pane (not the window) is what scrolls under the commit box.
    const options = { capture: true, passive: true } as const;
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, options);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, options);
    };
  }, [open, place]);

  useEffect(() => {
    if (!open) return;
    let ignore = false;
    Promise.resolve()
      .then(load)
      .then(
        (next) => {
          if (!ignore) setAuthors(next);
        },
        () => {
          if (!ignore) setLoadError(true);
        },
      );
    const onPointerDown = (event: MouseEvent) => {
      if (rootRef.current !== null && !rootRef.current.contains(event.target as Node)) hide();
    };
    document.addEventListener("mousedown", onPointerDown);
    return () => {
      ignore = true;
      document.removeEventListener("mousedown", onPointerDown);
    };
  }, [open, load, hide]);

  const close = () => {
    hide();
    returnFocus();
  };
  const excluded = new Set(exclude.map((p) => p.email.toLowerCase()));
  const needle = filter.trim().toLowerCase();
  const allMatches = (authors ?? []).filter(
    (p) => !excluded.has(p.email.toLowerCase()) && (needle === "" || label(p).toLowerCase().includes(needle)),
  );
  // The backend sends every author of the last 1,000 commits (#1283): the newest few until you type.
  const matches = needle === "" ? allMatches.slice(0, SHOWN_UNFILTERED) : allMatches;
  const typed = typedPerson(filter);
  const options =
    typed !== null && !excluded.has(typed.email.toLowerCase()) && !matches.some((p) => p.email.toLowerCase() === typed.email.toLowerCase())
      ? [...matches, typed]
      : matches;
  const activeIndex = Math.min(active, Math.max(options.length - 1, 0));

  // Measured before paint, so the popover never flashes at its unplaced position.
  useLayoutEffect(() => {
    if (open) place();
  }, [open, place, authors, options.length, loadError]);
  const pick = (person: SignatureInput) => {
    onPick(person);
    close();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (options.length === 0) return;
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActive((activeIndex + step + options.length) % options.length);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const person = options[activeIndex];
      if (person !== undefined) pick(person);
    }
  };

  return (
    <div className={styles.picker} ref={rootRef}>
      {anchor === undefined && (
      <button
        type="button"
        ref={buttonRef}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => {
          if (open) {
            setOpen(false);
            return;
          }
          setFilter("");
          setActive(0);
          setAuthors(null);
          setLoadError(false);
          setPlacement(null);
          sideRef.current = undefined;
          setOpen(true);
        }}
      >
        Add co-author
      </button>
      )}
      {open && (
        <div
          ref={popoverRef}
          className={styles.popover}
          data-side={placement?.side}
          style={
            placement === null
              ? { visibility: "hidden" }
              : { top: placement.top, left: placement.left, maxHeight: placement.maxHeight }
          }
        >
          <input
            type="text"
            aria-label="Filter authors"
            placeholder="Filter, or type Name <email>"
            spellCheck={false}
            // eslint-disable-next-line jsx-a11y/no-autofocus -- the popover just opened: its filter owns the keyboard
            autoFocus
            role="combobox"
            aria-expanded="true"
            aria-controls={listId}
            aria-activedescendant={options.length > 0 ? `${listId}-${activeIndex}` : undefined}
            value={filter}
            onChange={(event) => {
              setFilter(event.target.value);
              setActive(0);
            }}
            onKeyDown={onKeyDown}
          />
          {loadError ? (
            <p className={styles.pickerNote}>Couldn't load recent authors.</p>
          ) : authors === null ? (
            <p role="status" className={styles.pickerNote}>
              Loading…
            </p>
          ) : null}
          <ul id={listId} role="listbox" aria-label="Recent authors" className={styles.options}>
            {options.map((person, index) => (
              <li
                key={person.email.toLowerCase()}
                id={`${listId}-${index}`}
                role="option"
                aria-selected={index === activeIndex}
                className={styles.option}
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => pick(person)}
              >
                {label(person)}
              </li>
            ))}
          </ul>
          {matches.length < allMatches.length && (
            <p className={styles.pickerNote}>
              The newest {matches.length} of {allMatches.length} authors. Type to find the others.
            </p>
          )}
          {authors !== null && options.length === 0 && (
            <p className={styles.pickerNote}>{needle === "" ? "No other recent authors." : "No matching authors."}</p>
          )}
        </div>
      )}
    </div>
  );
}

/** The nearest ancestor that scrolls (where the commit box lives: the diff pane), if any. */
function scrollingAncestor(element: HTMLElement): HTMLElement | null {
  for (let parent = element.parentElement; parent !== null; parent = parent.parentElement) {
    const style = window.getComputedStyle(parent);
    if (/(auto|scroll)/.test(`${style.overflowY} ${style.overflowX}`)) return parent;
  }
  return null;
}

/**
 * True when `rect` overlaps the window and, if given, the scrolling container's box. A rect with
 * no size has no layout to judge (not rendered yet, or a test DOM) and counts as visible.
 */
function isVisibleIn(rect: DOMRect, container: HTMLElement | null): boolean {
  if (rect.width === 0 && rect.height === 0) return true;
  const overlaps = (box: { top: number; bottom: number; left: number; right: number }) =>
    rect.bottom > box.top && rect.top < box.bottom && rect.right > box.left && rect.left < box.right;
  if (!overlaps({ top: 0, left: 0, bottom: window.innerHeight, right: window.innerWidth })) return false;
  return container === null || overlaps(container.getBoundingClientRect());
}
