import { useSyncExternalStore } from "react";
import type { GraphOrder } from "../ipc/RepoClient";

/**
 * The commit graph's view preferences (#1254, #1255): the order of its rows, the date its date
 * column shows, and whether it draws the stashes. Per-machine UI preferences, stored like the
 * commit list's lines-changed badges (`lineStatsPreference.ts`), so they work in both frontends;
 * every open repository tab follows one choice. Preferences → Graph sets them.
 */
export type GraphDateColumn = "Commit" | "Author";

export const GRAPH_ORDERS: readonly GraphOrder[] = ["Default", "CommitDate", "AuthorDate"];
export const GRAPH_DATE_COLUMNS: readonly GraphDateColumn[] = ["Commit", "Author"];

/** One stored choice: read with a fallback for blocked storage, written, and subscribed to. */
export function preference<T extends string>(key: string, values: readonly T[], initial: T) {
  const listeners = new Set<() => void>();
  // What a blocked storage can't keep.
  let fallback: T | null = null;
  const read = (): T => {
    if (fallback !== null) return fallback;
    try {
      const stored = localStorage.getItem(key);
      return values.find((value) => value === stored) ?? initial;
    } catch {
      return initial;
    }
  };
  const write = (value: T) => {
    try {
      localStorage.setItem(key, value);
    } catch {
      // Blocked storage: the choice still applies until the app restarts.
      fallback = value;
    }
    for (const listener of listeners) listener();
  };
  const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  };
  return { read, write, subscribe };
}

const order = preference<GraphOrder>("graph-order", GRAPH_ORDERS, "Default");
const dateColumn = preference<GraphDateColumn>("graph-date-column", GRAPH_DATE_COLUMNS, "Commit");
const stashes = preference<"on" | "off">("graph-stashes", ["on", "off"], "on");

export const readGraphOrder = order.read;
export const writeGraphOrder = order.write;
/** Calls `listener` whenever the order changes; returns the unsubscribe. */
export const subscribeGraphOrder = order.subscribe;

export function useGraphOrder(): GraphOrder {
  return useSyncExternalStore(order.subscribe, order.read);
}

export const readGraphDateColumn = dateColumn.read;
export const writeGraphDateColumn = dateColumn.write;

export function useGraphDateColumn(): GraphDateColumn {
  return useSyncExternalStore(dateColumn.subscribe, dateColumn.read);
}

export function readShowGraphStashes(): boolean {
  return stashes.read() === "on";
}

export function writeShowGraphStashes(show: boolean): void {
  stashes.write(show ? "on" : "off");
}

export function useShowGraphStashes(): boolean {
  return useSyncExternalStore(stashes.subscribe, stashes.read) === "on";
}
