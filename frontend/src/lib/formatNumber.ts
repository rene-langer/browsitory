import type { DateFormat } from "../ipc/RepoClient";
import type { DateStyle } from "./formatDate";

/**
 * A number in the interface (#1461), by the date format's locale rule: with ISO dates (the
 * default) English digits, as the interface is English; with the system's dates the locale those
 * dates use (the operating system's or webview's, or `locale`).
 */
export function formatNumber(
  n: number,
  format: DateFormat | DateStyle = "Iso",
  options?: Intl.NumberFormatOptions,
  locale?: string,
): string {
  const dateFormat = typeof format === "string" ? format : format.date;
  return new Intl.NumberFormat(dateFormat === "System" ? locale : "en", options).format(n);
}
