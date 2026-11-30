import type { GraphOrder } from "../ipc/RepoClient";

export type GraphDateColumn = "Commit" | "Author";

export function readGraphOrder(): GraphOrder {
  return "Default";
}

export function writeGraphOrder(_order: GraphOrder): void {}

export function subscribeGraphOrder(_listener: () => void): () => void {
  return () => {};
}

export function useGraphOrder(): GraphOrder {
  return "Default";
}

export function readGraphDateColumn(): GraphDateColumn {
  return "Commit";
}

export function writeGraphDateColumn(_column: GraphDateColumn): void {}

export function useGraphDateColumn(): GraphDateColumn {
  return "Commit";
}

export function readShowGraphStashes(): boolean {
  return true;
}

export function writeShowGraphStashes(_show: boolean): void {}

export function useShowGraphStashes(): boolean {
  return true;
}
