import { useEffect, useId, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode } from "react";
import {
  AUTO_SPLIT_WIDTHS,
  CODE_FONT_SIZES,
  COMMIT_MESSAGE_COLUMNS,
  DATE_FORMAT_VALUES,
  DIFF_ALGORITHM_VALUES,
  MAX_BODY_RULERS,
  TAB_SIZES,
  TIME_FORMAT_VALUES,
  UI_SIZE_VALUES,
  WORD_WRAP_VALUES,
  type DateFormat,
  type GraphOrder,
  type TimeFormat,
  type DiffAlgorithm,
  type GitConfigSource,
  type GitToolInfo,
  type GitTools,
  type RepoClient,
  type UiSize,
  type WordWrap,
} from "../ipc/RepoClient";
import { formatAbsoluteDate } from "../lib/formatDate";
import {
  GRAPH_DATE_COLUMNS,
  GRAPH_ORDERS,
  useGraphDateColumn,
  useGraphOrder,
  useShowGraphStashes,
  writeGraphDateColumn,
  writeGraphOrder,
  writeShowGraphStashes,
  type GraphDateColumn,
} from "../lib/graphPreferences";
import {
  COMMIT_BOX_POSITIONS,
  DETAILS_POSITIONS,
  useCommitBoxPosition,
  useDetailsPosition,
  writeCommitBoxPosition,
  writeDetailsPosition,
  type CommitBoxPosition,
  type DetailsPosition,
} from "../lib/layoutPreferences";
import { useAppearanceSettingsContext } from "../state/useAppearanceSettings";
import { shortcutLabel } from "../lib/keybindings";
import { ZOOM_LEVELS } from "../lib/zoom";
import { useCommitMessageSettingsContext } from "../state/useCommitMessageSettings";
import { useDiffSettingsContext } from "../state/useDiffSettings";
import { useFileListLayout, writeFileListLayout } from "../lib/fileListLayoutPreference";
import { useDiffLayout, writeDiffLayout } from "../lib/diffLayoutPreference";
import { useExternalToolSettings } from "../state/useExternalToolSettings";
import { useFetchSettingsContext } from "../state/useFetchSettings";
import { useUpdateSettingsContext } from "../state/useUpdateSettings";
import type { UpdateCheckOutcome } from "../state/updateCheck";
import {
  AUTO_FETCH_CHOICES,
  autoFetchLabel,
  readAutoFetchOverride,
  subscribeAutoFetchOverride,
  writeAutoFetchOverride,
} from "../lib/autoFetch";
import { readPreferencesGroup, writePreferencesGroup, type PreferencesGroupId } from "../lib/preferencesGroup";
import { USER_GUIDE_URL } from "../lib/links";
import { repoNameOf } from "../lib/repoName";
import {
  readCommitAllWhenNothingStaged,
  readRecordOrigin,
  subscribeCommitOptions,
  writeCommitAllWhenNothingStaged,
  writeRecordOrigin,
} from "../lib/commitOptions";
import { THEME_PREFERENCES, type ThemePreference } from "../lib/theme";
import styles from "./PreferencesDialog.module.css";
import { Field, type FieldControlProps } from "./primitives/Field";
import { CodeFontField } from "./CodeFontField";
import { DialogActions } from "./primitives/DialogActions";
import { FormDialog } from "./primitives/FormDialog";

export type { PreferencesGroupId } from "../lib/preferencesGroup";

/** One entry of the category list and the settings it shows (`content`, usually one section). */
export interface PreferencesGroup {
  id: PreferencesGroupId;
  label: string;
  content: ReactNode;
}

/** The groups that have a setting labelled with `query` (or are named so); `null` without one. */
function matchingGroups(
  query: string,
  groups: PreferencesGroup[],
  panels: Map<PreferencesGroupId, HTMLElement>,
): Set<PreferencesGroupId> | null {
  const needle = query.trim().toLowerCase();
  if (needle === "") return null;
  const matches = new Set<PreferencesGroupId>();
  for (const group of groups) {
    // Every field's name is a <label> (`Field`, and the checkboxes), so labels are what we search.
    const labels = [group.label, ...Array.from(panels.get(group.id)?.querySelectorAll("label") ?? [], (label) => label.textContent ?? "")];
    if (labels.some((label) => label.toLowerCase().includes(needle))) matches.add(group.id);
  }
  return matches;
}

function matchText(query: string, matches: Set<PreferencesGroupId> | null): string {
  if (matches === null) return "";
  if (matches.size === 0) return `No settings match “${query.trim()}”`;
  return matches.size === 1 ? "1 group matches" : `${matches.size} groups match`;
}

/**
 * The Preferences dialog shell (#784): a filter and the category list on the left, the selected
 * group's settings on the right (the list above them in a narrow window). It holds no settings of
 * its own: each group's content is an independent `PreferencesSection` that loads and saves its
 * own. Every group stays mounted, hidden while another one is shown, so a draft survives a switch
 * and the filter can search every group's labels. It opens on `initialGroup`, else on the group
 * shown last on this machine, else on the first.
 */
