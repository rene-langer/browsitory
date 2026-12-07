import type { KeyboardEvent, RefObject } from "react";
import { ChevronDown, ChevronUp, X } from "lucide-react";
import styles from "./FindBar.module.css";

/**
 * The find bar at the top of a pane (#1345, `FindScope`), in the look of the commit search's
 * `SearchMatchBar`: the text field, Match case, the match count (a status region, so a screen
 * reader hears "3 of 17"), Previous and Next, and ×. In the field Enter / Shift+Enter and
 * F3 / Shift+F3 move between the matches and Escape closes the bar.
 */
export function FindBar({
  inputRef,
  query,
  matchCase,
  status,
  hasMatches,
  onQueryChange,
  onToggleMatchCase,
  onStep,
  onClose,
}: {
  inputRef: RefObject<HTMLInputElement | null>;
  query: string;
  matchCase: boolean;
  status: string;
  hasMatches: boolean;
  onQueryChange: (query: string) => void;
  onToggleMatchCase: () => void;
  onStep: (delta: 1 | -1) => void;
  onClose: () => void;
}) {
  const handleKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter" || event.key === "F3") {
      event.preventDefault();
      onStep(event.shiftKey ? -1 : 1);
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }
  };
  return (
    <div
      className={styles.bar}
      role="search"
      aria-label="Find"
      data-find-bar=""
      onKeyDown={(event) => {
        // Escape from Match case or a button closes the bar too, and never the pane behind it.
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
    >
      <input
        ref={inputRef}
        type="search"
        className={styles.field}
        aria-label="Find"
        placeholder="Find"
        aria-keyshortcuts="Enter Shift+Enter F3 Shift+F3 Escape"
        autoComplete="off"
        spellCheck={false}
        value={query}
        onChange={(event) => onQueryChange(event.target.value)}
        onKeyDown={handleKeyDown}
      />
      <button
        type="button"
        className={styles.toggle}
        aria-pressed={matchCase}
        aria-label="Match case"
        title="Match case"
        onClick={onToggleMatchCase}
      >
        Aa
      </button>
      <span className={styles.count} role="status">
        {status}
      </span>
      <button
        type="button"
        className={styles.iconButton}
        aria-label="Previous match"
        title="Previous match (Shift+Enter, Shift+F3)"
        aria-keyshortcuts="Shift+F3"
        disabled={!hasMatches}
        onClick={() => onStep(-1)}
      >
        <ChevronUp size={14} aria-hidden="true" />
      </button>
      <button
        type="button"
        className={styles.iconButton}
        aria-label="Next match"
        title="Next match (Enter, F3)"
        aria-keyshortcuts="F3"
        disabled={!hasMatches}
        onClick={() => onStep(1)}
      >
        <ChevronDown size={14} aria-hidden="true" />
      </button>
      <button type="button" className={styles.iconButton} aria-label="Close find" title="Close (Escape)" onClick={onClose}>
        <X size={14} aria-hidden="true" />
      </button>
    </div>
  );
}
