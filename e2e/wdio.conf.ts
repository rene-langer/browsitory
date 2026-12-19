import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
// These imports also register webdriverio's and @wdio/types's `declare global {
// namespace WebdriverIO { ... } }` augmentations, which `WebdriverIO.Config` below (and the
// element/browser globals `$`/`browser` used implicitly by the spec files) are typed against.
// Listing "webdriverio"/"@wdio/types" in tsconfig's `types` array doesn't do this, since that
// array only resolves entries under typeRoots (effectively `node_modules/@types/*`), and both
// packages ship their own types rather than `@types/*` packages.
import { SevereServiceError } from "webdriverio";
import "@wdio/types";
// Shared with the VSCode suite; see fixtureRepo.ts's header for why they live there.
import { acquireFixtureLock } from "../extension/e2e/src/support/fixtureLock";
import { initFixtureRepo, setTestIdentity } from "../extension/e2e/src/support/fixtureRepo";
import { isolateHome } from "../extension/e2e/src/support/isolatedHome";
import { FAKE_TOOL_HOME, needsFakeToolHome, prepareFakeToolHome } from "./support/fakeTool";
import { needsSigningHome, prepareSigningHome, SIGNING_HOME } from "./support/signingHome";
import { closeSharedForgeFixtureServer, startSharedForgeFixtureServer } from "./support/forgeFixtureServer";
import { git } from "./support/git";
import { registerDriverRestart } from "./support/session";
import { UI_TIMEOUT } from "./support/timeouts";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

// Path to the debug build produced by `cargo build --workspace` from the repo root.
const tauriAppBinary = path.resolve(__dirname, "../target/debug/tauri-app");

// Fixed fixture-repo path. This CANNOT be a freshly-`mktemp`'d path chosen at test-run time:
// `App.tsx` reads it from `import.meta.env.VITE_E2E_REPO_PATH`, a Vite env var that gets
// baked into `frontend/dist` at *frontend build time* (`pnpm --dir frontend build`), not at
// `wdio run` time — by the time this suite runs, the value is already frozen inside the
// built `tauri-app` binary. So the frontend must be built with
// `VITE_E2E_REPO_PATH=<this exact path>` *before* `cargo build --workspace` embeds
// `frontend/dist` (see the CI `e2e` job, and this file's `onPrepare` below).
const E2E_REPO_PATH = path.join(os.tmpdir(), "browsitory-e2e-repo");
const E2E_SECOND_REPO_PATH = path.join(os.tmpdir(), "browsitory-e2e-second-repo");
// A symbolic link to the second repo (#230), saved as a recent repository next to it, as an
// earlier version kept the spelling the user opened: the app lists the repository once.
const E2E_SECOND_REPO_LINK = path.join(os.tmpdir(), "browsitory-e2e-link-to-second");
const E2E_WORKSPACE_ROOT = path.join(os.tmpdir(), "browsitory-e2e-workspace-root");
const E2E_WORKSPACE_REPO_A = path.join(E2E_WORKSPACE_ROOT, "repo-a");
const E2E_WORKSPACE_REPO_B = path.join(E2E_WORKSPACE_ROOT, "repo-b");
const E2E_WORKSPACE_REPO_C = path.join(E2E_WORKSPACE_ROOT, "repo-c");
// A symbolic link to the workspace root (#1251): a second workspace is rooted there, and repo-b
// has a tab name, kept under its real path, that the editor lists the linked member by.
const E2E_WORKSPACE_LINK = path.join(os.tmpdir(), "browsitory-e2e-workspace-link");
const E2E_CONFIG_DIR = path.join(os.tmpdir(), "browsitory-e2e-config");
// Webview data root for the app under test (issue #99). Tauri on Linux keeps the webview's
// localStorage under `$XDG_DATA_HOME/<identifier>/` — by default the *real* app's
// `~/.local/share/com.browsitory.desktop/`, shared with any installed build and persisted across
// runs, so accordion open/closed state and palette history leaked into (and out of) the suite.
// Pointing XDG_DATA_HOME at a throwaway dir that `beforeSession` wipes gives every spec file a
// fresh, empty storage.
const E2E_DATA_HOME = path.join(os.tmpdir(), "browsitory-e2e-data-home");
const CREDENTIAL_CERT_DIR = path.join(os.tmpdir(), "browsitory-e2e-credential-cert");
const E2E_PARENT_SOURCE_PATH = path.join(os.tmpdir(), "browsitory-e2e-parent-source");
const E2E_SUBMODULE_REPO_PATH = path.join(os.tmpdir(), "browsitory-e2e-submodule");
const E2E_SUBMODULE_PATH = "deps/e2e-child";
// The run's HOME, XDG dirs, git global config and GnuPG home (#1112), see `onPrepare`.
const E2E_HOME = path.join(os.tmpdir(), "browsitory-e2e-home");
// Held from `onPrepare` to `onComplete`, so a second run can't delete these fixtures (#1144).
const E2E_FIXTURE_LOCK = path.join(os.tmpdir(), "browsitory-e2e.lock");
let releaseFixtureLock: (() => void) | undefined;
const CREDENTIAL_KEY_PATH = path.join(CREDENTIAL_CERT_DIR, "key.pem");
const CREDENTIAL_CERT_PATH = path.join(CREDENTIAL_CERT_DIR, "cert.pem");

