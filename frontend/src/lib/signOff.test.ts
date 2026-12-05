import { afterEach, describe, expect, it } from "vitest";
import { readSignOff, writeSignOff } from "./signOff";

describe("Sign off choice (#1299)", () => {
  afterEach(() => localStorage.clear());

  it("is off until turned on, per repository", () => {
    expect(readSignOff("/repos/a")).toBe(false);

    writeSignOff("/repos/a", true);

    expect(readSignOff("/repos/a")).toBe(true);
    expect(readSignOff("/repos/b")).toBe(false);
  });

  it("turns off again", () => {
    writeSignOff("/repos/a", true);
    writeSignOff("/repos/a", false);

    expect(readSignOff("/repos/a")).toBe(false);
  });
});
