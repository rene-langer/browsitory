import { useMemo, useState, type KeyboardEvent } from "react";
import { MoreHorizontal, Plus, Tag } from "lucide-react";
import type { RemoteInfo, TagInfo } from "../ipc/RepoClient";
import { isMenuKey, rectAnchor } from "../lib/menuKeys";
import { tagTitle } from "../lib/tagTitle";
import { sortTags, useTagOrder, type TagOrder } from "../lib/tagSort";
import { useDateFormat } from "../state/useDateFormat";
import { useCopyToClipboard } from "../state/useCopyToClipboard";
import { AccordionSection } from "./primitives/AccordionSection";
import { ConfirmDialog } from "./primitives/ConfirmDialog";
import { ContextMenu } from "./primitives/ContextMenu";
import { ListRow } from "./primitives/ListRow";
import { ReasonButton } from "./primitives/ReasonButton";
import { tagMenuItems } from "./tagMenuItems";
import styles from "./TagPanel.module.css";
import type { UserCommand } from "../ipc/RepoClient";
import { NO_SELECTION, userCommandMenuItems, type RunUserCommand } from "../lib/userCommands";
import { useUserCommandsContext } from "../state/userCommandsContext";
import { DeleteTagMessage } from "./DeleteTagMessage";
import { useRefocusRemovedRow } from "./useRefocusRemovedRow";
import { useVirtualRows } from "./useVirtualRows";

// `returnFocusTo`: the row's "…" for a pointer (WebKit focuses neither the row nor the button);
// `undefined` for a key, so `ContextMenu` returns focus to what had it (as StashPanel).
type TagMenu = { name: string; x: number; y: number; returnFocusTo?: HTMLElement };

/**
 * The list of every local tag: one line per tag (push-selection checkbox, name, kind), its
 * actions in a menu (the "…" button, right-click, or the Menu key / Shift+F10 on the row's
 * checkbox or "…"), the same items as the tag badge menu in the graph (`tagMenuItems`), which
 * pushes one tag. Above the list a name filter and "Select all" (the tags the filter shows);
 * ticking tags shows a selection bar below it that pushes them (#674). Pushing every tag is the
 * palette's "Push all tags to <remote>". Tags are created from the graph
 * (a commit's "Create tag…"), the palette or the header's "+" ("Create tag at HEAD…", #649).
 * Clicking a row (or Enter / Space on it) selects the tag's commit in the graph, like the
 * palette's "Go to tag…" (#441). Only the rows in view render (#1069), as in the Stashes section.
 * "Sort tags" (#1351) orders them by name, version or date, remembered per repository; its
 * default keeps the backend's order, which follows `tag.sort`.
 */