export function PreferencesDialog({
  onClose,
  groups,
  initialGroup,
}: {
  onClose: () => void;
  groups: PreferencesGroup[];
  initialGroup?: PreferencesGroupId;
}) {
  const baseId = useId();
  const offered = (id: PreferencesGroupId | null | undefined): id is PreferencesGroupId =>
    id !== null && id !== undefined && groups.some((group) => group.id === id);
  const [selected, setSelected] = useState<PreferencesGroupId | undefined>(() => {
    if (offered(initialGroup)) return initialGroup;
    const remembered = readPreferencesGroup();
    return offered(remembered) ? remembered : groups[0]?.id;
  });
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<Set<PreferencesGroupId> | null>(null);
  const panels = useRef(new Map<PreferencesGroupId, HTMLElement>());
  const tablistRef = useRef<HTMLDivElement>(null);

  const select = (id: PreferencesGroupId) => {
    setSelected(id);
    writePreferencesGroup(id);
  };
  const listed = matches === null ? groups : groups.filter((group) => matches.has(group.id));
  const shown = listed.some((group) => group.id === selected) ? selected : undefined;

  const filter = (text: string) => {
    setQuery(text);
    const next = matchingGroups(text, groups, panels.current);
    setMatches(next);
    // The shown group stays while it matches; otherwise the first match takes its place.
    if (next !== null && selected !== undefined && !next.has(selected)) {
      const first = groups.find((group) => next.has(group.id));
      if (first !== undefined) select(first.id);
    }
  };

  // Marks the settings whose label holds the filter text (#1017), so the match is easy to find in
  // its group. The labels are the sections' own elements; only this attribute is set on them.
  useEffect(() => {
    const needle = query.trim().toLowerCase();
    for (const panel of panels.current.values()) {
      for (const label of panel.querySelectorAll("label")) {
        if (needle !== "" && (label.textContent ?? "").toLowerCase().includes(needle)) {
          label.setAttribute("data-filter-match", "true");
        } else {
          label.removeAttribute("data-filter-match");
        }
      }
    }
  }, [query]);

  const onTabKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const keys = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End"];
    if (!keys.includes(event.key)) return;
    event.preventDefault();
    const step = event.key === "ArrowDown" || event.key === "ArrowRight" ? 1 : -1;
    const next =
      event.key === "Home"
        ? 0
        : event.key === "End"
          ? listed.length - 1
          : (index + step + listed.length) % listed.length;
    select(listed[next].id);
    tablistRef.current?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[next]?.focus();
  };

  return (
    <FormDialog title="Preferences" onCancel={onClose} className={styles.dialog}>
      <div className={styles.body}>
        <div className={styles.nav}>
          <input
            type="search"
            className={styles.filter}
            aria-label="Filter settings"
            placeholder="Filter settings"
            spellCheck={false}
            data-autofocus
            value={query}
            onChange={(event) => filter(event.target.value)}
            onKeyDown={(event) => {
              // Escape clears a filter first; the next one closes the dialog.
              if (event.key === "Escape" && query !== "") {
                event.preventDefault();
                event.stopPropagation();
                filter("");
              }
            }}
          />
          <p role="status" className={styles.matchCount}>
            {matchText(query, matches)}
          </p>
          <div
            ref={tablistRef}
            role="tablist"
            aria-label="Preference groups"
            aria-orientation="vertical"
            className={styles.tablist}
          >
            {listed.map((group, index) => (
              <button
                key={group.id}
                type="button"
                role="tab"
                id={`${baseId}-tab-${group.id}`}
                aria-selected={group.id === shown}
                aria-controls={`${baseId}-panel-${group.id}`}
                tabIndex={group.id === (shown ?? listed[0]?.id) ? 0 : -1}
                className={styles.tab}
                onClick={() => select(group.id)}
                onKeyDown={(event) => onTabKeyDown(event, index)}
              >
                {group.label}
              </button>
            ))}
          </div>
        </div>
        <div className={styles.panes}>
          {groups.map((group) => (
            <div
              key={group.id}
              ref={(element) => {
                if (element === null) panels.current.delete(group.id);
                else panels.current.set(group.id, element);
              }}
              role="tabpanel"
              id={`${baseId}-panel-${group.id}`}
              aria-labelledby={`${baseId}-tab-${group.id}`}
              hidden={group.id !== shown}
              className={styles.panel}
            >
              {group.content}
            </div>
          ))}
        </div>
      </div>
      <DialogActions>
        <button type="button" onClick={onClose}>
          Close
        </button>
      </DialogActions>
    </FormDialog>
  );
}

export function PreferencesSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <fieldset className={styles.section}>
      <legend className={styles.legend}>{title}</legend>
      {children}
    </fieldset>
  );
}

/** A `COMMIT_MESSAGE_COLUMNS` number field that saves on blur (or Enter), clamped by the settings hook. */
function ColumnField({ label, value, onCommit }: { label: string; value: number; onCommit: (value: number) => void }) {
  // Local text while typing; `null` shows the saved value.
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft === null) return;
    setDraft(null);
    const parsed = Number(draft);
    if (draft.trim() !== "" && Number.isFinite(parsed) && parsed !== value) onCommit(parsed);
  };
  return (
    <Field label={label}>
      {(props) => (
        <input
          {...props}
          type="number"
          min={COMMIT_MESSAGE_COLUMNS.min}
          max={COMMIT_MESSAGE_COLUMNS.max}
          step={1}
          className={styles.number}
          value={draft ?? String(value)}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={commit}
          onKeyDown={(event) => {
            if (event.key === "Enter") commit();
          }}
        />
      )}
    </Field>
  );
}

