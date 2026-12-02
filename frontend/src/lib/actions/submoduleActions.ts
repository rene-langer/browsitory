/** Why the Submodules section's actions are off while `.gitmodules` records none (#1262). */
export const NO_SUBMODULES = "There are no submodules yet.";

export type SubmoduleSectionActionKind = "sync" | "initAll" | "updateAll";

export interface SubmoduleSectionAction {
  /** The palette command's id. */
  id: string;
  /** The section menu's label. */
  label: string;
  paletteLabel: string;
  keywords: string[];
  kind: SubmoduleSectionActionKind;
  recursive: boolean;
}

/** `kind` plain, then recursive. */
function plainAndRecursive(
  kind: SubmoduleSectionActionKind,
  id: string,
  label: string,
  paletteLabel: string,
  keywords: string[],
): SubmoduleSectionAction[] {
  return [
    { id, label, paletteLabel, keywords, kind, recursive: false },
    {
      id: `${id}-recursively`,
      label: `${label} recursively`,
      paletteLabel: `${paletteLabel} recursively`,
      keywords: [...keywords, "recursive"],
      kind,
      recursive: true,
    },
  ];
}

/**
 * The Submodules section's actions on every submodule (#1262), each plain and recursive: the
 * section header's menu and the palette list them in this order.
 */
export const SUBMODULE_SECTION_ACTIONS: SubmoduleSectionAction[] = [
  ...plainAndRecursive("sync", "sync-submodules", "Sync", "Sync submodules", ["submodule", "sync", "url"]),
  ...plainAndRecursive("initAll", "init-all-submodules", "Initialize all", "Initialize all submodules", [
    "submodule",
    "init",
    "initialize",
    "all",
  ]),
  ...plainAndRecursive("updateAll", "update-all-submodules", "Update all", "Update all submodules", [
    "submodule",
    "update",
    "all",
  ]),
];
