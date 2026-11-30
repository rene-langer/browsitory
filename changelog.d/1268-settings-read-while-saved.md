### Settings file on Windows

- Fixed: reading the settings while another window saved them, or while another program (a
  virus scanner, a backup tool) had the file open, could fail on Windows with "Access is
  denied": reads now wait for the file, up to two seconds, as saves already did (#1268).
- Internal: the commit-menu helper of the Tauri E2E specs clicked a menu item that was still
  unavailable (`aria-disabled`) while the previous action refreshed, and the history-rewrite
  spec then waited for a revert that never started (#1269).
