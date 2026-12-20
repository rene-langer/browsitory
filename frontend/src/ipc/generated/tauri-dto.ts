// Generated from the desktop app's own wire DTOs (crates/tauri-app/src/commands) by ts-rs.
// The shared ones are in wire-dto.ts.
// Do not edit. Regenerate: UPDATE_TRANSPORT_METHODS=1 cargo test -p tauri-app dto_bindings_are_current

export type CloneErrorPayload = { kind: string, message: string, };

export type CloneOutcome = { path: string, submoduleFailures: Array<string>, credentialSaveFailed: boolean, };

export type CloneRequest = { url: string, dest: string, branch: string | null, recurseSubmodules: boolean, https: HttpsInput | null, 
/**
 * `git clone --depth` (#1319): only the latest commits; absent for the full history.
 */
depth?: number, 
/**
 * `git clone --single-branch` (#1319); absent is `false`.
 */
singleBranch?: boolean, };

export type HttpsInput = { username: string, token: string, };

export type MergeToolOutcome = "Resolved" | "Unresolved";

export type SystemVersion = { 
/**
 * `"macos"`, `"windows"` or `"linux"`: the keys of `minimumSystemVersions`.
 */
os: string, 
/**
 * `None` when it couldn't be read: the updater then offers every release, as before #1513.
 */
version: string | null, };