/** Columns typed as "50, 72" (commas or spaces), or `null` when a part is no number or none is given. */
function parseColumns(text: string): number[] | null {
  const parts = text.split(/[\s,;]+/).filter((part) => part !== "");
  const columns = parts.map(Number);
  if (columns.length === 0 || columns.some((column) => !Number.isFinite(column))) return null;
  return columns;
}

/** "Commit message": the summary length counter's limit, the body rulers and spell checking (#1259). */
export function CommitMessageSection({ repoPath = null }: { repoPath?: string | null }) {
  const { settings, update, error, dismissError } = useCommitMessageSettingsContext();
  // Per machine (`lib/commitOptions`): Commit all app-wide (#1349), record origin per repository (#1350).
  const commitAll = useSyncExternalStore(subscribeCommitOptions, readCommitAllWhenNothingStaged);
  const recordOrigin = useSyncExternalStore(subscribeCommitOptions, () =>
    repoPath === null ? false : readRecordOrigin(repoPath),
  );
  return (
    <PreferencesSection title="Commit message">
      <ColumnField
        label="Summary length limit"
        value={settings.summaryLimit}
        onCommit={(summaryLimit) => update({ summaryLimit })}
      />
      <CommitOnBlurField
        label="Ruler columns"
        hint={`One column or several, separated by commas, for example 50, 72 (at most ${MAX_BODY_RULERS}).`}
        type="text"
        value={settings.bodyRulers.join(", ")}
        onCommit={(text) => {
          const columns = parseColumns(text);
          if (columns !== null) update({ bodyRulers: columns });
        }}
      />
      <label className={styles.checkbox}>
        <input
          type="checkbox"
          checked={settings.showRuler}
          onChange={(event) => update({ showRuler: event.target.checked })}
        />
        Show ruler
      </label>
      <p className={styles.hint}>The message field uses a monospace font while the ruler is shown.</p>
      <label className={styles.checkbox}>
        <input
          type="checkbox"
          checked={settings.spellCheck}
          onChange={(event) => update({ spellCheck: event.target.checked })}
        />
        Check spelling
      </label>
      <p className={styles.hint}>
        Underlines misspelled words with your system's dictionaries, where the window offers a spell checker: not in
        the Linux desktop app, nor in VS Code, which turns spell checking off.
      </p>
      <label className={styles.checkbox}>
        <input
          type="checkbox"
          checked={commitAll}
          onChange={(event) => writeCommitAllWhenNothingStaged(event.target.checked)}
        />
        Commit all when nothing is staged
      </label>
      <p className={styles.hint}>
        Commit then stages every change to a tracked file first, as git commit -a does. Untracked files stay out.
      </p>
      {repoPath !== null && (
        <>
          <label className={styles.checkbox}>
            <input
              type="checkbox"
              checked={recordOrigin}
              onChange={(event) => writeRecordOrigin(repoPath, event.target.checked)}
            />
            Add &quot;(cherry picked from commit …)&quot; in {repoNameOf(repoPath)}
          </label>
          <p className={styles.hint}>
            Cherry-picks in this repository record the commit they came from, as git cherry-pick -x does.
          </p>
        </>
      )}
      {error !== null && (
        <p role="alert" className={styles.problem}>
          {error}{" "}
          <button type="button" onClick={dismissError}>
            Dismiss
          </button>
        </p>
      )}
    </PreferencesSection>
  );
}

const WORD_WRAP_LABEL: Record<WordWrap, string> = { Auto: "Auto", On: "On", Off: "Off" };
const DIFF_ALGORITHM_LABEL: Record<DiffAlgorithm, string> = {
  Default: "Default (Myers)",
  Patience: "Patience",
  Minimal: "Minimal",
};

/**
 * "Diff": wrapping long lines (#444; the diff toolbar's "Wrap lines" sets the same value, #640),
 * the diff algorithm every diff uses (#469), whether untracked files load at once (#623), the width
 * from which the diff toolbar's Auto shows split (#1256), and the working tree's file list layout
 * (#729, a per-machine preference, not a diff setting).
 */
