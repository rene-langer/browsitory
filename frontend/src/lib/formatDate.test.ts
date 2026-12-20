import { describe, expect, it } from "vitest";
import { formatAbsoluteDate, formatCompactAge, formatRelativeDate, formatShortDate, formatTime } from "./formatDate";

describe("formatDate", () => {
  it("formats a relative date in days", () => {
    const now = Date.UTC(2026, 0, 10);
    expect(formatRelativeDate(now / 1000 - 3 * 86400, now, "en")).toBe("3 days ago");
  });

  it("formats a short local date as YYYY-MM-DD", () => {
    const ts = new Date(2026, 4, 7, 12).getTime() / 1000;
    expect(formatShortDate(ts)).toBe("2026-05-07");
  });

  it("formats an absolute local date-time as YYYY-MM-DD HH:MM, like the graph's dates (#641)", () => {
    const ts = new Date(2026, 8, 8, 21, 5, 30).getTime() / 1000;
    expect(formatAbsoluteDate(ts)).toBe("2026-09-08 21:05");
    expect(formatAbsoluteDate(new Date(2026, 0, 2, 3, 4).getTime() / 1000)).toBe("2026-01-02 03:04");
  });
});

// #675: one formatter, with the "Date format" preference: ISO (the default) or the system's.
describe("formatDate with a date format", () => {
  const ts = new Date(2026, 10, 11, 14, 5, 30).getTime() / 1000;
  const system = (options: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat("en-GB", options).format(new Date(ts * 1000));

  it("is ISO without a format, and with Iso", () => {
    expect(formatAbsoluteDate(ts, "Iso")).toBe("2026-11-11 14:05");
    expect(formatShortDate(ts, "Iso")).toBe("2026-11-11");
  });

  it("uses the locale's short date and time for System, without seconds", () => {
    expect(formatAbsoluteDate(ts, "System", "en-GB")).toBe(system({ dateStyle: "short", timeStyle: "short" }));
    expect(formatAbsoluteDate(ts, "System", "en-GB")).not.toContain(":30");
    expect(formatShortDate(ts, "System", "en-GB")).toBe(system({ dateStyle: "short" }));
    expect(formatShortDate(ts, "System", "en-GB")).toBe("11/11/2026");
  });

  it("says relative dates in English, like the rest of the interface", () => {
    const now = Date.UTC(2026, 0, 10);
    expect(formatRelativeDate(now / 1000 - 3 * 86400, now)).toBe("3 days ago");
    expect(formatRelativeDate(now / 1000 - 2 * 3600, now)).toBe("2 hours ago");
  });
});

describe("formatCompactAge (#1004)", () => {
  const now = Date.UTC(2026, 10, 15, 12, 0, 0);
  const ago = (seconds: number) => formatCompactAge(now / 1000 - seconds, now);

  it("says how long ago in a few characters, for the history's date column", () => {
    expect(ago(30)).toBe("now");
    expect(ago(5 * 60)).toBe("5m");
    expect(ago(3 * 3600)).toBe("3h");
    expect(ago(3 * 86400)).toBe("3d");
    expect(ago(20 * 86400)).toBe("2w");
    expect(ago(45 * 86400)).toBe("1mo");
    expect(ago(400 * 86400)).toBe("1y");
  });

  it("says now for a time ahead of the clock", () => {
    expect(ago(-3600)).toBe("now");
  });
});

// #1255: 12- or 24-hour times. "System" follows the date format: the locale's clock for System
// dates, 24 hours for ISO dates (ISO 8601's own), so nothing changes until a clock is chosen.
describe("formatAbsoluteDate with a time format", () => {
  const afternoon = new Date(2026, 10, 11, 14, 5, 30).getTime() / 1000;
  const night = new Date(2026, 10, 11, 0, 5).getTime() / 1000;
  const intl = (locale: string, options: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat(locale, { dateStyle: "short", timeStyle: "short", ...options }).format(
      new Date(afternoon * 1000),
    );

  it("writes ISO dates with a 12-hour clock when asked", () => {
    expect(formatAbsoluteDate(afternoon, { date: "Iso", time: "H12" })).toBe("2026-11-11 2:05 PM");
    expect(formatAbsoluteDate(night, { date: "Iso", time: "H12" })).toBe("2026-11-11 12:05 AM");
  });

  it("keeps ISO dates on 24 hours for the 24-hour clock and the system's", () => {
    expect(formatAbsoluteDate(afternoon, { date: "Iso", time: "H24" })).toBe("2026-11-11 14:05");
    expect(formatAbsoluteDate(afternoon, { date: "Iso", time: "System" })).toBe("2026-11-11 14:05");
    expect(formatAbsoluteDate(night, { date: "Iso", time: "H24" })).toBe("2026-11-11 00:05");
  });

  it("gives the system's date the chosen clock", () => {
    expect(formatAbsoluteDate(afternoon, { date: "System", time: "H12" }, "en-GB")).toBe(intl("en-GB", { hour12: true }));
    expect(formatAbsoluteDate(afternoon, { date: "System", time: "H12" }, "en-GB")).toMatch(/pm/i);
    expect(formatAbsoluteDate(afternoon, { date: "System", time: "H24" }, "en-US")).toBe(intl("en-US", { hour12: false }));
    expect(formatAbsoluteDate(afternoon, { date: "System", time: "H24" }, "en-US")).not.toMatch(/pm/i);
    expect(formatAbsoluteDate(afternoon, { date: "System", time: "System" }, "en-US")).toBe(intl("en-US", {}));
  });

  it("formats the date alone the same whatever the clock", () => {
    expect(formatShortDate(afternoon, { date: "Iso", time: "H12" })).toBe("2026-11-11");
    expect(formatShortDate(afternoon, { date: "System", time: "H12" }, "en-GB")).toBe("11/11/2026");
  });
});

// #1460: the operation log shows seconds; with them, dates and times follow the same preferences.
describe("formatAbsoluteDate and formatTime with seconds", () => {
  const afternoon = new Date(2026, 10, 11, 14, 5, 30).getTime() / 1000;
  const intl = (locale: string, options: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat(locale, options).format(new Date(afternoon * 1000));

  it("adds the seconds to an ISO date-time on either clock", () => {
    expect(formatAbsoluteDate(afternoon, { date: "Iso", time: "H24" }, undefined, { seconds: true })).toBe(
      "2026-11-11 14:05:30",
    );
    expect(formatAbsoluteDate(afternoon, { date: "Iso", time: "H12" }, undefined, { seconds: true })).toBe(
      "2026-11-11 2:05:30 PM",
    );
  });

  it("adds the seconds to the system's date-time", () => {
    expect(formatAbsoluteDate(afternoon, { date: "System", time: "H24" }, "en-US", { seconds: true })).toBe(
      intl("en-US", { dateStyle: "short", timeStyle: "medium", hour12: false }),
    );
  });

  it("writes the time of day alone, as the date-time writes it", () => {
    expect(formatTime(afternoon, { date: "Iso", time: "H24" })).toBe("14:05");
    expect(formatTime(afternoon, { date: "Iso", time: "H24" }, undefined, { seconds: true })).toBe("14:05:30");
    expect(formatTime(afternoon, { date: "Iso", time: "System" }, undefined, { seconds: true })).toBe("14:05:30");
    expect(formatTime(afternoon, { date: "Iso", time: "H12" }, undefined, { seconds: true })).toBe("2:05:30 PM");
    expect(formatTime(afternoon, { date: "System", time: "System" }, "en-US", { seconds: true })).toBe(
      intl("en-US", { timeStyle: "medium" }),
    );
    expect(formatTime(afternoon, { date: "System", time: "H24" }, "en-US")).toBe(
      intl("en-US", { timeStyle: "short", hour12: false }),
    );
  });
});
