import { fmtKB } from "../format";
import type { HistoryEntry } from "../types";

/** A gap smaller than this is other programs writing (as in Rust `exec`). */
const GAP_KB = 100 * 1024;

/**
 * What to say when the disk gained clearly less than was removed: files that
 * share blocks (APFS clones) are counted once each but free them once. Null
 * when the two agree, or when the gain was never measured.
 */
export function gainNote(e: Pick<HistoryEntry, "freed_kb" | "disk_gain_kb">): string | null {
  const gain = e.disk_gain_kb;
  if (gain === null || gain === undefined) return null;
  if (gain >= e.freed_kb * 0.9 || e.freed_kb - gain < GAP_KB) return null;
  return gain < 1024 ? "disk gained nothing measurable" : `disk gained ${fmtKB(gain)}`;
}