export function DiffSection() {
  const { settings, update, error, dismissError } = useDiffSettingsContext();
  const fileListLayout = useFileListLayout();
  const diffLayout = useDiffLayout();
  return (
    <PreferencesSection title="Diff">
      <Field label="Word wrap">
        {(props) => (
          <select
            {...props}
            value={settings.wordWrap}
            onChange={(event) => update({ wordWrap: event.target.value as WordWrap })}
          >
            {WORD_WRAP_VALUES.map((value) => (
              <option key={value} value={value}>
                {WORD_WRAP_LABEL[value]}
              </option>
            ))}
          </select>
        )}
      </Field>
      <p className={styles.hint}>
        Auto wraps the split view, prose files and diffs with very long lines. The Wrap lines button
        in the diff toolbar switches between On and Off.
      </p>
      <Field label="Diff algorithm">
        {(props) => (
          <select
            {...props}
            value={settings.algorithm}
            onChange={(event) => update({ algorithm: event.target.value as DiffAlgorithm })}
          >
            {DIFF_ALGORITHM_VALUES.map((value) => (
              <option key={value} value={value}>
                {DIFF_ALGORITHM_LABEL[value]}
              </option>
            ))}
          </select>
        )}
      </Field>
      <p className={styles.hint}>
        Patience lines up the lines that occur once on each side, which often keeps moved or
        reordered blocks readable. Minimal searches longer for the smallest diff.
      </p>
      <label className={styles.checkbox}>
        <input
          type="checkbox"
          checked={settings.expandUntracked}
          onChange={(event) => update({ expandUntracked: event.target.checked })}
        />
        Expand untracked files
      </label>
      <p className={styles.hint}>
        Off, an untracked file's contents load only when you ask for them in its diff. Changes to
        tracked files always load at once.
      </p>
      <CommitOnBlurField
        label="Auto split width (px)"
        hint="With Auto chosen in the diff toolbar, a diff at least this wide shows the split view, a narrower one the unified view."
        type="number"
        min={AUTO_SPLIT_WIDTHS.min}
        max={AUTO_SPLIT_WIDTHS.max}
        value={String(settings.autoSplitWidth)}
        onCommit={(text) => {
          const width = Number(text);
          if (text !== "" && Number.isFinite(width)) update({ autoSplitWidth: width });
        }}
      />
      <label className={styles.checkbox}>
        <input
          type="checkbox"
          checked={fileListLayout === "tree"}
          onChange={(event) => writeFileListLayout(event.target.checked ? "tree" : "flat")}
        />
        Show changed files as a tree
      </label>
      <p className={styles.hint}>
        Groups the working tree&apos;s changed files by folder. The Flat and Tree buttons above the
        file list switch it too. Kept on this computer.
      </p>
      <label className={styles.checkbox}>
        <input
          type="checkbox"
          checked={diffLayout === "stacked"}
          onChange={(event) => writeDiffLayout(event.target.checked ? "stacked" : "list")}
        />
        Show all diffs stacked
      </label>
      <p className={styles.hint}>
        Shows every changed file&apos;s diff in the working tree, one below the other, instead of
        the current file&apos;s only. The List and Stacked buttons above the file list switch it
        too. Kept on this computer.
      </p>
      {error !== null && (
        <p role="alert" className={styles.problem}>
          {error}{" "}
          <button type="button" onClick={dismissError}>
            Dismiss
          </button>
        </p>
      )}
    </PreferencesSection>
  );
}

/** Off, the offered intervals, and `current` when the config holds another one. */
function intervalChoices(current: number): number[] {
  const choices: number[] = [0, ...AUTO_FETCH_CHOICES];
  if (current > 0 && !choices.includes(current)) choices.push(current);
  return choices.sort((a, b) => a - b);
}

/**
 * "Fetch": the app-wide "Fetch automatically" interval (`[fetch]` in config.toml), and the
 * active repository's override of it (a per-repository preference, like Prune).
 */
export function FetchSection({ repoPath }: { repoPath: string | null }) {
  const { settings, update, error, dismissError } = useFetchSettingsContext();
  const override = useSyncExternalStore(subscribeAutoFetchOverride, () =>
    repoPath === null ? null : readAutoFetchOverride(repoPath),
  );
  const appMinutes = settings.autoFetchMinutes;
  return (
    <PreferencesSection title="Fetch">
      <Field label="Fetch automatically">
        {(props) => (
          <select
            {...props}
            value={String(appMinutes)}
            onChange={(event) => update({ autoFetchMinutes: Number(event.target.value) })}
          >
            {intervalChoices(appMinutes).map((minutes) => (
              <option key={minutes} value={String(minutes)}>
                {autoFetchLabel(minutes)}
              </option>
            ))}
          </select>
        )}
      </Field>
      {repoPath !== null && (
        <Field label={`For this repository (${repoNameOf(repoPath)})`}>
          {(props) => (
            <select
              {...props}
              value={override === null ? "app" : String(override)}
              onChange={(event) =>
                writeAutoFetchOverride(repoPath, event.target.value === "app" ? null : Number(event.target.value))
              }
            >
              <option value="app">Use the app setting ({autoFetchLabel(appMinutes).toLowerCase()})</option>
              {intervalChoices(override ?? 0).map((minutes) => (
                <option key={minutes} value={String(minutes)}>
                  {autoFetchLabel(minutes)}
                </option>
              ))}
            </select>
          )}
        </Field>
      )}
      <p className={styles.hint}>
        Fetches all remotes in the background while Browsitory is visible and no other action runs, using
        each repository's Prune choice. A remote that would need you to sign in is skipped and named once.
      </p>
      {error !== null && (
        <p role="alert" className={styles.problem}>
          {error}{" "}
          <button type="button" onClick={dismissError}>
            Dismiss
          </button>
        </p>
      )}
    </PreferencesSection>
  );
}

/**
 * A text or number field that saves on blur (or Enter), for settings a keystroke must not save.
 * `onCommit` gets the trimmed text, `""` when cleared.
 */
