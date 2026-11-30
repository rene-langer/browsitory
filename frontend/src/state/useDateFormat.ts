import { useMemo } from "react";
import type { DateStyle } from "../lib/formatDate";
import { useAppearanceSettingsContext } from "./useAppearanceSettings";

/**
 * Preferences → Appearance → Date format (#675) and Time (#1255), for
 * `formatAbsoluteDate`/`formatShortDate`.
 */
export function useDateFormat(): DateStyle {
  const { dateFormat, timeFormat = "System" } = useAppearanceSettingsContext().settings;
  return useMemo(() => ({ date: dateFormat, time: timeFormat }), [dateFormat, timeFormat]);
}