// The app auto-opens E2E_REPO_PATH as soon as it launches (App.tsx's mount effect), and the
// app launches as part of establishing the WebDriver session — i.e. *before* any mocha
// `before`/`it` hook in the spec file gets to run. So the fixture repo has to exist on disk
// before the session starts, which means `onPrepare` (runs once, before any session) rather
// than a per-spec mocha `before` hook (runs after the session/app is already up).
// The set-up is shared with the VSCode suite (`initFixtureRepo`, #500).
function setupFixtureRepo(repoPath: string) {
  initFixtureRepo(repoPath, "e2e fixture repo\n");
}

function resetFixtureRepo() {
  fs.rmSync(E2E_REPO_PATH, { recursive: true, force: true });
  git(os.tmpdir(), "clone", E2E_PARENT_SOURCE_PATH, E2E_REPO_PATH);
  setTestIdentity(E2E_REPO_PATH);
  git(E2E_REPO_PATH, "config", "core.autocrlf", "false");
}

function setupSubmoduleFixture(repoPath: string) {
  initFixtureRepo(E2E_SUBMODULE_REPO_PATH, "e2e submodule\n");
  git(E2E_SUBMODULE_REPO_PATH, "add", ".");
  git(E2E_SUBMODULE_REPO_PATH, "commit", "-m", "e2e: seed submodule");
  git(repoPath, "-c", "protocol.file.allow=always", "submodule", "add", E2E_SUBMODULE_REPO_PATH, E2E_SUBMODULE_PATH);
  git(repoPath, "add", ".");
  git(repoPath, "commit", "-m", "e2e: add submodule");
}

function setupCredentialCertificate() {
  fs.rmSync(CREDENTIAL_CERT_DIR, { recursive: true, force: true });
  fs.mkdirSync(CREDENTIAL_CERT_DIR, { recursive: true });
  execFileSync("openssl", [
    "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", CREDENTIAL_KEY_PATH,
    "-out", CREDENTIAL_CERT_PATH, "-days", "1", "-subj", "/CN=localhost",
    "-addext", "subjectAltName=DNS:localhost",
  ], { stdio: "ignore" });
  // git2 initializes vendored OpenSSL from the process environment; repository-local
  // http.sslCAInfo is not consulted by that transport. This trusts only the ephemeral
  // loopback fixture certificate, without disabling TLS verification.
  process.env.SSL_CERT_FILE = CREDENTIAL_CERT_PATH;
  process.env.BROWSITORY_E2E_CREDENTIAL_KEY = CREDENTIAL_KEY_PATH;
  process.env.BROWSITORY_E2E_CREDENTIAL_CERT = CREDENTIAL_CERT_PATH;
}

