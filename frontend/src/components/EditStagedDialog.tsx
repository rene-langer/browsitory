export function EditStagedDialog(_props: {
  path: string;
  read: (path: string) => Promise<string>;
  save: (path: string, expected: string, text: string) => Promise<boolean>;
  onClose: () => void;
}) {
  return null;
}
