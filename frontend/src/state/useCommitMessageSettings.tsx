import { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
import {
  COMMIT_MESSAGE_COLUMNS,
  DEFAULT_COMMIT_MESSAGE_SETTINGS,
  MAX_BODY_RULERS,
  type CommitMessageSettings,
  type RepoClient,
} from "../ipc/RepoClient";

export interface CommitMessageSettingsApi {
  settings: CommitMessageSettings;
  update(partial: Partial<CommitMessageSettings>): void;
  error: string | null;
  dismissError(): void;
}

export function clampColumn(value: number, fallback: number): number {
  if (!Number.isFinite(value)) return fallback;
  return Math.min(Math.max(Math.round(value), COMMIT_MESSAGE_COLUMNS.min), COMMIT_MESSAGE_COLUMNS.max);
}

/**
 * The ruler columns as the backend keeps them (#1259): each a whole column in range, in order,
 * each once, at most `MAX_BODY_RULERS` (the lowest). A list that isn't one is no column.
 */
export function clampColumns(columns: unknown): number[] {
  if (!Array.isArray(columns)) return [];
  const clamped = columns
    .filter((column): column is number => typeof column === "number" && Number.isFinite(column))
    .map((column) => clampColumn(column, column));
  return [...new Set(clamped)].sort((a, b) => a - b).slice(0, MAX_BODY_RULERS);
}

function clamp(settings: CommitMessageSettings): CommitMessageSettings {
  return {
    summaryLimit: clampColumn(settings.summaryLimit, DEFAULT_COMMIT_MESSAGE_SETTINGS.summaryLimit),
    bodyRulers: clampColumns(settings.bodyRulers),
    showRuler: settings.showRuler,
    spellCheck: typeof settings.spellCheck === "boolean" ? settings.spellCheck : DEFAULT_COMMIT_MESSAGE_SETTINGS.spellCheck,
  };
}

/** The commit message counter, ruler and spell check settings, loaded once and saved on every update. */
export function useCommitMessageSettings(client: RepoClient): CommitMessageSettingsApi {
  const [settings, setSettings] = useState<CommitMessageSettings>(DEFAULT_COMMIT_MESSAGE_SETTINGS);
  const [error, setError] = useState<string | null>(null);
  const latest = useRef(settings);
  useEffect(() => {
    latest.current = settings;
  }, [settings]);

  useEffect(() => {
    let cancelled = false;
    // `Promise.resolve().then` so a synchronous throw from the client is also swallowed.
    Promise.resolve()
      .then(() => client.getCommitMessageSettings())
      .then(
        (loaded) => {
          if (!cancelled) {
            const next = clamp(loaded);
            latest.current = next;
            setSettings(next);
          }
        },
        () => {}, // keep defaults; a missing/broken config must not block committing
      );
    return () => {
      cancelled = true;
    };
  }, [client]);

  const update = useCallback(
    (partial: Partial<CommitMessageSettings>) => {
      const previous = latest.current;
      const next = clamp({ ...previous, ...partial });
      latest.current = next;
      setSettings(next);
      Promise.resolve()
        .then(() => client.setCommitMessageSettings(next))
        .catch((err: unknown) => {
          setSettings(previous);
          latest.current = previous;
          setError(err instanceof Error ? err.message : String(err));
        });
    },
    [client],
  );

  const dismissError = useCallback(() => setError(null), []);

  return { settings, update, error, dismissError };
}

const fallback: CommitMessageSettingsApi = {
  settings: DEFAULT_COMMIT_MESSAGE_SETTINGS,
  update: () => {},
  error: null,
  dismissError: () => {},
};

export const CommitMessageSettingsContext = createContext<CommitMessageSettingsApi>(fallback);

export function useCommitMessageSettingsContext(): CommitMessageSettingsApi {
  return useContext(CommitMessageSettingsContext);
}