// Keep track of the `tauri-driver` child process, following the official Tauri WebdriverIO
// example (https://v2.tauri.app/develop/tests/webdriver/example/webdriverio/) — tauri-driver
// isn't a WebdriverIO "service" (no @wdio/tauri-service is used here), so this config spawns
// and reaps it itself around each session.
//
// Hardening (#182): it runs in its own process group (`detached: true`), which also holds the
// WebKitWebDriver it starts and the app that one starts. tauri-driver answers SIGTERM by
// SIGKILLing WebKitWebDriver, which can then leave the app running; signalling the whole group
// takes all three. The group id is kept in a per-worktree file, so a later run can reap a group
// an aborted run left behind, and nothing else.
let tauriDriver: ChildProcess | undefined;
let exiting = false;
// The environment `beforeSession` starts tauri-driver with, kept for `restartTauriDriver`.
let driverEnv: NodeJS.ProcessEnv | undefined;
// When `beforeSession` handed over to WebdriverIO's session request; `before` logs the
// difference, so a slow or hanging session start shows up in the CI log (#182).
let sessionRequestedAt = 0;

const DRIVER_PORT = 4444;
const NATIVE_DRIVER_PORT = 4445;
// This worktree's tauri-driver process group (see above).
const DRIVER_GROUP_FILE = path.resolve(__dirname, "../target/e2e-tauri-driver.pgid");

function signalDriverGroup(pid: number, signal: NodeJS.Signals) {
  try {
    process.kill(-pid, signal);
  } catch {
    // ESRCH: the group is already gone.
  }
}

function forgetDriverGroup() {
  fs.rmSync(DRIVER_GROUP_FILE, { force: true });
}

// Synchronous last resort for the worker's exit handlers.
function killTauriDriverNow() {
  exiting = true;
  if (tauriDriver?.pid) {
    signalDriverGroup(tauriDriver.pid, "SIGKILL");
    forgetDriverGroup();
  }
}

// SIGTERM to the group, up to 5 s for tauri-driver to exit, then SIGKILL to the group: the app
// and WebKitWebDriver may outlive tauri-driver itself.
async function closeTauriDriver(): Promise<void> {
  exiting = true;
  const driver = tauriDriver;
  if (!driver?.pid) return;
  const pid = driver.pid;
  const exited =
    driver.exitCode !== null || driver.signalCode !== null
      ? Promise.resolve(true)
      : new Promise<boolean>((resolve) => driver.once("exit", () => resolve(true)));
  signalDriverGroup(pid, "SIGTERM");
  const inTime = await Promise.race([
    exited,
    new Promise<boolean>((resolve) => setTimeout(() => resolve(false), 5000)),
  ]);
  if (!inTime) console.warn(`[e2e] tauri-driver (pid ${pid}) ignored SIGTERM for 5 s; killing its group`);
  signalDriverGroup(pid, "SIGKILL");
  forgetDriverGroup();
  tauriDriver = undefined;
}

interface ProcInfo {
  pid: number;
  ppid: number;
  pgrp: number;
  argv: string[];
}

// This user's processes, from /proc (Linux only; elsewhere `undefined` and nothing is reaped).
function listOwnProcesses(): ProcInfo[] | undefined {
  const uid = process.getuid?.();
  if (process.platform !== "linux" || uid === undefined) return undefined;
  const result: ProcInfo[] = [];
  for (const entry of fs.readdirSync("/proc")) {
    if (!/^\d+$/.test(entry)) continue;
    try {
      if (fs.statSync(`/proc/${entry}`).uid !== uid) continue;
      const stat = fs.readFileSync(`/proc/${entry}/stat`, "utf8");
      // "pid (comm) state ppid pgrp …": comm may contain spaces and parentheses.
      const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
      const argv = fs.readFileSync(`/proc/${entry}/cmdline`, "utf8").split("\0").filter((arg) => arg !== "");
      result.push({ pid: Number(entry), ppid: Number(fields[1]), pgrp: Number(fields[2]), argv });
    } catch {
      // Exited meanwhile.
    }
  }
  return result;
}

function basenameOfArgv0(info: ProcInfo | undefined): string {
  return info?.argv[0] ? path.basename(info.argv[0]) : "";
}

