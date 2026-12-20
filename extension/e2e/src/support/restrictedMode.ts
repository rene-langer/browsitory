import fs from "node:fs";
import path from "node:path";

// The packaged-VSIX smoke test runs in Restricted Mode (#1469): `runVsixSmoke.ts` prepares the
// profile, `vsix-smoke/index.ts` checks inside it.

/** The user command the smoke test's config defines, which Restricted Mode withholds (#896). */
export const RESTRICTED_USER_COMMAND = "Smoke test user command";

/**
 * Settings that keep Workspace Trust on and open an untrusted folder in Restricted Mode without
 * asking (the startup dialog would block the run), in a fresh user data dir.
 */
export function prepareRestrictedUserDataDir(userDataDir: string): void {
  fs.rmSync(userDataDir, { recursive: true, force: true });
  fs.mkdirSync(path.join(userDataDir, "User"), { recursive: true });
  fs.writeFileSync(
    path.join(userDataDir, "User", "settings.json"),
    JSON.stringify(
      {
        "security.workspace.trust.enabled": true,
        "security.workspace.trust.startupPrompt": "never",
      },
      null,
      2,
    ),
  );
}

/** A Browsitory config file with one user command, offered on commits. */
export function writeUserCommandConfig(configDir: string): void {
  fs.writeFileSync(
    path.join(configDir, "config.toml"),
    `[[user_commands]]
id = "smoke-restricted"
name = "${RESTRICTED_USER_COMMAND}"
command_line = "true"
targets = ["commit"]
show_output = false
refresh = false
`,
  );
}
