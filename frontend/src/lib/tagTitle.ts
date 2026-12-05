import type { TagInfo } from "../ipc/RepoClient";
import { formatAbsoluteDate } from "./formatDate";

/** How many lines of an annotated tag's message its tooltip shows before "…". */
const TITLE_LINES = 6;

/**
 * An annotated tag's tooltip (#1297): "Tag <name>", the tagger and date, then the first lines of
 * its message. `null` for a lightweight tag, which has none of these.
 */
export function tagTitle(tag: TagInfo, dateFormat?: Parameters<typeof formatAbsoluteDate>[1]): string | null {
  if (!tag.annotated) return null;
  const lines = [`Tag ${tag.name}`];
  const when = tag.timestamp === null ? null : formatAbsoluteDate(tag.timestamp, dateFormat);
  const who = [tag.taggerName, when].filter((part) => part !== null && part !== "").join(", ");
  if (who !== "") lines.push(who);
  const message = (tag.message ?? "").trimEnd();
  if (message !== "") {
    const messageLines = message.split("\n");
    lines.push("", ...messageLines.slice(0, TITLE_LINES));
    if (messageLines.length > TITLE_LINES) lines.push("…");
  }
  return lines.join("\n");
}
