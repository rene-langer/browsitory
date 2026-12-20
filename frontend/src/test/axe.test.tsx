import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { seriousViolations } from "./axe";

// The axe helper itself (#1458): it reports what it should, and lets through only the known cases.
describe("seriousViolations", () => {
  it("reports a button without a name", async () => {
    render(<button type="button" />);
    expect(await seriousViolations()).toEqual([expect.stringMatching(/^button-name \(critical\)/)]);
  });

  it("reports a control nested in an option of another listbox", async () => {
    render(
      <ul role="listbox" aria-label="Fruit">
        <li role="option" aria-selected="false">
          Apple <button type="button">Eat</button>
        </li>
      </ul>,
    );
    expect(await seriousViolations()).toEqual([expect.stringMatching(/^nested-interactive \(serious\)/)]);
  });

  it("lets through the changes lists' rows (#1503)", async () => {
    render(
      <ul role="listbox" aria-label="Unstaged changes" tabIndex={0}>
        <li role="option" aria-selected="false">
          a.txt <button type="button">Stage</button>
        </li>
      </ul>,
    );
    expect(await seriousViolations()).toEqual([]);
  });

  it("passes a page with nothing wrong", async () => {
    render(<button type="button">Fetch</button>);
    expect(await seriousViolations()).toEqual([]);
  });
});
