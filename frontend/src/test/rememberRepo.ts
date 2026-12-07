import { readAutoFetchOverride, writeAutoFetchOverride } from "../lib/autoFetch";
import { readCommitDraft, writeCommitDraft } from "../lib/commitDraftStorage";
import { readCommitMessages, recordCommitMessage } from "../lib/commitMessageHistory";
import { readFetchPrune, writeFetchPrune } from "../lib/fetchPrune";
import { readRecentBranches, recordRecentBranch } from "../lib/recentBranches";
import { readRecentSearches, writeRecentSearches } from "../lib/recentSearches";
import { readTagOrder, writeTagOrder } from "../lib/tagSort";

// A repository's web storage entries (#1096), written and read through each module's own
// functions, so a renamed storage key fails the tests that use these.
export function rememberRepo(path: string): void {
  writeRecentSearches(path, ["fix"]);
  recordCommitMessage(path, "Fix the build");
  recordRecentBranch(path, "main");
  writeFetchPrune(path, true);
  writeAutoFetchOverride(path, 10);
  writeCommitDraft(path, { message: "wip: half-typed", lastSeeded: "" });
  writeTagOrder(path, "version");
}

export function remembered(path: string) {
  return {
    searches: readRecentSearches(path),
    messages: readCommitMessages(path),
    branches: readRecentBranches(path),
    prune: readFetchPrune(path),
    autoFetch: readAutoFetchOverride(path),
    draft: readCommitDraft(path)?.message ?? null,
    tagOrder: readTagOrder(path),
  };
}

export const NOTHING = { searches: [], messages: [], branches: [], prune: null, autoFetch: null, draft: null, tagOrder: null };
export const SOMETHING = {
  searches: ["fix"],
  messages: ["Fix the build"],
  branches: ["main"],
  prune: true,
  autoFetch: 10,
  draft: "wip: half-typed",
  tagOrder: "version",
};
