import { useCallback, useEffect, useMemo, useRef } from "react";
import type { RepoClient } from "../ipc/RepoClient";
import type { ZoomCommands } from "../lib/commands";
import { matchShortcut } from "../lib/keybindings";
import { logFailure } from "../lib/logger";
import { DEFAULT_ZOOM, nextZoom, readZoom, useZoom, writeZoom } from "../lib/zoom";

/**
 * The desktop window's zoom (#1459): applies the kept level (`lib/zoom.ts`) through
 * `RepoClient.setZoom` whenever it changes, and binds the zoom shortcuts for the whole window,
 * with or without a repository open, in text fields and dialogs too, as browsers do. `undefined`
 * where the host zooms itself (VSCode).
 */
export function useWindowZoom(client: RepoClient, enabled: boolean): (ZoomCommands & { setLevel(level: number): void }) | undefined {
  const level = useZoom();
  // The webview starts at 100 %: a kept 100 % needs no call.
  const applied = useRef(DEFAULT_ZOOM);

  useEffect(() => {
    if (!enabled || level === applied.current) return;
    applied.current = level;
    client.setZoom(level / 100).catch((error: unknown) => logFailure("Zooming the window failed", error));
  }, [client, enabled, level]);

  const onZoomIn = useCallback(() => writeZoom(nextZoom(readZoom(), 1)), []);
  const onZoomOut = useCallback(() => writeZoom(nextZoom(readZoom(), -1)), []);
  const onResetZoom = useCallback(() => writeZoom(DEFAULT_ZOOM), []);

  useEffect(() => {
    if (!enabled) return;
    function handleKeyDown(event: KeyboardEvent) {
      // A control that used the key (the shortcut recorder in Preferences) keeps it.
      if (event.defaultPrevented) return;
      const id = matchShortcut(event)?.id;
      const run = id === "zoom-in" ? onZoomIn : id === "zoom-out" ? onZoomOut : id === "zoom-reset" ? onResetZoom : null;
      if (run === null) return;
      event.preventDefault();
      run();
    }
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [enabled, onZoomIn, onZoomOut, onResetZoom]);

  return useMemo(
    () => (enabled ? { level, onZoomIn, onZoomOut, onResetZoom, setLevel: writeZoom } : undefined),
    [enabled, level, onZoomIn, onZoomOut, onResetZoom],
  );
}
