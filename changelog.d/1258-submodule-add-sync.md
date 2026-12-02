### Submodules: add, sync, initialize all, update all

- Added: **Add submodule…** in the Submodules section's header (+) and the command palette: a
  URL, a folder and an optional branch. It clones the repository, writes `.gitmodules` and
  stages it with the gitlink, as `git submodule add [-b <branch>]` does. It refuses `file://`
  URLs, URLs holding a password, a folder that's taken or not inside the repository, and a
  folder beneath a symbolic link; a clone whose commit has a case collision or a link where it
  has folders is refused too, and a refused or failed add leaves the repository as it was. It
  records no undo entry (#1258).
- Added: the Submodules section's header menu (…) has **Sync**, **Initialize all** and **Update
  all**, each also recursively, and so does the command palette. Sync copies the URLs from
  `.gitmodules` into the configuration and the checked-out submodules' remotes, as `git
  submodule sync` does; Update all updates the initialized submodules, as `git submodule
  update` does. A submodule that fails is named, and the others are still done (#1262).
