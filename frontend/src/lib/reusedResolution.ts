// git's rerere (#1404): a conflicted file it resolved with a resolution recorded earlier.

/** What a conflicted file rerere resolved holds, and how to keep it. */
export const reusedResolutionReason =
  "This conflict was resolved with a resolution recorded earlier (git's rerere): the file on disk " +
  "holds it, with no conflict markers left. Check it, then mark it resolved to keep it.";
