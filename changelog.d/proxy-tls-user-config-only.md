### Proxy and certificate settings come from your own git config

- Changed: Browsitory reads the proxy and certificate settings (`http.proxy`,
  `remote.<name>.proxy`, `http.<url>.proxy`, `http.sslVerify`, `http.sslCAInfo`,
  `http.sslCAPath`) only from your global, XDG or system git config and git's environment
  variables (`https_proxy`, `GIT_SSL_NO_VERIFY`, `GIT_SSL_CAINFO` …), no longer from a
  repository's own `.git/config` or the files it includes. git still reads them from there. If
  you set one in a repository, move it to your global config, for example
  `git config --unset http.proxy` and `git config --global http.proxy <url>`; use
  `http.<url>.proxy` or `remote.<name>.proxy` there for a setting only some hosts or remotes need.
