### Ways into Browsitory

- Added: VSCode's Explorer offers **Show Folder History in Browsitory** on folders: the
  repository's tab opens with that folder's history, as the desktop's Folder history does. On a
  repository's top folder it opens the repository (#1353).
- Added: a change in VSCode's Source Control view offers **Show Changes in Browsitory** (the
  uncommitted changes with that file selected, in the staged or unstaged list it was clicked in),
  **Show File History in Browsitory** and **Show Blame in Browsitory** (#1353).
- Added: **Blame of current file** in the desktop app's command palette: the blame of the file
  whose diff you clicked last, as of the selected commit, or as of HEAD in the uncommitted
  changes (#1340).
- Added: the Windows installers put a `browsitory.cmd` next to the app, so with the install
  folder on your `PATH`, `browsitory <folder>` opens repositories from cmd and PowerShell. The
  app's program keeps its name, `tauri-app.exe`, so updates and shortcuts are unaffected (#1339).
