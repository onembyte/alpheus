import type { DiskUsage } from "../types";

/**
 * Applies answers in the order they were asked for: one that arrives after a
 * newer one was applied is dropped. Call the result when asking; it returns
 * where to put the answer.
 */
export function newestReading<T>(apply: (value: T) => void): () => (value: T) => void {
  let asked = 0;
  let applied = 0;
  return () => {
    const mine = ++asked;
    return (value: T) => {
      if (mine < applied) return;
      applied = mine;
      apply(value);
    };
  };
}

export interface UsageSources {
  read: () => Promise<DiskUsage>;
  /** The backend's reading, once a minute. Returns how to stop listening. */
  onTick: (reading: (usage: DiskUsage) => void) => () => void;
  /** The window came to the front, or left it. */
  onFocus: (changed: (focused: boolean) => void) => () => void;
}

/**
 * Keeps the free-space figure true while the window stays open. Space is
 * mostly freed and taken outside Alpheus, so a figure read only after a scan
 * goes stale: on 2026-12-13 it said 1.5 GB free with 9.6 free.
 */
export function watchUsage(apply: (usage: DiskUsage) => void, from: UsageSources) {
  let stopped = false;
  const ask = newestReading<DiskUsage>((u) => {
    if (!stopped) apply(u);
  });
  const refresh = () => {
    from.read().then(ask()).catch(() => {});
  };
  const offTick = from.onTick((u) => ask()(u));
  const offFocus = from.onFocus((focused) => {
    if (focused) refresh();
  });
  return {
    refresh,
    stop: () => {
      stopped = true;
      offTick();
      offFocus();
    },
  };
}
