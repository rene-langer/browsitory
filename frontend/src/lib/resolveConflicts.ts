import type { ConflictSide } from "../ipc/RepoClient";

const files = (n: number) => `${n} ${n === 1 ? "file" : "files"}`;

/** "Use ours for 3 files", or with `all` "Use ours for all 3 files" (#1395). */
export function resolveSideLabel(side: ConflictSide, count: number, all = false): string {
  const name = side === "Ours" ? "ours" : "theirs";
  return all && count > 1 ? `Use ${name} for all ${count} files` : `Use ${name} for ${files(count)}`;
}

/** What `resolveWholeFiles` left out, said once (#1395). */
export function leftOutConflictsNotice(leftOut: readonly string[]): string {
  return leftOut.length === 1
    ? `${leftOut[0]} was left out: a symbolic link or submodule conflict needs git. Resolve it on the command line.`
    : `${leftOut.length} files were left out because a symbolic link or submodule conflict needs git: ` +
        `${leftOut.join(", ")}. Resolve them on the command line.`;
}