function CommitOnBlurField({
  label,
  hint,
  value,
  onCommit,
  ...input
}: {
  label: string;
  /** Help under the field, also its description. */
  hint?: string;
  value: string;
  onCommit: (value: string) => void;
  type: "text" | "number";
  placeholder?: string;
  min?: number;
  max?: number;
}) {
  // Local text while typing; `null` shows the saved value.
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft === null) return;
    setDraft(null);
    if (draft.trim() !== value) onCommit(draft.trim());
  };
  return (
    <Field label={label} hint={hint}>
      {(props) => (
        <input
          {...props}
          {...input}
          step={input.type === "number" ? 1 : undefined}
          spellCheck={false}
          className={input.type === "number" ? styles.number : undefined}
          value={draft ?? value}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={commit}
          onKeyDown={(event) => {
            if (event.key === "Enter") commit();
          }}
        />
      )}
    </Field>
  );
}

const UI_SIZE_LABEL: Record<UiSize, string> = { Small: "Small", Normal: "Normal", Large: "Large" };

/** The examples' time, 2026-11-11 14:05 local time (#675). */
const EXAMPLE_TIME = new Date(2026, 10, 11, 14, 5).getTime() / 1000;

/** Each date format with an example in the chosen clock. */
function dateFormatLabel(format: DateFormat, time: TimeFormat): string {
  return `${format === "Iso" ? "ISO" : "System"} (${formatAbsoluteDate(EXAMPLE_TIME, { date: format, time })})`;
}

const TIME_FORMAT_NAME: Record<TimeFormat, string> = { System: "System", H12: "12-hour", H24: "24-hour" };

/** Each time format with an example in the chosen date format (#1255). */
function timeFormatLabel(time: TimeFormat, date: DateFormat): string {
  return `${TIME_FORMAT_NAME[time]} (${formatAbsoluteDate(EXAMPLE_TIME, { date, time })})`;
}

const THEME_LABEL: Record<ThemePreference, string> = { system: "System", light: "Light", dark: "Dark" };

/**
 * "Appearance" (#615): the theme (#691), the code font, its size and the tab size of file
 * content, and the interface text size. Applied at once by `AppearanceSettingsProvider`; the
 * theme by `useTheme`, stored in this webview, not in the config file. Without `theme` (VSCode,
 * where the editor's theme decides, #676) there is no theme field.
 */
/** The zoom shortcuts' keys as the user set them (#898), for the Zoom field's hint. */
function zoomKeysHint(): string {
  const keys = (["zoom-in", "zoom-out", "zoom-reset"] as const).map((id) => shortcutLabel(id)).filter((label) => label !== "");
  return keys.length === 0 ? "the zoom shortcuts" : keys.join(", ");
}

export function AppearanceSection({
  theme,
  zoom,
}: {
  theme?: { preference: ThemePreference; onChange: (preference: ThemePreference) => void };
  /** The window's zoom in percent (#1459); absent where the host zooms itself (VSCode). */
  zoom?: { level: number; onChange: (level: number) => void };
} = {}) {
  const { settings, update, error, dismissError, listFontFamilies } = useAppearanceSettingsContext();
  const timeFormat = settings.timeFormat ?? "System";
  return (
    <PreferencesSection title="Appearance">
      {theme !== undefined && (
        <Field label="Theme" hint="System follows your operating system's light or dark setting.">
          {(props) => (
            <select
              {...props}
              value={theme.preference}
              onChange={(event) => theme.onChange(event.target.value as ThemePreference)}
            >
              {THEME_PREFERENCES.map((value) => (
                <option key={value} value={value}>
                  {THEME_LABEL[value]}
                </option>
              ))}
            </select>
          )}
        </Field>
      )}
      <CodeFontField
        value={settings.codeFont ?? ""}
        onCommit={(text) => update({ codeFont: text === "" ? null : text })}
        loadFamilies={listFontFamilies}
      />
      <CommitOnBlurField
        label="Code font size (px)"
        hint="Leave it empty for the default size."
        type="number"
        min={CODE_FONT_SIZES.min}
        max={CODE_FONT_SIZES.max}
        placeholder="Default"
        value={settings.codeFontSize === null ? "" : String(settings.codeFontSize)}
        onCommit={(text) => {
          const size = Number(text);
          if (text === "") update({ codeFontSize: null });
          else if (Number.isFinite(size)) update({ codeFontSize: size });
        }}
      />
      <Field label="Interface size">
        {(props) => (
          <select
            {...props}
            value={settings.uiSize}
            onChange={(event) => update({ uiSize: event.target.value as UiSize })}
          >
            {UI_SIZE_VALUES.map((value) => (
              <option key={value} value={value}>
                {UI_SIZE_LABEL[value]}
              </option>
            ))}
          </select>
        )}
      </Field>
      {zoom !== undefined && (
        <Field label="Zoom" hint={`The whole window, as ${zoomKeysHint()} do.`}>
          {(props) => (
            <select {...props} value={String(zoom.level)} onChange={(event) => zoom.onChange(Number(event.target.value))}>
              {ZOOM_LEVELS.map((level) => (
                <option key={level} value={String(level)}>
                  {`${level}%`}
                </option>
              ))}
            </select>
          )}
        </Field>
      )}
      <Field label="Date format" hint="System uses your operating system's date and time format.">
        {(props) => (
          <select
            {...props}
            value={settings.dateFormat}
            onChange={(event) => update({ dateFormat: event.target.value as DateFormat })}
          >
            {DATE_FORMAT_VALUES.map((value) => (
              <option key={value} value={value}>
                {dateFormatLabel(value, timeFormat)}
              </option>
            ))}
          </select>
        )}
      </Field>
      <Field label="Time" hint="12 or 24 hours. System uses your operating system's clock, and 24 hours with ISO dates.">
        {(props) => (
          <select
            {...props}
            value={timeFormat}
            onChange={(event) => update({ timeFormat: event.target.value as TimeFormat })}
          >
            {TIME_FORMAT_VALUES.map((value) => (
              <option key={value} value={value}>
                {timeFormatLabel(value, settings.dateFormat)}
              </option>
            ))}
          </select>
        )}
      </Field>
      <CommitOnBlurField
        label="Tab size"
        hint="How many columns a tab character takes."
        type="number"
        min={TAB_SIZES.min}
        max={TAB_SIZES.max}
        value={String(settings.tabSize)}
        onCommit={(text) => {
          const size = Number(text);
          if (text !== "" && Number.isFinite(size)) update({ tabSize: size });
        }}
      />
      {error !== null && (
        <p role="alert" className={styles.problem}>
          {error}{" "}
          <button type="button" onClick={dismissError}>
            Dismiss
          </button>
        </p>
      )}
    </PreferencesSection>
  );
}

