import { Fragment, useState } from "react";
import { headline, shownRows } from "../breakdown/unexplained";
import { fmtBytes, shortenPath } from "../format";
import type { UnexplainedReport } from "../types";

/** A path that wraps after a slash, never inside a name that fits. */
function Path({ path }: { path: string }) {
  return path.split("/").map((name, i) => (
    <Fragment key={i}>
      {i > 0 && (
        <>
          /<wbr />
        </>
      )}
      {name}
    </Fragment>
  ));
}

/**
 * Folders of 1 GB or more that no card covers. Information only: Alpheus
 * doesn't know whether any of this can go, so it offers no action.
 */
export default function Unexplained({ report }: { report: UnexplainedReport }) {
  const [all, setAll] = useState(false);
  const { rows, hidden } = shownRows(report, all);

  return (
    <section className="glass-card fade-up mt-3.5 px-[18px] pb-3 pt-4">
      <div className="mb-1.5 flex min-w-0 flex-wrap items-baseline gap-x-2.5 gap-y-1">
        <h2 className="section-label flex-none">Unexplained</h2>
        <span className="mono text-[10.5px]" style={{ color: "var(--txt2)" }}>
          {headline(report)}
        </span>
        {rows.length > 0 && (
          <span className="ml-auto text-[10.5px]" style={{ color: "var(--txt3)" }}>
            For information: look inside before you remove anything
          </span>
        )}
      </div>

      <ul className="grid grid-cols-1 gap-x-8 lg:grid-cols-2">
        {rows.map((r) => (
          <li key={r.path} className="hairline-b flex min-w-0 items-baseline gap-3 py-2">
            <div className="min-w-0 flex-1">
              <div
                className="mono selectable text-[11px] [overflow-wrap:anywhere]"
                style={{ color: "var(--txt)" }}
              >
                <Path path={shortenPath(r.path)} />
              </div>
              {(r.what || r.rest) && (
                <div className="text-[10.5px] leading-snug" style={{ color: "var(--txt3)" }}>
                  {[r.what, r.rest && "The part that is not in a card or another row."]
                    .filter(Boolean)
                    .join(" ")}
                </div>
              )}
            </div>
            <span
              className="mono flex-none text-[12px] font-semibold"
              style={{ color: "var(--txt)" }}
            >
              {fmtBytes(r.bytes)}
            </span>
          </li>
        ))}
      </ul>

      {hidden > 0 && (
        <button
          onClick={() => setAll(true)}
          className="glass-chip btn-focus mt-2.5 h-7 rounded-lg px-3 text-[11px] font-semibold"
          style={{ color: "var(--txt)" }}
        >
          Show {hidden} more
        </button>
      )}
    </section>
  );
}
