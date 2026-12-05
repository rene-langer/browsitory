### Proxies, push settings and annotated tags

- Fixed: fetch, pull, push, clone and submodule transfers ignored the proxy git uses
  (`remote.<name>.proxy`, `http.proxy`, `https_proxy`) and `http.sslVerify`; on Linux they also
  ignored `http.sslCAInfo` and `http.sslCAPath` (#1294).
- Fixed: Push sent the branch to its upstream's remote, ignoring `branch.<name>.pushRemote` and
  `remote.pushDefault`; every Push entry point now pushes there and names it (#1295).
- Fixed: Push ignored `push.followTags` (annotated tags on the pushed commits now go along) and
  `push.autoSetupRemote` (a new branch is now published without the Push to… dialog) (#1296).
- Added: an annotated tag's tagger, date and message show in the Tags panel's and the graph
  badge's tooltip and in a Tag section of the commit details (#1297).
- Added: annotated tags are signed when `tag.gpgSign` or `tag.forceSignAnnotated` is set, and a
  signed tag's signature status shows in its Tag section (#1298).
