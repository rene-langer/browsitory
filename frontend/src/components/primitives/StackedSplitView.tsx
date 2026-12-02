import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";
import splitStyles from "./SplitView.module.css";
import styles from "./StackedSplitView.module.css";

const ARROW_KEY_STEP = 16;

function loadHeight(storageKey: string, defaultHeight: number, min: number, max: number): number {
  let stored: string | null = null;
  try {
    stored = localStorage.getItem(storageKey);
  } catch {
    // Blocked storage: the default height.
  }
  const parsed = Number.parseInt(stored ?? "", 10);
  if (Number.isNaN(parsed)) return defaultHeight;
  return Math.min(max, Math.max(min, parsed));
}

/**
 * A top pane of a set height, a draggable divider and a bottom pane that takes the rest: the
 * history above the diff when Preferences puts the commit details below the graph (#1263).
 * `SplitView` turned on its side, without its collapsing: the divider drags or steps with the
 * up and down arrow keys, and the height is saved under `storageKey`. The bottom pane scrolls
 * and pads as `SplitView`'s right pane does, so the diff pane looks the same in either layout.
 */
export function StackedSplitView({
  top,
  bottom,
  storageKey,
  defaultHeight,
  minHeight,
  maxHeight,
  label,
  topRegion,
  bottomRegion,
}: {
  top: ReactNode;
  bottom: ReactNode;
  storageKey: string;
  defaultHeight: number;
  minHeight: number;
  maxHeight: number;
  label: string;
  /** Names the panes as landmark regions, which F6 moves between (`data-pane`, #670). */
  topRegion: string;
  bottomRegion: string;
}) {
  const [height, setHeight] = useState(() => loadHeight(storageKey, defaultHeight, minHeight, maxHeight));
  const drag = useRef<{ startY: number; startHeight: number } | null>(null);
  const clamp = (next: number) => Math.min(maxHeight, Math.max(minHeight, next));

  const persist = (next: number) => {
    try {
      localStorage.setItem(storageKey, String(next));
    } catch {
      // Blocked storage: the height holds until the view unmounts.
    }
  };

  useEffect(() => {
    function handlePointerMove(event: PointerEvent) {
      if (drag.current === null) return;
      setHeight(Math.min(maxHeight, Math.max(minHeight, drag.current.startHeight + event.clientY - drag.current.startY)));
    }
    function handlePointerUp() {
      if (drag.current === null) return;
      drag.current = null;
      setHeight((current) => {
        try {
          localStorage.setItem(storageKey, String(current));
        } catch {
          // Blocked storage, as in `persist`.
        }
        return current;
      });
    }
    window.addEventListener("pointermove", handlePointerMove);
    window.addEventListener("pointerup", handlePointerUp);
    return () => {
      window.removeEventListener("pointermove", handlePointerMove);
      window.removeEventListener("pointerup", handlePointerUp);
    };
  }, [minHeight, maxHeight, storageKey]);

  function handlePointerDown(event: ReactPointerEvent) {
    drag.current = { startY: event.clientY, startHeight: height };
  }

  function handleKeyDown(event: ReactKeyboardEvent) {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const next = clamp(height + (event.key === "ArrowDown" ? ARROW_KEY_STEP : -ARROW_KEY_STEP));
    setHeight(next);
    persist(next);
  }

  return (
    <div className={styles.stacked}>
      <div
        className={styles.top}
        role="region"
        aria-label={topRegion}
        data-pane=""
        style={{ height: `${height}px` }}
      >
        {top}
      </div>
      <div
        className={styles.divider}
        role="separator"
        aria-orientation="horizontal"
        aria-label={label}
        aria-valuenow={height}
        aria-valuemin={minHeight}
        aria-valuemax={maxHeight}
        tabIndex={0}
        onPointerDown={handlePointerDown}
        onKeyDown={handleKeyDown}
      />
      <div className={styles.bottom} role="region" aria-label={bottomRegion} data-pane="">
        <div className={splitStyles.rightInner}>{bottom}</div>
      </div>
    </div>
  );
}