const DETAILS_POSITION_LABEL: Record<DetailsPosition, string> = { beside: "Beside the graph", below: "Below the graph" };
const COMMIT_BOX_POSITION_LABEL: Record<CommitBoxPosition, string> = {
  bottom: "Below the changes",
  top: "Above the changes",
};

/**
 * "Layout" (#1263): the main view's columns (the commit details beside the graph or below it)
 * and where the commit box sits in the working-tree changes. Kept on this computer
 * (`layoutPreferences.ts`), so a narrow VS Code panel and a wide desktop window each keep theirs.
 */
export function LayoutSection() {
  const details = useDetailsPosition();
  const commitBox = useCommitBoxPosition();
  return (
    <PreferencesSection title="Layout">
      <Field
        label="Commit details"
        hint="Below the graph gives the history and the diff the whole width, for narrow windows and panels."
      >
        {(props) => (
          <select
            {...props}
            value={details}
            onChange={(event) => writeDetailsPosition(event.target.value as DetailsPosition)}
          >
            {DETAILS_POSITIONS.map((value) => (
              <option key={value} value={value}>
                {DETAILS_POSITION_LABEL[value]}
              </option>
            ))}
          </select>
        )}
      </Field>
      <Field label="Commit box" hint="Where the commit message and Commit sit in the working-tree changes.">
        {(props) => (
          <select
            {...props}
            value={commitBox}
            onChange={(event) => writeCommitBoxPosition(event.target.value as CommitBoxPosition)}
          >
            {COMMIT_BOX_POSITIONS.map((value) => (
              <option key={value} value={value}>
                {COMMIT_BOX_POSITION_LABEL[value]}
              </option>
            ))}
          </select>
        )}
      </Field>
    </PreferencesSection>
  );
}

const GRAPH_ORDER_LABEL: Record<GraphOrder, string> = {
  Default: "Default",
  CommitDate: "Commit date",
  AuthorDate: "Author date",
};

const GRAPH_DATE_COLUMN_LABEL: Record<GraphDateColumn, string> = { Commit: "Commit date", Author: "Author date" };

/**
 * "Graph" (#1254, #1255): the order of the commit graph's rows, the date its date column shows,
 * and whether it draws the stashes. Kept on this computer (`graphPreferences.ts`).
 */
export function GraphSection() {
  const order = useGraphOrder();
  const dateColumn = useGraphDateColumn();
  const showStashes = useShowGraphStashes();
  return (
    <PreferencesSection title="Graph">
      <Field
        label="Commit order"
        hint="Default is the order the graph always had. Commit date and Author date list the commits as git log --date-order and --author-date-order do: never a commit before its children, otherwise newest first by that date."
      >
        {(props) => (
          <select {...props} value={order} onChange={(event) => writeGraphOrder(event.target.value as GraphOrder)}>
            {GRAPH_ORDERS.map((value) => (
              <option key={value} value={value}>
                {GRAPH_ORDER_LABEL[value]}
              </option>
            ))}
          </select>
        )}
      </Field>
      <Field label="Date column" hint="The date each commit row shows: when it was committed, or when it was authored.">
        {(props) => (
          <select
            {...props}
            value={dateColumn}
            onChange={(event) => writeGraphDateColumn(event.target.value as GraphDateColumn)}
          >
            {GRAPH_DATE_COLUMNS.map((value) => (
              <option key={value} value={value}>
                {GRAPH_DATE_COLUMN_LABEL[value]}
              </option>
            ))}
          </select>
        )}
      </Field>
      <label className={styles.checkbox}>
        <input type="checkbox" checked={showStashes} onChange={(event) => writeShowGraphStashes(event.target.checked)} />
        Show stashes in the graph
      </label>
      <p className={styles.hint}>
        Draws each stash beside the commit it was made from, with Apply, Pop and Drop in its menu. These three
        settings are kept on this computer.
      </p>
    </PreferencesSection>
  );
}

