import type { DateFormat, TimeFormat } from "../ipc/RepoClient";

/** Preferences → Appearance → Date format and Time (#675, #1255). */
export interface DateStyle {
  date: DateFormat;
  time: TimeFormat;
}

function dateStyleOf(format: DateFormat | DateStyle): DateStyle {
  return typeof format === "string" ? { date: format, time: "System" } : format;
}

/**
 * One date formatter for the whole app (#675), following Preferences → Appearance → Date format
 * and Time: `Iso` is `YYYY-MM-DD HH:MM` in local time, `System` the locale's short date and time
 * (`Intl.DateTimeFormat` with the operating system's or webview's locale, or `locale`). Neither
 * shows seconds. The time is 12-hour (`2:05 PM`) or 24-hour when chosen (#1255); otherwise ISO
 * dates keep ISO 8601's 24 hours and the locale's date its own clock.
 */
export function formatAbsoluteDate(
  timestampSeconds: number,
  format: DateFormat | DateStyle = "Iso",
  locale?: string,
): string {
  const { date: dateFormat, time } = dateStyleOf(format);
  const date = new Date(timestampSeconds * 1000);
  if (dateFormat === "System") {
    const clock = time === "System" ? {} : { hour12: time === "H12" };
    return new Intl.DateTimeFormat(locale, { dateStyle: "short", timeStyle: "short", ...clock }).format(date);
  }
  const pad = (n: number) => String(n).padStart(2, "0");
  const day = formatShortDate(timestampSeconds);
  if (time === "H12") {
    const hours = date.getHours() % 12 === 0 ? 12 : date.getHours() % 12;
    return `${day} ${hours}:${pad(date.getMinutes())} ${date.getHours() < 12 ? "AM" : "PM"}`;
  }
  return `${day} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** The date alone, for narrow columns: local `YYYY-MM-DD`, or the locale's short date. */
export function formatShortDate(timestampSeconds: number, format: DateFormat | DateStyle = "Iso", locale?: string): string {
  const date = new Date(timestampSeconds * 1000);
  if (dateStyleOf(format).date === "System") return new Intl.DateTimeFormat(locale, { dateStyle: "short" }).format(date);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ["year", 365 * 24 * 3600],
  ["month", 30 * 24 * 3600],
  ["day", 24 * 3600],
  ["hour", 3600],
  ["minute", 60],
];

/**
 * "3 days ago"-style label for a Unix-seconds timestamp, relative to `nowMs`. English unless a
 * `locale` is given, like the rest of the interface (#675).
 */
export function formatRelativeDate(timestampSeconds: number, nowMs: number = Date.now(), locale = "en"): string {
  const diffSeconds = Math.round(timestampSeconds - nowMs / 1000);
  const formatter = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });
  for (const [unit, seconds] of UNITS) {
    if (Math.abs(diffSeconds) >= seconds) {
      return formatter.format(Math.trunc(diffSeconds / seconds), unit);
    }
  }
  return formatter.format(0, "second");
}

const COMPACT_UNITS: [string, number][] = [
  ["y", 365 * 24 * 3600],
  ["mo", 30 * 24 * 3600],
  ["w", 7 * 24 * 3600],
  ["d", 24 * 3600],
  ["h", 3600],
  ["m", 60],
];

/**
 * How long ago in a few characters ("5m", "3h", "2d", "3w", "4mo", "1y"; "now" under a minute
 * or ahead of the clock), for the history's date column (#1004). The full date goes in a tooltip.
 */
export function formatCompactAge(timestampSeconds: number, nowMs: number = Date.now()): string {
  const age = nowMs / 1000 - timestampSeconds;
  for (const [unit, seconds] of COMPACT_UNITS) {
    if (age >= seconds) return `${Math.floor(age / seconds)}${unit}`;
  }
  return "now";
}
