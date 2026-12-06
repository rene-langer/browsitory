import type { ReactNode } from "react";

export function FindScope({ children }: { children: ReactNode }) {
  return <>{children}</>;
}

export function openFindAt(_target: EventTarget | null): boolean {
  return false;
}

export function hasFindScope(): boolean {
  return false;
}

export function openFind(): boolean {
  return false;
}
