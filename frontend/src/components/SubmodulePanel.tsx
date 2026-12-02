import { useState, type KeyboardEvent } from "react";
import { MoreHorizontal, Package, Plus } from "lucide-react";
import type { SubmoduleInfo } from "../ipc/RepoClient";
import { NO_SUBMODULES, SUBMODULE_SECTION_ACTIONS } from "../lib/actions/submoduleActions";
import { isMenuKey, rectAnchor } from "../lib/menuKeys";
import { AccordionSection } from "./primitives/AccordionSection";
import { ContextMenu, type ContextMenuItem } from "./primitives/ContextMenu";
import { ListRow } from "./primitives/ListRow";
import { Toolbar } from "./primitives/Toolbar";
import styles from "./SubmodulePanel.module.css";
import { useRefocusRemovedRow } from "./useRefocusRemovedRow";

// `returnFocusTo`: the row's "…" for a pointer (WebKit focuses neither the row nor the button);
// `undefined` for a key, so `ContextMenu` returns focus to what had it (as TagPanel).
type SubmoduleMenu = { path: string; x: number; y: number; returnFocusTo?: HTMLElement };

/** Why a submodule has no folder to open yet (#445); `null` when it is checked out. */
function notOpenableReason(submodule: SubmoduleInfo): string | null {
  if (submodule.workdir !== null) return null;
  return submodule.initialized
    ? "Not checked out: update it to check it out first."
    : "Not initialized: initialize and update it to check it out first.";
}

/**
 * Each submodule recorded in `.gitmodules`, with Initialize / Update buttons and a row menu
 * (the "…" button, right-click, or the Menu key / Shift+F10 on the row's buttons): Open in new
 * tab, which opens the checked-out submodule as a repository tab of its own, like a worktree
 * (#445), then Initialize (until it is) and Update. The header's + opens Add submodule (#1258),
 * its "…" the actions on every submodule, plain or recursive (#1262).
 */
