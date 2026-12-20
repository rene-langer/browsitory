# Content guidelines

- Sentence case for buttons, menu items, headings and palette entries ("Continue rebase", "Open repository…").
- One noun per concept: "Stash", "Uncommitted changes" (everything not committed yet, in two
  groups: "Changes", not staged, and "Staged"), "Workspace" (a saved group of repositories).
- One verb per action: "Switch to" a branch, or "Switch to (detached)" for a commit or tag; labels
  never say "Checkout" or "check out". The release notes are "What's new" everywhere.
- Disabled actions say why in visible text near the control, tied with `aria-describedby`; `title` alone is not enough.
- Errors name what failed and the next step; keep raw backend text as the message and add a plain-language `hint`.
- Positive results go to the toast region (`useToasts`), not to layout-shifting banners.
- Keyboard shortcuts render the platform modifier (⌘ on Apple, Ctrl elsewhere).
- English only (#1461): no translations before 1.0 (#1508 collects what one would take). Dates
  go through `lib/formatDate.ts` and numbers through `lib/formatNumber.ts`, never `toLocaleString`
  or an `Intl` formatter of their own, so both follow the Date format preference
  (`docs/ARCHITECTURE.md`, "Language, dates and numbers").

The last known Title Case labels ("Pull Requests", "Uncommitted Changes", "Release Notes",
"New Workspace" / "Edit Workspace", "Choose Root Folder") were changed to sentence case in #320.
New labels follow the rules above.
