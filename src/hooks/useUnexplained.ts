import { useEffect, useState } from "react";
import * as api from "../api";
import type { Card, UnexplainedReport } from "../types";

/**
 * Folders of 1 GB or more that no card covers. Asked for once both the scan
 * and the walk have finished, and again when either finishes anew; meanwhile
 * the last answer stays.
 */
export function useUnexplained(liveCards: Card[] | null, walkFinished: number | null) {
  const [report, setReport] = useState<UnexplainedReport | null>(null);
  useEffect(() => {
    if (!liveCards || walkFinished === null) return;
    let stale = false;
    api
      .breakdownUnexplained()
      .then((r) => {
        if (!stale && r) setReport(r);
      })
      .catch(() => {});
    return () => {
      stale = true;
    };
  }, [liveCards, walkFinished]);
  return report;
}