export function TagPanel({
  repoPath,
  tags,
  remotes,
  onDelete,
  onDeleteFromRemote,
  onPush,
  onPushTag,
  onBranchFromCommit,
  onCheckoutCommit,
  onCompareTag,
  onMergeTag,
  currentBranch = null,
  onExportArchive,
  onGoToTag,
  pushDisabled,
  operationDisabledReason,
  revealRequest,
  onCreateTagAtHead,
  userCommands: userCommandsProp,
  onRunUserCommand: onRunUserCommandProp,
}: {
  /** Where the chosen sort order is remembered (#1351). */
  repoPath?: string;
  /** The user commands (#895); those set for tags close the tag menu. */
  userCommands?: UserCommand[];
  onRunUserCommand?: RunUserCommand;
  tags: TagInfo[];
  remotes: RemoteInfo[];
  onDelete: (name: string) => Promise<void>;
  /** Opens the "Delete from remote" dialog for that tag. */
  onDeleteFromRemote: (name: string) => void;
  /** Push the selected tags (`names`); `[]` would push all of them. */
  onPush: (remoteName: string, names: string[]) => Promise<void>;
  /** A row menu's "Push <tag> to <remote>". */
  onPushTag: (remoteName: string, name: string) => void;
  onBranchFromCommit: (commitId: string) => void;
  onCheckoutCommit: (commitId: string) => void;
  /** A row menu's "Compare with current branch" (#119): `refs/tags/<name>` and the name. */
  onCompareTag?: (refName: string, label: string) => void;
  /** Opens the merge dialog for a tag, `refs/tags/<name>` (#1393). */
  onMergeTag?: (refName: string) => void;
  /** "Export as archive…" (#1303) of a tag's commit. */
  onExportArchive?: (commitId: string, tag: string) => void;
  /** The checked-out branch, `null` on a detached HEAD (the compare item's label). */
  currentBranch?: string | null;
  /** Selects and scrolls to the tag's commit in the graph (#441). */
  onGoToTag: (tag: TagInfo) => void;
  pushDisabled: boolean;
  // Human-readable reason `pushDisabled` is true, shown as a `title` on the buttons it disables
  // (issue #31/UX-003). `null` when nothing is blocking.
  operationDisabledReason: string | null;
  /** Expands and scrolls to the section (`useSidebarReveal`, #494). */
  revealRequest?: number;
  /** Opens "Create tag" at HEAD (#649); omitted (no HEAD commit yet), no "+" button. */
  onCreateTagAtHead?: () => void;
}) {
  const userCommandsApi = useUserCommandsContext();
  const userCommands = userCommandsProp ?? userCommandsApi?.commands ?? [];
  const onRunUserCommand = onRunUserCommandProp ?? userCommandsApi?.run;
  const dateFormat = useDateFormat();
  const [remoteName, setRemoteName] = useState(remotes[0]?.name ?? "");
  // A set, in the order ticked: with thousands of tags, "Select all" and each row's checkbox
  // look names up in it (#1069).
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set());
  const [filter, setFilter] = useState("");
  const [order, setOrder] = useTagOrder(repoPath);
  const [previousRemotes, setPreviousRemotes] = useState(remotes);
  const [previousTags, setPreviousTags] = useState(tags);
  const [deleteConfirmation, setDeleteConfirmation] = useState<string | null>(null);
  const [menu, setMenu] = useState<TagMenu | null>(null);
  const [listElement, setListElement] = useState<HTMLUListElement | null>(null);
  const copyToClipboard = useCopyToClipboard();
  // A deleted tag (#1141), or one a refresh removed while its menu was open.
  useRefocusRemovedRow({ list: listElement, watching: [deleteConfirmation, menu?.name] });

  if (previousRemotes !== remotes) {
    setPreviousRemotes(remotes);
    if (!remotes.some((remote) => remote.name === remoteName)) {
      setRemoteName(remotes[0]?.name ?? "");
    }
  }

  if (previousTags !== tags) {
    setPreviousTags(tags);
    const names = new Set(tags.map((tag) => tag.name));
    setSelected(new Set([...selected].filter((name) => names.has(name))));
  }

  // The menu acts on the tag it was opened for; a refresh that removed it closes the menu.
  const menuTag = menu === null ? undefined : tags.find((tag) => tag.name === menu.name);
  if (menu !== null && menuTag === undefined) setMenu(null);

  const toggleTag = (tagName: string) => {
    setSelected((current) => {
      const next = new Set(current);
      if (!next.delete(tagName)) next.add(tagName);
      return next;
    });
  };

  // The row (a focus stop) and its "…" get the Menu key and Shift+F10 from `ListRow`, which
  // leaves them to a text field or checkbox: the checkbox opens the menu itself.
  const openFromKey = (event: KeyboardEvent<HTMLElement>, name: string) => {
    if (!isMenuKey(event)) return;
    event.preventDefault();
    const row = event.currentTarget.closest("li");
    setMenu({ name, ...rectAnchor(row ?? event.currentTarget) });
  };

  // Sorted once per refresh or choice, not per keystroke in the filter.
  const sorted = useMemo(() => sortTags(tags, order), [tags, order]);
  const needle = filter.trim().toLowerCase();
  const shown = needle === "" ? sorted : sorted.filter((tag) => tag.name.toLowerCase().includes(needle));
  const disabledTitle = pushDisabled ? (operationDisabledReason ?? undefined) : undefined;
  const shownSelected = shown.filter((tag) => selected.has(tag.name)).length;
  const allShownSelected = shown.length > 0 && shownSelected === shown.length;
  const toggleAllShown = () => {
    setSelected((current) => {
      const next = new Set(current);
      for (const tag of shown) {
        if (allShownSelected) next.delete(tag.name);
        else next.add(tag.name);
      }
      return next;
    });
  };
  const virtual = useVirtualRows(listElement, shown.length);
  const pushReason = pushDisabled
    ? (operationDisabledReason ?? "Another operation is in progress.")
    : remoteName === ""
      ? "Add a remote to push tags to."
      : null;

  return (
    <AccordionSection
      title="Tags"
      storageKey="sidebar-tags"
      icon={Tag}
      count={tags.length}
      revealRequest={revealRequest}
      actions={
      onCreateTagAtHead === undefined ? undefined : (
        <button
          type="button"
          className={styles.headerButton}
          aria-label="Create tag at HEAD…"
          title="Create tag at HEAD…"
          onClick={onCreateTagAtHead}
        >
          <Plus size={14} aria-hidden="true" />
        </button>
      )
      }
    >
      {tags.length === 0 ? (
        <p className={styles.empty}>
          No local tags. To tag a commit, choose Create tag… in its menu in the graph, or + above for a tag at HEAD.
        </p>
      ) : (
        <>
          <div className={styles.controls}>
            <label className={`${styles.label} ${styles.filter}`}>
              Filter tags
              <input
                type="search"
                value={filter}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => setFilter(event.target.value)}
              />
            </label>
            <label className={styles.label}>
              Sort tags
              <select
                value={order ?? ""}
                title="Default order: by name, or as the repository's tag.sort sets it"
                onChange={(event) => setOrder(event.target.value === "" ? null : (event.target.value as TagOrder))}
              >
                <option value="">Default order</option>
                <option value="name">Name</option>
                <option value="version">Version, newest first</option>
                <option value="date">Date, newest first</option>
              </select>
            </label>
          </div>
          {shown.length === 0 ? (
            <p className={styles.empty}>No tags match “{filter.trim()}”.</p>
          ) : (
            <>
              <label className={styles.selectAll}>
                <input
                  type="checkbox"
                  className={styles.select}
                  checked={allShownSelected}
                  ref={(element) => {
                    if (element !== null) element.indeterminate = shownSelected > 0 && !allShownSelected;
                  }}
                  onChange={toggleAllShown}
                />
                {needle === "" ? "Select all" : "Select all shown"}
              </label>
              <ul
                ref={setListElement}
                className={styles.list}
                aria-label="Tags"
                style={virtual.windowed ? { paddingTop: virtual.padTop, paddingBottom: virtual.padBottom } : undefined}
              >
                {shown.slice(virtual.start, virtual.end).map((tag, offset) => (
                  <ListRow
                    key={tag.name}
                    rowIndex={virtual.start + offset}
                    onClick={() => onGoToTag(tag)}
                    onOpenMenu={(anchor, trigger) =>
                      setMenu({
                        name: tag.name,
                        ...anchor,
                        returnFocusTo:
                          trigger?.closest("li")?.querySelector<HTMLElement>('button[aria-haspopup="menu"]') ?? undefined,
                      })
                    }
                    leading={
                      <input
                        type="checkbox"
                        className={styles.select}
                        checked={selected.has(tag.name)}
                        onChange={() => toggleTag(tag.name)}
                        // Ticking the box selects the tag for pushing, not its commit.
                        onClick={(event) => event.stopPropagation()}
                        onKeyDown={(event) => openFromKey(event, tag.name)}
                        aria-label={`Select ${tag.name}`}
                        aria-keyshortcuts="Shift+F10 ContextMenu"
                      />
                    }
                    actions={
                      <button
                        type="button"
                        className={styles.iconButton}
                        aria-label={`Actions for ${tag.name}`}
                        aria-haspopup="menu"
                        aria-expanded={menu?.name === tag.name}
                        data-menu-key={tag.name}
                        onClick={(event) => {
                          event.stopPropagation();
                          const trigger = event.currentTarget;
                          if (menu?.name === tag.name) {
                            // A second click closes it; focus stays on the button.
                            trigger.focus({ preventScroll: true });
                            setMenu(null);
                          } else {
                            setMenu({ name: tag.name, ...rectAnchor(trigger), returnFocusTo: trigger });
                          }
                        }}
                      >
                        <MoreHorizontal size={14} aria-hidden="true" />
                      </button>
                    }
                  >
                    <Tag size={14} aria-hidden="true" className={styles.rowIcon} />
                    <span className={styles.tagName} title={tagTitle(tag, dateFormat) ?? tag.name}>
                      {tag.name}
                    </span>
                    <span className={styles.kind}>{tag.annotated ? "Annotated" : "Lightweight"}</span>
                  </ListRow>
                ))}
              </ul>
            </>
          )}
          {selected.size > 0 && (
            <div className={styles.selectionBar} role="group" aria-label="Selected tags">
              <span className={styles.selectionCount}>{selected.size} selected</span>
              {remotes.length > 1 && (
                <select
                  aria-label="Remote"
                  value={remoteName}
                  onChange={(event) => setRemoteName(event.target.value)}
                >
                  {remotes.map((remote) => <option key={remote.name} value={remote.name}>{remote.name}</option>)}
                </select>
              )}
              <ReasonButton
                reason={pushReason}
                onClick={() => void onPush(remoteName, [...selected])}
              >
                {remotes.length > 1 || remoteName === "" ? "Push" : `Push to ${remoteName}`}
              </ReasonButton>
              <button type="button" onClick={() => setSelected(new Set())}>
                Clear selection
              </button>
            </div>
          )}
        </>
      )}

      {menu !== null && menuTag !== undefined && (
        <ContextMenu
          key={menuTag.name}
          x={menu.x}
          y={menu.y}
          returnFocusTo={menu.returnFocusTo}
          isTrigger={(button) => button.getAttribute("data-menu-key") === menuTag.name}
          onClose={() => setMenu(null)}
          items={tagMenuItems({
            tag: menuTag.name,
            commitId: menuTag.commitId,
            remotes,
            disabled: pushDisabled,
            disabledReason: operationDisabledReason,
            onPushTag,
            onBranchFromCommit,
            onCheckoutCommit,
            onCompareTag,
            onMergeTag,
            currentBranch,
            onExportArchive,
            onDeleteFromRemote,
            onCopy: copyToClipboard,
            onDelete: setDeleteConfirmation,
          }).concat(
            onRunUserCommand === undefined
              ? []
              : userCommandMenuItems(
                  userCommands,
                  "Tag",
                  { ...NO_SELECTION, commitId: menuTag.commitId, refName: `refs/tags/${menuTag.name}` },
                  onRunUserCommand,
                ),
          )}
        />
      )}

      {deleteConfirmation !== null && (
        <ConfirmDialog
          title={`Delete local tag ${deleteConfirmation}`}
          message={<DeleteTagMessage name={deleteConfirmation} />}
          confirmLabel="Delete tag"
          confirmDisabled={pushDisabled}
          // #521: the repository can become busy while the confirmation is open.
          confirmReason={disabledTitle ?? null}
          onConfirm={() => {
            if (pushDisabled) return;
            void onDelete(deleteConfirmation).then(() => setDeleteConfirmation(null));
          }}
          onCancel={() => setDeleteConfirmation(null)}
        />
      )}
    </AccordionSection>
  );
}
