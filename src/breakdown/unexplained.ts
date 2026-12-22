import { fmtBytes } from "../format";
import type { UnexplainedReport, UnexplainedRow } from "../types";

/** Rows shown before "Show all". */
const FIRST = 8;
/** A button to reveal this few rows would take the room they need. */
const NOT_WORTH_HIDING = 2;

export function headline(r: UnexplainedReport): string {
  const n = r.rows.length;
  if (n === 0) return "Every folder of 1 GB or more has a card";
  return `${fmtBytes(r.listed)} in ${n} folder${n === 1 ? "" : "s"} no card covers`;
}

export function shownRows(
  r: UnexplainedReport,
  all: boolean,
): { rows: UnexplainedRow[]; hidden: number } {
  const cut = all || r.rows.length <= FIRST + NOT_WORTH_HIDING ? r.rows.length : FIRST;
  return { rows: r.rows.slice(0, cut), hidden: r.rows.length - cut };
}
