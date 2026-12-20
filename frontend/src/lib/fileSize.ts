import type { DateFormat } from "../ipc/RepoClient";
import type { DateStyle } from "./formatDate";
import { formatNumber } from "./formatNumber";

/**
 * "512 B", "12.3 KB", "24.1 MB" (base 1024, one decimal above bytes), with the date format's
 * digits (`formatNumber`).
 */
export function formatBytes(n: number, format: DateFormat | DateStyle = "Iso", locale?: string): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB"];
  let value = n / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = { minimumFractionDigits: 1, maximumFractionDigits: 1, useGrouping: false };
  return `${formatNumber(value, format, digits, locale)} ${units[unit]}`;
}