// Started by WebDriver: tauri-driver runs the app with webview automation switched on.
function runsUnderAutomation(pid: number): boolean {
  try {
    const environ = fs.readFileSync(`/proc/${pid}/environ`, "utf8").split("\0");
    return environ.includes("TAURI_AUTOMATION=true") || environ.includes("TAURI_WEBVIEW_AUTOMATION=true");
  } catch {
    return false;
  }
}

function killLeftover(info: ProcInfo, why: string) {
  console.warn(`[e2e] killing a leftover ${why}: ${info.pid} ${info.argv.join(" ")}`);
  try {
    process.kill(info.pid, "SIGKILL");
  } catch {
    // Already gone.
  }
}

// Before a session (#182): reap what an earlier, aborted session left behind, and log it.
// Only ever:
// - the process group recorded in this worktree's DRIVER_GROUP_FILE, if its members are still
//   tauri-driver / WebKitWebDriver / this worktree's app;
// - this worktree's app binary (exact argv[0]) running under WebDriver automation whose
//   WebKitWebDriver is gone;
// - a WebKitWebDriver on the native driver port whose tauri-driver is gone.
// A live run (here or in another worktree) is never touched; a port it holds fails the session
// with a clear message instead (`assertPortFree`).
function reapLeftovers() {
  const processes = listOwnProcesses();
  if (!processes) {
    forgetDriverGroup();
    return;
  }
  const byPid = new Map(processes.map((info) => [info.pid, info]));
  const groupText = fs.existsSync(DRIVER_GROUP_FILE) ? fs.readFileSync(DRIVER_GROUP_FILE, "utf8").trim() : "";
  const group = /^\d+$/.test(groupText) ? Number(groupText) : undefined;
  if (group !== undefined) {
    const members = processes.filter((info) => info.pgrp === group);
    const ours = (info: ProcInfo) =>
      ["tauri-driver", "WebKitWebDriver"].includes(basenameOfArgv0(info)) || info.argv[0] === tauriAppBinary;
    if (members.length > 0 && members.every(ours)) {
      for (const info of members) console.warn(`[e2e] killing a leftover from an earlier session: ${info.pid} ${info.argv.join(" ")}`);
      signalDriverGroup(group, "SIGKILL");
    } else if (members.length > 0) {
      console.warn(`[e2e] not reaping process group ${group}: it no longer looks like this worktree's tauri-driver`);
    }
  }
  forgetDriverGroup();
  for (const info of processes) {
    const parent = basenameOfArgv0(byPid.get(info.ppid));
    if (info.argv[0] === tauriAppBinary && runsUnderAutomation(info.pid) && parent !== "WebKitWebDriver") {
      killLeftover(info, "app instance from an earlier WebDriver session");
    } else if (
      basenameOfArgv0(info) === "WebKitWebDriver" &&
      info.argv.includes(`--port=${NATIVE_DRIVER_PORT}`) &&
      parent !== "tauri-driver"
    ) {
      killLeftover(info, "WebKitWebDriver without its tauri-driver");
    }
  }
}

function portAccepts(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = net.connect({ port, host: "127.0.0.1" }, () => {
      socket.end();
      resolve(true);
    });
    socket.on("error", () => {
      socket.destroy();
      resolve(false);
    });
  });
}

