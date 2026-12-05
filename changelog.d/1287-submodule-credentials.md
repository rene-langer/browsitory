### Submodule sign-in

- Added: Add submodule takes a username and token for a private HTTPS repository, as Clone
  does, and opens those fields when the repository asks for one; the token is saved once the
  submodule is added (#1287).
- Fixed: updating a submodule (Update, Update all, also recursively, and a clone's submodules)
  ignored your SSH agent and saved HTTPS tokens, so a private submodule failed with a raw
  authentication error. An HTTPS submodule now uses the token saved for a remote on the same
  server, an SSH one your SSH agent; without a token the message says so (#1287).
- Fixed: on Windows, Add submodule with a relative URL (`../lib.git`) failed with "failed to
  resolve address for C" when the repository's remote was a local path written with
  backslashes (#1290).
