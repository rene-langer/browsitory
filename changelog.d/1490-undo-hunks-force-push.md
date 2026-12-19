### Undo, hunk staging and force push safety

- Fixed: **Stage hunk**, **Unstage hunk** and **Discard hunk** act on the hunk as shown. If the
  file changed since its diff appeared (an editor saved it again), nothing is staged or discarded
  and the diff refreshes, as for the line actions (#1494).
- Fixed: force push no longer overwrites commits you never had. Its confirmation lists what the
  remote branch loses, earlier versions of your own commits apart from commits you never had
  locally (with their authors), and **Force push** stays off while there are such commits, as
  `git push --force-if-includes` refuses them. The push uses the lease the confirmation showed,
  so a fetch while it is open (for example **Fetch automatically**) makes it refuse instead of
  silently moving the lease (#1493).
- Fixed: Undo never takes back an operation other than the one it names. An operation whose
  state can't be saved for undo (a file that can't be read) is no longer run without an undo
  step; it is refused, and the message names the file. One that ran but couldn't be saved
  afterwards is reported, and its notification's Undo says it can't take it back instead of
  undoing the operation before. The notification's and the toolbar's Undo change nothing when
  another step, also from another window, became the newest (#1490).