function updateCheckText(check: UpdateCheckOutcome | "checking"): string {
  if (check === "checking") return "Checking for updates…";
  switch (check.kind) {
    case "none":
      return "Browsitory is up to date.";
    case "ready":
      return `Update v${check.version} is ready. To install it, use Restart to update in the update notice with the notifications.`;
    case "unsupported":
      return check.message;
    case "failed":
      return `Couldn't check for updates: ${check.message}`;
  }
}

/**
 * "Updates" (desktop app only, #630): whether Browsitory checks for a new version on its own,
 * and a button that checks now either way.
 */
export function UpdatesSection({ onCheckNow }: { onCheckNow: () => Promise<UpdateCheckOutcome> }) {
  const { settings, update, error, dismissError } = useUpdateSettingsContext();
  const [check, setCheck] = useState<UpdateCheckOutcome | "checking" | null>(null);
  return (
    <PreferencesSection title="Updates">
      <label className={styles.checkbox}>
        <input
          type="checkbox"
          checked={settings.checkAutomatically}
          onChange={(event) => update({ checkAutomatically: event.target.checked })}
        />
        Check for updates automatically
      </label>
      <p className={styles.hint}>
        At start and every 6 hours, Browsitory asks GitHub for the latest release and downloads a newer one.
        Turned off, it checks only when you click Check for updates.
      </p>
      <div>
        <button
          type="button"
          disabled={check === "checking"}
          onClick={() => {
            setCheck("checking");
            void onCheckNow().then(setCheck);
          }}
        >
          Check for updates
        </button>
      </div>
      {check !== null && (
        <p role={check !== "checking" && check.kind === "failed" ? "alert" : "status"} className={styles.hint}>
          {updateCheckText(check)}
        </p>
      )}
      {error !== null && (
        <p role="alert" className={styles.problem}>
          {error}{" "}
          <button type="button" onClick={dismissError}>
            Dismiss
          </button>
        </p>
      )}
    </PreferencesSection>
  );
}

const SOURCE_LABEL: Record<GitConfigSource, string> = {
  System: "system git config",
  Xdg: "XDG git config",
  Global: "global git config",
  Local: "repository git config",
  Worktree: "worktree git config",
  Other: "git config",
};

const sourceText = (tool: GitToolInfo) =>
  tool.viaMergeTool ? `from merge.tool in ${SOURCE_LABEL[tool.source]}` : `from ${SOURCE_LABEL[tool.source]}`;

/** The user guide's section on `diff.tool` and `merge.tool` (#1017). */
const GIT_TOOLS_GUIDE_URL = `${USER_GUIDE_URL}external-tools/#diff-and-merge-tools`;

function GitToolRow({ label, configKey, tool }: { label: string; configKey: string; tool: GitToolInfo | null }) {
  return (
    <>
      <dt>{label}</dt>
      <dd className={styles.toolValue}>
        {tool === null ? (
          <>
            <span className={styles.muted}>Not configured</span>
            <span className={styles.hint}>{`Set ${configKey} in your git config.`}</span>
          </>
        ) : (
          <>
            <span>{tool.name}</span>
            {tool.problem !== null ? (
              <span className={styles.problem}>{tool.problem}</span>
            ) : (
              <>
                {tool.command !== null && <code className={styles.command}>{tool.command}</code>}
                <span className={styles.muted}>{sourceText(tool)}</span>
              </>
            )}
          </>
        )}
      </dd>
    </>
  );
}

/**
 * "External tools": the editor and terminal commands (Browsitory settings), plus the git diff
 * and merge tools of the active repository, read-only. In VSCode everything opens in VSCode
 * itself, so there is nothing to set.
 */
export function ExternalToolsSection({
  client,
  repoPath,
  toolHost,
}: {
  client: RepoClient;
  /** The active repository, for its git tools; `null` hides them. */
  repoPath: string | null;
  toolHost: "desktop" | "vscode";
}) {
  if (toolHost === "vscode") {
    return (
      <PreferencesSection title="External tools">
        <p className={styles.note}>In VSCode, files, diffs, merges and terminals open in VSCode itself.</p>
      </PreferencesSection>
    );
  }
  return <DesktopExternalTools client={client} repoPath={repoPath} />;
}

