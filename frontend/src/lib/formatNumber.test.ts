import { describe, expect, it } from "vitest";
import { formatNumber } from "./formatNumber";

// #1461: numbers follow the date format's locale rule. The interface is English, so ISO dates
// come with English digits; the system's dates with the system's.
describe("formatNumber", () => {
  it("groups in English without a format, and with ISO dates", () => {
    expect(formatNumber(1_234_567)).toBe("1,234,567");
    expect(formatNumber(1_234_567, "Iso", undefined, "de-DE")).toBe("1,234,567");
    expect(formatNumber(1_234_567, { date: "Iso", time: "H24" }, undefined, "de-DE")).toBe("1,234,567");
  });

  it("uses the locale with the system's dates, as they do", () => {
    expect(formatNumber(1_234_567, "System", undefined, "de-DE")).toBe("1.234.567");
    expect(formatNumber(1_234_567, { date: "System", time: "H12" }, undefined, "de-DE")).toBe("1.234.567");
    expect(formatNumber(1.5, "System", { minimumFractionDigits: 1, maximumFractionDigits: 1 }, "de-DE")).toBe("1,5");
  });

  it("passes the options on", () => {
    expect(formatNumber(1.25, "Iso", { minimumFractionDigits: 1, maximumFractionDigits: 1 })).toBe("1.3");
    expect(formatNumber(5120, "Iso", { useGrouping: false })).toBe("5120");
  });
});
