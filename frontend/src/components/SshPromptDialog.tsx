import type { RepoClient, SshPrompt } from "../ipc/RepoClient";

export function SshPromptDialog(_props: {
  prompt: SshPrompt;
  onAcceptHostKey: (host: string, port: number, fingerprint: string) => Promise<void>;
  onUnlock: (key: string, passphrase: string) => Promise<void>;
  onClose: () => void;
}) {
  return null;
}

export function SshPromptWatcher(_props: { client: RepoClient }) {
  return null;
}
