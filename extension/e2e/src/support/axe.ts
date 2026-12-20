import axe from "axe-core";

// axe-core in the extension's real webview (#1458): unlike the Vitest checks
// (frontend/src/test/axe.ts), it sees the layout and VSCode's theme colours, so `color-contrast`
// runs here.

/**
 * Violations the checks accept, each for a reason. Keep in sync with `KNOWN_VIOLATIONS` in
 * frontend/src/test/axe.ts and e2e/support/axe.ts.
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

/** The script that loads axe-core into the page, unless it is there already. */
export function axeInstallScript(): string {
  return `if (!("axe" in window)) { ${axe.source} }`;
}

/**
 * An expression that runs axe over the page and resolves to its serious and critical
 * violations, less `KNOWN_VIOLATIONS`, one line each: rule, impact, help and the elements.
 */
export function axeRunScript(): string {
  return `(async () => {
    const known = ${JSON.stringify(KNOWN_VIOLATIONS)};
    const results = await window.axe.run(document, { resultTypes: ["violations"], elementRef: true });
    return results.violations
      .filter((violation) => violation.impact === "serious" || violation.impact === "critical")
      .map((violation) => {
        const exempt = known.filter((entry) => entry.rule === violation.id);
        const nodes = violation.nodes.filter(
          (node) => !exempt.some((entry) => node.element instanceof Element && node.element.matches(entry.selector)),
        );
        const targets = nodes.map((node) => node.html.slice(0, 160) + " (" + (node.failureSummary || "").replace(/\\s+/g, " ").trim() + ")").join(", ");
        return nodes.length === 0 ? "" : violation.id + " (" + violation.impact + "): " + violation.help + " — " + targets;
      })
      .filter((line) => line !== "");
  })()`;
}
