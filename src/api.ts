import { invoke } from "@tauri-apps/api/core";
import type {
  AppSettings,
  BreakdownPayload,
  Card,
  DiskUsage,
  DryRun,
  ExecResult,
  HistoryEntry,
  UnexplainedReport,
} from "./types";

export const diskUsage = () => invoke<DiskUsage>("disk_usage");
export const scan = () => invoke<Card[]>("scan");
export const dryRun = (id: string) => invoke<DryRun>("dry_run", { id });
export const execute = (id: string) => invoke<ExecResult>("execute", { id });
export const getHistory = () => invoke<HistoryEntry[]>("history");
export const getSettings = () => invoke<AppSettings>("get_settings");
export const setSettings = (newSettings: AppSettings) =>
  invoke<void>("set_settings", { newSettings });

// Storage detail: the walk runs in the backend; payloads arrive as
// `breakdown` events, and each command also returns one at once.
export const breakdownStart = () => invoke<BreakdownPayload>("breakdown_start");
export const breakdownFocus = (id: number | null) =>
  invoke<BreakdownPayload | null>("breakdown_focus", { id });
export const breakdownCancel = () => invoke<void>("breakdown_cancel");
export const breakdownCached = () => invoke<BreakdownPayload | null>("breakdown_cached");
/** For each path, the storage detail rows holding it (root first). */
export const breakdownLocate = (paths: string[]) =>
  invoke<number[][]>("breakdown_locate", { paths });
/** Folders of 1 GB or more no card covers; null until the walk has finished. */
export const breakdownUnexplained = () =>
  invoke<UnexplainedReport | null>("breakdown_unexplained");
export const openFullDiskAccess = () => invoke<void>("open_full_disk_access");
/** The last finished scan's cards and when it ran, for the instant launch. */
export const cardsCached = () => invoke<[Card[], number] | null>("cards_cached");
