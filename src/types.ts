export type Tier = "safe" | "with-care" | "manual";
export type ActionKind = "delete" | "command" | "explain";

export interface Card {
  id: string;
  title: string;
  description: string;
  tier: Tier;
  size_kb: number;
  paths: string[];
  proof: string | null;
  action: ActionKind;
  command_display: string | null;
}

export interface DiskUsage {
  total_kb: number;
  free_kb: number;
}

export interface DryRunEntry {
  path: string;
  size_kb: number;
}

export interface DryRun {
  entries: DryRunEntry[];
  total_kb: number;
  method: "trash" | "delete" | "command";
  command: string | null;
  warning: string | null;
}

export interface ExecResult {
  freed_kb: number;
  method: string;
  message: string;
  /** False when the command exited cleanly but removed nothing. */
  effective: boolean;
}

export interface HistoryEntry {
  timestamp: number;
  card_id: string;
  title: string;
  /** What was removed, as `du` counted it. */
  freed_kb: number;
  /** What the disk gained from it; null or missing when not measured. */
  disk_gain_kb?: number | null;
  method: string;
  auto: boolean;
}

export interface AppSettings {
  auto_scan_secs: number;
  notify_below_gb: number;
  auto_clean: boolean;
  auto_clean_ids: string[];
  last_auto_scan_ts: number;
  menu_bar_only: boolean;
}

/** Storage detail: one node of the live tree (Rust `tree::View`). */
export type NodeState = "pending" | "measuring" | "done";

export interface BreakdownNode {
  id: number;
  name: string;
  /** The whole subtree, in bytes of allocated blocks. */
  bytes: number;
  own_bytes: number;
  state: NodeState;
  /** Biggest first, capped; the rest is summed in other_*. */
  children: BreakdownNode[];
  other_count: number;
  other_bytes: number;
  /** All of its children, shown or not. */
  child_count: number;
  /** Opening it shows rows (children, or folded folders measured on demand). */
  openable: boolean;
}

/** What each `breakdown` event carries (Rust `breakdown::Payload`). */
export interface BreakdownPayload {
  /** The category rows, one level deep. */
  root: BreakdownNode;
  /** The opened row with its children, when the user drilled in. */
  focus: BreakdownNode | null;
  files: number;
  unreadable: number;
  running: boolean;
  /** While running: the part of the disk not measured yet (0 once done). */
  unmeasured: number;
  /** Unix seconds. */
  started: number;
  finished: number | null;
}

/** A folder no card covers (Rust `unexplained::Row`). */
export interface UnexplainedRow {
  path: string;
  /** What no card and no other row holds. */
  bytes: number;
  /** The folder holds more than that: the rest is in cards or other rows. */
  rest: boolean;
  /** What it is, when it's a folder Alpheus knows. */
  what: string | null;
}

export interface UnexplainedReport {
  /** Biggest first. */
  rows: UnexplainedRow[];
  listed: number;
  in_cards: number;
  small: number;
}