function DesktopExternalTools({ client, repoPath }: { client: RepoClient; repoPath: string | null }) {
  const { settings, save, error } = useExternalToolSettings(client);
  // Local edits; `null` until the user types, so the loaded settings show until then.
  const [editorDraft, setEditorDraft] = useState<string | null>(null);
  const [terminalDraft, setTerminalDraft] = useState<string | null>(null);
  const [gitTools, setGitTools] = useState<GitTools | null>(null);
  const [gitToolsError, setGitToolsError] = useState<string | null>(null);

  useEffect(() => {
    if (repoPath === null) return;
    let ignore = false;
    client.getGitTools(repoPath).then(
      (tools) => {
        if (!ignore) setGitTools(tools);
      },
      (err: unknown) => {
        if (!ignore) setGitToolsError(err instanceof Error ? err.message : String(err));
      },
    );
    return () => {
      ignore = true;
    };
  }, [client, repoPath]);

  const editor = editorDraft ?? settings?.editor ?? "";
  const terminal = terminalDraft ?? settings?.terminal ?? "";

  // Saved on blur or Enter, like every other setting (#1017). A refused command keeps its typed
  // text, with the reason below, so it can be fixed rather than typed again.
  const commit = async (field: "editor" | "terminal") => {
    const draft = field === "editor" ? editorDraft : terminalDraft;
    if (settings === null || draft === null) return;
    const clear = field === "editor" ? setEditorDraft : setTerminalDraft;
    const value = draft.trim() || null;
    if (value === settings[field]) {
      clear(null);
      return;
    }
    if (await save({ ...settings, [field]: value })) clear(null);
  };
  const commandInput = (field: "editor" | "terminal", placeholder: string) => (props: FieldControlProps) => (
    <input
      {...props}
      type="text"
      spellCheck={false}
      placeholder={placeholder}
      value={field === "editor" ? editor : terminal}
      disabled={settings === null}
      onChange={(event) => (field === "editor" ? setEditorDraft : setTerminalDraft)(event.target.value)}
      onBlur={() => void commit(field)}
      onKeyDown={(event) => {
        if (event.key === "Enter") void commit(field);
      }}
    />
  );

  return (
    <PreferencesSection title="External tools">
      <div className={styles.form}>
        <Field label="Editor command" hint="Placeholders: {file}, {line}, {dir}">
          {commandInput("editor", "System default app")}
        </Field>
        <Field label="Terminal command" hint="Placeholder: {dir}">
          {commandInput("terminal", "System default terminal")}
        </Field>
        {error !== null && (
          <p role="alert" className={styles.problem}>
            {error}
          </p>
        )}
      </div>
      {repoPath !== null && (
        <>
          {gitToolsError !== null && (
            <p role="alert" className={styles.problem}>
              {gitToolsError}
            </p>
          )}
          {gitTools !== null && (
            <>
              <dl className={styles.gitTools}>
                <GitToolRow label="Diff tool" configKey="diff.tool" tool={gitTools.diffTool} />
                <GitToolRow label="Merge tool" configKey="merge.tool" tool={gitTools.mergeTool} />
              </dl>
              {(gitTools.diffTool === null || gitTools.mergeTool === null) && (
                <div>
                  <button
                    type="button"
                    onClick={() => {
                      setGitToolsError(null);
                      client
                        .openExternalUrl(GIT_TOOLS_GUIDE_URL)
                        .catch((err: unknown) =>
                          setGitToolsError(`Couldn't open the user guide: ${err instanceof Error ? err.message : String(err)}`),
                        );
                    }}
                  >
                    Diff and merge tools in the user guide
                  </button>
                </div>
              )}
            </>
          )}
        </>
      )}
    </PreferencesSection>
  );
}

/** The user guide's section on the SSH program (#1264). */
const SSH_PROGRAM_GUIDE_URL = `${USER_GUIDE_URL}external-tools/#ssh-program`;

const errorText = (err: unknown) => (err instanceof Error ? err.message : String(err));

/**
 * "SSH": the SSH program for SSH remotes (#1264), in both hosts. Saved on blur or Enter like the
 * editor command; a program the host can't find is refused and stays in the field with the
 * reason.
 */
export function SshSection({ client }: { client: RepoClient }) {
  // `undefined` while loading.
  const [saved, setSaved] = useState<string | null | undefined>(undefined);
  // Local edit; `null` until the user types, so the saved program shows until then.
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let ignore = false;
    client.getSshSettings().then(
      (settings) => {
        if (!ignore) setSaved(settings.program);
      },
      (err: unknown) => {
        if (ignore) return;
        setSaved(null);
        setError(errorText(err));
      },
    );
    return () => {
      ignore = true;
    };
  }, [client]);

  const commit = async () => {
    if (saved === undefined || draft === null) return;
    const program = draft.trim() || null;
    if (program === saved) {
      setDraft(null);
      return;
    }
    try {
      await client.setSshSettings({ program });
      setSaved(program);
      setDraft(null);
      setError(null);
    } catch (err) {
      setError(errorText(err));
    }
  };

  return (
    <PreferencesSection title="SSH">
      <div className={styles.form}>
        <Field
          label="SSH program"
          hint="Empty: Browsitory's built-in SSH, with your SSH agent. A program such as ssh or plink uses your own SSH setup: ~/.ssh/config, ProxyJump, hardware keys."
        >
          {(props) => (
            <input
              {...props}
              type="text"
              spellCheck={false}
              placeholder="Built-in"
              value={draft ?? saved ?? ""}
              disabled={saved === undefined}
              onChange={(event) => setDraft(event.target.value)}
              onBlur={() => void commit()}
              onKeyDown={(event) => {
                if (event.key === "Enter") void commit();
              }}
            />
          )}
        </Field>
        {error !== null && (
          <p role="alert" className={styles.problem}>
            {error}
          </p>
        )}
      </div>
      <div>
        <button
          type="button"
          onClick={() => {
            client
              .openExternalUrl(SSH_PROGRAM_GUIDE_URL)
              .catch((err: unknown) => setError(`Couldn't open the user guide: ${errorText(err)}`));
          }}
        >
          SSH program in the user guide
        </button>
      </div>
    </PreferencesSection>
  );
}
