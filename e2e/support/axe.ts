import axe from "axe-core";
import { browser } from "@wdio/globals";

// axe-core in the app's real webview (#1458): unlike the Vitest checks (frontend/src/test/axe.ts),
// it sees the layout and the theme's colours, so `color-contrast` runs here.

/**
 * Violations the checks accept, each for a reason. Keep in sync with `KNOWN_VIOLATIONS` in
 * frontend/src/test/axe.ts and extension/e2e/src/support/axe.ts.
 */
const KNOWN_VIOLATIONS = [
  // #1503: the changes lists' rows keep their buttons inside role=option (ListRow.tsx).
  { rule: "nested-interactive", selector: '[role="listbox"][aria-label$="changes"] [role="option"]' },
  // An open folder of a tree holds its rows' group (the APG tree pattern), whose text axe counts
  // as the folder's visible label.
  { rule: "label-content-name-mismatch", selector: '[role="treeitem"][aria-expanded="true"]' },
  // #1510: with Wrap lines off, each hunk scrolls sideways, which the keyboard can't do.
  { rule: "scrollable-region-focusable", selector: '[data-wrap="false"] pre' },
];

/**
 * The page's serious and critical violations, less `KNOWN_VIOLATIONS`, one line each: rule,
 * impact, help and the offending elements. Injects axe-core first if the page lacks it (a reload
 * drops it).
 */
export async function seriousViolations(): Promise<string[]> {
  const present = await browser.execute(() => "axe" in window);
  if (!present) await browser.execute(axe.source);
  return browser.execute(async (known: { rule: string; selector: string }[]) => {
    const engine = (window as unknown as { axe: typeof axe }).axe;
    const results = await engine.run(document, { resultTypes: ["violations"], elementRef: true });
    return results.violations
      .filter((violation) => violation.impact === "serious" || violation.impact === "critical")
      .map((violation) => {
        const exempt = known.filter((entry) => entry.rule === violation.id);
        const nodes = violation.nodes.filter(
          (node) => !exempt.some((entry) => node.element instanceof Element && node.element.matches(entry.selector)),
        );
        const targets = nodes
          .map((node) => `${node.html.slice(0, 160)} (${(node.failureSummary ?? "").replace(/\s+/g, " ").trim()})`)
          .join(", ");
        return nodes.length === 0 ? "" : `${violation.id} (${violation.impact}): ${violation.help} — ${targets}`;
      })
      .filter((line) => line !== "");
  }, KNOWN_VIOLATIONS);
}

/** Pins the light or dark palette (`data-theme`, as the theme toggle does) and lets it apply. */
export async function setTheme(theme: "light" | "dark"): Promise<void> {
  await browser.execute((value: string) => {
    document.documentElement.dataset.theme = value;
  }, theme);
  await browser.execute(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
}
