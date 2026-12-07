import type { EditableNote } from "../ipc/RepoClient";

/** "Add or edit note…" of a commit (#1352). */
export function NoteDialog(props: {
  shortId: string;
  loadNote: () => Promise<EditableNote>;
  disabled: boolean;
  disabledReason: string | null;
  onSave: (message: string) => void;
  onRemove: () => void;
  onCancel: () => void;
}) {
  void props;
  return null;
}
