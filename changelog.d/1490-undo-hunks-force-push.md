### Undo, hunk staging and force push safety

- Fixed: **Stage hunk**, **Unstage hunk** and **Discard hunk** act on the hunk as shown. If the
  file changed since its diff appeared (an editor saved it again), nothing is staged or discarded
  and the diff refreshes, as for the line actions (#1494).