// After reaping, the driver ports must be free (killed processes get up to 3 s to let go).
// Anything still listening belongs to someone else — another E2E run, or a tauri-driver
// started by hand — and is not ours to kill.
async function assertPortFree(port: number) {
  const deadline = Date.now() + 3000;
  while (await portAccepts(port)) {
    if (Date.now() >= deadline) {
      throw new Error(
        `[e2e] port ${port} is in use by another process (another E2E run, or a tauri-driver / ` +
          `WebKitWebDriver started elsewhere). Stop it and run the suite again.`,
      );
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

// Poll until something is listening on 127.0.0.1:4444, rather than assuming `tauri-driver` is
// ready right after `spawn()` returns. WebdriverIO's own session-creation retries mask this
// most of the time, but a cold CI runner is slower than a local box, and a plausible flake
// class is cheap to remove outright: retry a raw TCP connect for a few seconds before letting
// `beforeSession` return (and WebdriverIO proceed to actually create the session).
function waitForPort(port: number, host: string, timeoutMs: number): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  return new Promise((resolve, reject) => {
    const attempt = () => {
      const socket = net.connect({ port, host }, () => {
        socket.end();
        resolve();
      });
      socket.on("error", () => {
        socket.destroy();
        if (Date.now() >= deadline) {
          reject(new Error(`Timed out waiting for ${host}:${port} to accept connections`));
          return;
        }
        setTimeout(attempt, 100);
      });
    };
    attempt();
  });
}

// Reaps leftovers, starts tauri-driver in its own process group and waits until it and the
// WebKitWebDriver it starts accept connections. Logs each step's pid and port, so a session
// start that hangs shows how far it got (#457).
async function startTauriDriver(): Promise<void> {
  // TAURI_DRIVER_PATH: set by `onPrepare` before it points HOME at a temp dir (so
  // `os.homedir()` no longer finds ~/.cargo/bin).
  const driverPath = process.env.TAURI_DRIVER_PATH ?? path.resolve(os.homedir(), ".cargo", "bin", "tauri-driver");
  reapLeftovers();
  await assertPortFree(DRIVER_PORT);
  await assertPortFree(NATIVE_DRIVER_PORT);
  exiting = false;
  const startedAt = Date.now();
  const driver = spawn(driverPath, [], {
    stdio: [null, process.stdout, process.stderr],
    env: driverEnv,
    // Its own process group, see `closeTauriDriver`.
    detached: true,
  });
  tauriDriver = driver;
  if (driver.pid) fs.writeFileSync(DRIVER_GROUP_FILE, `${driver.pid}\n`);
  console.log(`[e2e] tauri-driver spawned: pid ${driver.pid}`);
  driver.on("error", (error) => {
    console.error("tauri-driver error:", error);
    process.exit(1);
  });
  driver.on("exit", (code) => {
    // A driver replaced by `restartTauriDriver` may exit late; only the current one counts.
    if (!exiting && tauriDriver === driver) {
      console.error("tauri-driver exited with code:", code);
      process.exit(1);
    }
  });
  // tauri-driver listens on 4444 and starts WebKitWebDriver on 4445; a session request sent
  // before the native driver accepts can stall (#182).
  await waitForPort(DRIVER_PORT, "127.0.0.1", 10_000);
  console.log(`[e2e] tauri-driver listening on ${DRIVER_PORT} after ${Date.now() - startedAt} ms`);
  await waitForPort(NATIVE_DRIVER_PORT, "127.0.0.1", 10_000);
  console.log(`[e2e] WebKitWebDriver listening on ${NATIVE_DRIVER_PORT} after ${Date.now() - startedAt} ms`);
}

// Kills tauri-driver's whole process group (WebKitWebDriver and any app it started too) and
// starts a fresh one with the same environment, keeping the app's data and the fixture repo.
// For `reloadSessionWithRetry` (support/session.ts), when a new session hangs (#457).
async function restartTauriDriver(): Promise<void> {
  console.warn("[e2e] restarting tauri-driver");
  await closeTauriDriver();
  await startTauriDriver();
}
registerDriverRestart(restartTauriDriver);

// The app processes in the current tauri-driver's process group, for the session logs.
function appPids(): string {
  const group = tauriDriver?.pid;
  const pids = (listOwnProcesses() ?? [])
    .filter((info) => info.argv[0] === tauriAppBinary && info.pgrp === group)
    .map((info) => info.pid);
  return pids.length > 0 ? pids.join(", ") : "none found";
}

function onShutdown(fn: () => void) {
  const cleanup = () => {
    try {
      fn();
    } finally {
      process.exit();
    }
  };
  process.on("exit", cleanup);
  process.on("SIGINT", cleanup);
  process.on("SIGTERM", cleanup);
  process.on("SIGHUP", cleanup);
}
onShutdown(() => killTauriDriverNow());

// WebdriverIO logs an error thrown by a launcher hook and starts the specs anyway, unless it is
// a SevereServiceError (#1144): a run that couldn't take the fixture lock, or found the driver
// ports taken or the app not built, must stop there.
function stopRunOnError(hook: () => Promise<void>): () => Promise<void> {
  return async () => {
    try {
      await hook();
    } catch (error) {
      if (error instanceof SevereServiceError) throw error;
      throw new SevereServiceError(error instanceof Error ? error.message : String(error));
    }
  };
}

export const config: WebdriverIO.Config = {
  runner: "local",
  hostname: "127.0.0.1",
  port: 4444,
  specs: ["./specs/**/*.spec.ts"],
  maxInstances: 1,
  capabilities: [
    {
      // @ts-expect-error — WebdriverIO applies capability-level maxInstances at runtime.
      maxInstances: 1,
      // Capability-level maxInstances is required because this suite shares one fixture path.
      "tauri:options": {
        application: tauriAppBinary,
      },
    },
  ],
  // The default for every wait (#500): `support/timeouts.ts`, which also names the longer ones.
  waitforTimeout: UI_TIMEOUT,
  // `$` is strict (WebdriverIO 10's default): it throws when a selector matches more than one
  // element, so a spec can't silently act on the wrong one. Make a selector unique; where the
  // first match is really meant, say so with `$$(selector)[0]` (#394).
  framework: "mocha",
  reporters: ["spec"],
  mochaOpts: {
    ui: "bdd",
    timeout: 60000,
  },

  onPrepare: stopRunOnError(async () => {
    if (!fs.existsSync(tauriAppBinary)) {
      throw new Error(
        `tauri-app binary not found at ${tauriAppBinary}. Run \`cargo build --workspace\` ` +
          `from the repo root first (with frontend/dist already built with ` +
          `VITE_E2E_REPO_PATH=${E2E_REPO_PATH} baked in).`,
      );
    }
    // Before anything below deletes a fixture (#1144). WebdriverIO runs `beforeSession`, whose
    // port check used to be the only guard, after this hook: by then a second run had already
    // rebuilt the fixtures of the live one. The lock stops a run with the same temp folder; the
    // port check stops one with another TMPDIR, whose fixtures don't collide but whose
    // tauri-driver would (the ports are fixed). Leftovers of this worktree are reaped first.
    releaseFixtureLock = acquireFixtureLock(E2E_FIXTURE_LOCK, "Wait for it to finish, or stop it.");
    process.on("exit", releaseFixtureLock);
    reapLeftovers();
    await assertPortFree(DRIVER_PORT);
    await assertPortFree(NATIVE_DRIVER_PORT);
    // The fixture git commands, tauri-driver and the app get a throwaway HOME, git global config
    // and GnuPG home, and no SSH agent (#1112). tauri-driver is found under the real HOME, so
    // resolve it first (`startTauriDriver`).
    process.env.TAURI_DRIVER_PATH ??= path.resolve(os.homedir(), ".cargo", "bin", "tauri-driver");
    const home = isolateHome(E2E_HOME);
    // submodule.spec.ts updates a submodule cloned from a local path, which the app (as git
    // since 2.38.1) refuses unless the user's git config allows the `file` transport.
    fs.writeFileSync(home.GIT_CONFIG_GLOBAL, '[protocol "file"]\n\tallow = always\n');
    setupFixtureRepo(E2E_PARENT_SOURCE_PATH);
    setupSubmoduleFixture(E2E_PARENT_SOURCE_PATH);
    resetFixtureRepo();
    setupCredentialCertificate();

    // A second, genuinely independent fixture repo (not a branch/clone of E2E_REPO_PATH) for
    // multi-repo.spec.ts, seeded with one real commit so it has a resolvable HEAD immediately.
    setupFixtureRepo(E2E_SECOND_REPO_PATH);
    fs.writeFileSync(path.join(E2E_SECOND_REPO_PATH, "second.txt"), "second repo\n");
    git(E2E_SECOND_REPO_PATH, "add", "second.txt");
    git(E2E_SECOND_REPO_PATH, "commit", "-m", "e2e: second repo base commit");

    // Fixture root for workspaces.spec.ts: three member repos under one root. The saved
    // workspace below deliberately references only repo-a and repo-b as members — repo-c
    // exists on disk but isn't a member yet, so the Edit flow's re-scan has something new to
    // discover (matching production behavior: editing re-scans the root, doesn't just replay
    // the old member list).
    fs.rmSync(E2E_WORKSPACE_ROOT, { recursive: true, force: true });
    fs.mkdirSync(E2E_WORKSPACE_ROOT, { recursive: true });
    for (const repoPath of [E2E_WORKSPACE_REPO_A, E2E_WORKSPACE_REPO_B, E2E_WORKSPACE_REPO_C]) {
      setupFixtureRepo(repoPath);
      git(repoPath, "add", "README.md");
      git(repoPath, "commit", "-m", "e2e: workspace member base commit");
    }

    // Seed a BROWSITORY_CONFIG_DIR the app will read/write for the whole suite run, so the
    // second repo is already in RepoPicker's recent-repos list (its "Open repository…" button drives
    // a native OS dialog WebDriver can't operate). Deliberately seeds only `recent_repos` here,
    // never `open_repos`/`active_repo` — App.tsx's E2E auto-open effect is written to force a
    // deterministic single starting repo regardless of what's persisted (see its comment), but
    // keeping this seed free of a persisted tab set is also the simplest way to guarantee every
    // spec (including this suite's very first launch) starts from the same known state.
    fs.rmSync(E2E_CONFIG_DIR, { recursive: true, force: true });
    fs.mkdirSync(E2E_CONFIG_DIR, { recursive: true });
    fs.rmSync(E2E_SECOND_REPO_LINK, { force: true });
    fs.symlinkSync(E2E_SECOND_REPO_PATH, E2E_SECOND_REPO_LINK, "junction");
    fs.rmSync(E2E_WORKSPACE_LINK, { force: true });
    fs.symlinkSync(E2E_WORKSPACE_ROOT, E2E_WORKSPACE_LINK, "junction");
    fs.writeFileSync(
      path.join(E2E_CONFIG_DIR, "config.toml"),
      `recent_repos = ["${E2E_SECOND_REPO_LINK.replace(/\\/g, "\\\\")}", "${E2E_SECOND_REPO_PATH.replace(/\\/g, "\\\\")}"]\n\n` +
        `[[workspaces]]\n` +
        `id = "e2e-workspace-1"\n` +
        `name = "E2E Workspace"\n` +
        `root_path = "${E2E_WORKSPACE_ROOT.replace(/\\/g, "\\\\")}"\n` +
        `member_paths = ["${E2E_WORKSPACE_REPO_A.replace(/\\/g, "\\\\")}", "${E2E_WORKSPACE_REPO_B.replace(/\\/g, "\\\\")}"]\n\n` +
        `[[workspaces]]\n` +
        `id = "e2e-workspace-linked"\n` +
        `name = "E2E Linked Root"\n` +
        `root_path = "${E2E_WORKSPACE_LINK.replace(/\\/g, "\\\\")}"\n` +
        `member_paths = ["${path.join(E2E_WORKSPACE_LINK, "repo-b").replace(/\\/g, "\\\\")}"]\n\n` +
        `[[repo_aliases]]\n` +
        `repo_path = "${E2E_WORKSPACE_REPO_B.replace(/\\/g, "\\\\")}"\n` +
        `alias = "Member B tab"\n`,
    );
    process.env.BROWSITORY_CONFIG_DIR = E2E_CONFIG_DIR;
    // Inherited by the workers, then by tauri-driver → WebKitWebDriver → the app.
    process.env.XDG_DATA_HOME = E2E_DATA_HOME;

    // See `e2e/support/forgeFixtureServer.ts`'s header comment for why this has to be a real
    // loopback server started before the app process exists, rather than something the spec
    // file wires up per-test: the app only reads these env vars (via
    // `crates/repo-service/src/pull_requests.rs`'s `github_api_base`/`bitbucket_api_base`) once,
    // implicitly, at process-environment-inheritance time when `tauri-driver` spawns it below.
    const forgeFixtureServer = await startSharedForgeFixtureServer();
    process.env.BROWSITORY_FORGE_GITHUB_API_BASE_URL = forgeFixtureServer.url;
    process.env.BROWSITORY_FORGE_BITBUCKET_API_BASE_URL = forgeFixtureServer.url;
  }),

  // Ensure `tauri-driver` is running before the session starts so we can proxy the WebDriver
  // requests to it (127.0.0.1:4444, matching `hostname`/`port` above).
  beforeSession: async (_config: unknown, _capabilities: unknown, specs: string[]) => {
    // A driver port someone else holds stops this hook before it resets a fixture (#1144).
    // WebdriverIO then still requests the session, which that driver refuses while it has one.
    reapLeftovers();
    await assertPortFree(DRIVER_PORT);
    await assertPortFree(NATIVE_DRIVER_PORT);
    // Fresh webview storage per spec file (see E2E_DATA_HOME), wiped before the app launches.
    fs.rmSync(E2E_DATA_HOME, { recursive: true, force: true });
    fs.mkdirSync(E2E_DATA_HOME, { recursive: true });
    // Force GTK onto X11 (issue #100). `xvfb-run` only swaps DISPLAY; on a Wayland desktop
    // WAYLAND_DISPLAY still leaks through and GTK prefers it, so the app window opened on the
    // developer's real desktop instead of the Xvfb display. There it sat unfocused/occluded and
    // the compositor sent it no frame callbacks: zero requestAnimationFrame ticks, no
    // IntersectionObserver deliveries (so DiffPane never loaded a diff), CSS animations frozen on
    // frame 0. Under Xvfb the same build renders normally. Harmless on CI (no Wayland session).
    driverEnv = { ...process.env, XDG_DATA_HOME: E2E_DATA_HOME, GDK_BACKEND: "x11" };
    delete driverEnv.WAYLAND_DISPLAY;
    // external-tools.spec.ts (#128): the app reads its git diff tool from a HOME of its own
    // (`support/fakeTool.ts`), never the developer's git config.
    if (needsFakeToolHome(specs)) {
      prepareFakeToolHome();
      driverEnv.HOME = FAKE_TOOL_HOME;
      driverEnv.XDG_CONFIG_HOME = path.join(FAKE_TOOL_HOME, ".config");
      // For a git CLI the app starts; libgit2 reads $HOME/.gitconfig.
      driverEnv.GIT_CONFIG_GLOBAL = path.join(FAKE_TOOL_HOME, ".gitconfig");
    }
    // commit-signing.spec.ts (#1121): the allowed signers file counts only from the user's own
    // git config, so the app reads it from a HOME of its own (`support/signingHome.ts`).
    if (needsSigningHome(specs)) {
      prepareSigningHome();
      driverEnv.HOME = SIGNING_HOME;
      driverEnv.XDG_CONFIG_HOME = path.join(SIGNING_HOME, ".config");
      driverEnv.GIT_CONFIG_GLOBAL = path.join(SIGNING_HOME, ".gitconfig");
    }
    resetFixtureRepo();
    await startTauriDriver();
    sessionRequestedAt = Date.now();
  },

  before: () => {
    console.log(`[e2e] session start: ${Date.now() - sessionRequestedAt} ms; app pid ${appPids()}`);
  },

  onReload: (oldSessionId: string, newSessionId: string) => {
    console.log(`[e2e] session reloaded: ${oldSessionId} -> ${newSessionId}; app pid ${appPids()}`);
  },

  // Each spec prepares its fixture with direct git CLI calls in a Mocha `before` hook, but
  // the Tauri app opens the shared repo before that hook runs. Reload after fixture setup so
  // the app refetches status/history from disk before the test interacts with it.
  beforeTest: async () => {
    await browser.refresh();
  },

  afterSession: async () => {
    await closeTauriDriver();
  },

  onComplete: async () => {
    fs.rmSync(CREDENTIAL_CERT_DIR, { recursive: true, force: true });
    await closeSharedForgeFixtureServer();
    releaseFixtureLock?.();
  },
};
