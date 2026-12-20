import axe from "axe-core";

/** A known violation, accepted only for the elements `selector` matches, and why. */
export interface KnownViolation {
  rule: string;
  selector: string;
  reason: string;
}

/**
 * Violations the checks accept. Keep each one narrow (one rule, the elements it is about), with
 * its reason or the issue that tracks it. Keep in sync with e2e/support/axe.ts and
 * extension/e2e/src/support/axe.ts.
 */
export const KNOWN_VIOLATIONS: readonly KnownViolation[] = [
  {
    rule: "nested-interactive",
    selector: '[role="listbox"][aria-label$="changes"] [role="option"]',
    reason:
      "#1503: the changes lists' rows keep their Stage/Unstage, Blame and Discard buttons inside " +
      "role=option (ListRow.tsx's documented exception); `s` and the menu are the keyboard's way",
  },
  {
    rule: "label-content-name-mismatch",
    selector: '[role="treeitem"][aria-expanded="true"]',
    reason: "an open folder of a tree holds its rows' group (the APG tree pattern), whose text axe counts as its label",
  },
  {
    rule: "scrollable-region-focusable",
    selector: '[data-wrap="false"] pre',
    reason: "#1510: with Wrap lines off, each hunk scrolls sideways, which the keyboard can't do",
  },
];

/**
 * axe-core's serious and critical violations under `root` (#1458), one line each: rule, help and
 * the offending elements, less `KNOWN_VIOLATIONS`. Minor and moderate findings (a missing
 * landmark around a fragment) are left to review. jsdom has no layout, so `color-contrast` can't
 * run here; the E2E suites check it in the real webviews.
 */
export async function seriousViolations(root: Element = document.body): Promise<string[]> {
  const results = await axe.run(root, {
    resultTypes: ["violations"],
    elementRef: true,
    rules: { "color-contrast": { enabled: false } },
  });
  return results.violations
    .filter((violation) => violation.impact === "serious" || violation.impact === "critical")
    .map((violation) => {
      const known = KNOWN_VIOLATIONS.filter((entry) => entry.rule === violation.id);
      const nodes = violation.nodes.filter(
        (node) => !known.some((entry) => node.element instanceof Element && node.element.matches(entry.selector)),
      );
      return { violation, nodes };
    })
    .filter(({ nodes }) => nodes.length > 0)
    .map(({ violation, nodes }) => {
      const targets = nodes.map((node) => node.target.join(" ")).join(", ");
      return `${violation.id} (${violation.impact}): ${violation.help} — ${targets}`;
    });
}