export function SubmodulePanel({
  submodules,
  onInit,
  onUpdate,
  onOpenInNewTab,
  onOpenAddSubmodule,
  onSync,
  onInitAll,
  onUpdateAll,
  operationDisabled,
  operationDisabledReason,
  revealRequest,
}: {
  submodules: SubmoduleInfo[];
  onInit: (path: string) => Promise<void>;
  onUpdate: (path: string, recursive: boolean) => Promise<void>;
  /** Opens a repository tab at the submodule's folder (`SubmoduleInfo.workdir`). */
  onOpenInNewTab: (workdir: string) => void;
  onOpenAddSubmodule: () => void;
  onSync: (recursive: boolean) => Promise<void>;
  onInitAll: (recursive: boolean) => Promise<void>;
  onUpdateAll: (recursive: boolean) => Promise<void>;
  operationDisabled: boolean;
  // Human-readable reason `operationDisabled` is true, shown as a `title` on the menu items it
  // disables (issue #31/UX-003). `null` when nothing is blocking.
  operationDisabledReason: string | null;
  /** Expands and scrolls to the section (`useSidebarReveal`, #494). */
  revealRequest?: number;
}) {
  const [recursive, setRecursive] = useState(false);
  const [pendingPath, setPendingPath] = useState<string | null>(null);
  const [menu, setMenu] = useState<SubmoduleMenu | null>(null);
  const [sectionMenu, setSectionMenu] = useState<{ x: number; y: number; returnFocusTo: HTMLElement } | null>(null);
  const [listElement, setListElement] = useState<HTMLUListElement | null>(null);
  // A submodule a refresh removed while its menu was open (#1141).
  useRefocusRemovedRow({ list: listElement, watching: [menu?.path] });

  // The menu acts on the submodule it was opened for; a refresh that removed it closes the menu.
  const menuSubmodule = menu === null ? undefined : submodules.find((submodule) => submodule.path === menu.path);
  if (menu !== null && menuSubmodule === undefined) setMenu(null);

  const runMutation = async (path: string, mutation: () => Promise<void>) => {
    setPendingPath(path);
    try {
      await mutation();
    } finally {
      setPendingPath(null);
    }
  };

  // The row has no click action of its own, so the Menu key and Shift+F10 open its menu from
  // its buttons.
  const openFromKey = (event: KeyboardEvent<HTMLElement>, path: string) => {
    if (!isMenuKey(event)) return;
    event.preventDefault();
    const row = event.currentTarget.closest("li");
    setMenu({ path, ...rectAnchor(row ?? event.currentTarget) });
  };

  const menuItems = (submodule: SubmoduleInfo): ContextMenuItem[] => {
    const rowDisabled = operationDisabled || pendingPath === submodule.path;
    const busyTitle = operationDisabled ? (operationDisabledReason ?? undefined) : undefined;
    const notOpenable = notOpenableReason(submodule);
    const workdir = submodule.workdir;
    const items: ContextMenuItem[] = [
      {
        label: "Open in new tab",
        onSelect: () => {
          if (workdir !== null) onOpenInNewTab(workdir);
        },
        disabled: notOpenable !== null || operationDisabled,
        title: notOpenable ?? busyTitle,
      },
    ];
    if (!submodule.initialized) {
      items.push({
        label: "Initialize",
        onSelect: () => void runMutation(submodule.path, () => onInit(submodule.path)),
        disabled: rowDisabled,
        title: busyTitle,
      });
    }
    items.push({
      label: "Update",
      onSelect: () => void runMutation(submodule.path, () => onUpdate(submodule.path, recursive)),
      disabled: rowDisabled,
      title: busyTitle,
    });
    return items;
  };

  const handlers = { sync: onSync, initAll: onInitAll, updateAll: onUpdateAll };
  const sectionReason = operationDisabled ? operationDisabledReason : submodules.length === 0 ? NO_SUBMODULES : null;
  const sectionItems: ContextMenuItem[] = SUBMODULE_SECTION_ACTIONS.map((action) => ({
    label: action.label,
    onSelect: () => void handlers[action.kind](action.recursive),
    disabled: operationDisabled || submodules.length === 0,
    title: sectionReason ?? undefined,
    group: action.kind,
  }));

  return (
    <AccordionSection
      title="Submodules"
      storageKey="sidebar-submodules"
      icon={Package}
      count={submodules.length}
      revealRequest={revealRequest}
      actions={
        <>
          <button
            type="button"
            className={styles.headerButton}
            aria-label="Add submodule…"
            title="Add submodule…"
            onClick={onOpenAddSubmodule}
          >
            <Plus size={14} aria-hidden="true" />
          </button>
          <button
            type="button"
            className={styles.headerButton}
            aria-label="Submodule actions"
            title="Submodule actions"
            aria-haspopup="menu"
            aria-expanded={sectionMenu !== null}
            data-menu-key="submodule-section"
            onClick={(event) => {
              const trigger = event.currentTarget;
              setSectionMenu(sectionMenu === null ? { ...rectAnchor(trigger), returnFocusTo: trigger } : null);
            }}
          >
            <MoreHorizontal size={14} aria-hidden="true" />
          </button>
        </>
      }
    >
      {submodules.length === 0 ? (
        // No Update recursively without anything to update (#1026).
        <p className={styles.empty}>
          No submodules. A submodule shows here once the repository&apos;s .gitmodules file records it.
        </p>
      ) : (
        <>
        <label className={styles.recursive}>
          <input
            type="checkbox"
            checked={recursive}
            disabled={operationDisabled}
            onChange={(event) => setRecursive(event.target.checked)}
          />
          Update recursively
        </label>
        <ul ref={setListElement} className={styles.list} aria-label="Submodules">
          {submodules.map((submodule) => {
            const rowDisabled = operationDisabled || pendingPath === submodule.path;

            return (
              <ListRow
                key={submodule.path}
                onOpenMenu={(anchor, trigger) =>
                  setMenu({
                    path: submodule.path,
                    ...anchor,
                    returnFocusTo: trigger?.querySelector<HTMLElement>('button[aria-haspopup="menu"]') ?? undefined,
                  })
                }
              >
                <Package size={14} aria-hidden="true" className={styles.rowIcon} />
                <strong>{submodule.path}</strong>
                <span>{submodule.url ?? "No URL configured"}</span>
                <span>{submodule.gitlinkId ?? "No recorded gitlink"}</span>
                <span>{submodule.initialized ? "Initialized" : "Not initialized"}</span>
                {submodule.headId !== null && <span>{submodule.headId}</span>}
                <Toolbar>
                  <button
                    type="button"
                    disabled={rowDisabled}
                    aria-keyshortcuts="Shift+F10 ContextMenu"
                    onKeyDown={(event) => openFromKey(event, submodule.path)}
                    onClick={() => void runMutation(submodule.path, () => onInit(submodule.path))}
                  >
                    Initialize {submodule.path}
                  </button>
                  <button
                    type="button"
                    disabled={rowDisabled}
                    aria-keyshortcuts="Shift+F10 ContextMenu"
                    onKeyDown={(event) => openFromKey(event, submodule.path)}
                    onClick={() => void runMutation(submodule.path, () => onUpdate(submodule.path, recursive))}
                  >
                    Update {submodule.path}
                  </button>
                </Toolbar>
                <button
                  type="button"
                  className={styles.iconButton}
                  aria-label={`Actions for ${submodule.path}`}
                  aria-haspopup="menu"
                  aria-expanded={menu?.path === submodule.path}
                  aria-keyshortcuts="Shift+F10 ContextMenu"
                  data-menu-key={submodule.path}
                  onKeyDown={(event) => openFromKey(event, submodule.path)}
                  onClick={(event) => {
                    const trigger = event.currentTarget;
                    if (menu?.path === submodule.path) {
                      // A second click closes it; focus stays on the button.
                      trigger.focus({ preventScroll: true });
                      setMenu(null);
                    } else {
                      setMenu({ path: submodule.path, ...rectAnchor(trigger), returnFocusTo: trigger });
                    }
                  }}
                >
                  <MoreHorizontal size={14} aria-hidden="true" />
                </button>
              </ListRow>
            );
          })}
        </ul>
        </>
      )}
      {menu !== null && menuSubmodule !== undefined && (
        <ContextMenu
          key={menuSubmodule.path}
          x={menu.x}
          y={menu.y}
          returnFocusTo={menu.returnFocusTo}
          isTrigger={(button) => button.getAttribute("data-menu-key") === menuSubmodule.path}
          onClose={() => setMenu(null)}
          items={menuItems(menuSubmodule)}
        />
      )}
      {sectionMenu !== null && (
        <ContextMenu
          x={sectionMenu.x}
          y={sectionMenu.y}
          returnFocusTo={sectionMenu.returnFocusTo}
          isTrigger={(button) => button.getAttribute("data-menu-key") === "submodule-section"}
          onClose={() => setSectionMenu(null)}
          items={sectionItems}
        />
      )}
    </AccordionSection>
  );
}
