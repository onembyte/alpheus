import { describe, expect, it } from "vitest";
import type { UnexplainedReport } from "../types";
import { headline, shownRows } from "./unexplained";

const GB = 1024 ** 3;
const report = (sizes: number[]): UnexplainedReport => ({
  rows: sizes.map((gb, i) => ({
    path: `/Users/me/folder${i}`,
    bytes: gb * GB,
    rest: false,
    what: null,
  })),
  listed: sizes.reduce((a, b) => a + b, 0) * GB,
  in_cards: 12 * GB,
  small: 5 * GB,
});

describe("headline", () => {
  it("says how much sits where no card looks", () => {
    expect(headline(report([20, 8, 2]))).toBe("30 GB in 3 folders no card covers");
    expect(headline(report([2]))).toBe("2.0 GB in 1 folder no card covers");
  });

  it("says so when the cards explain everything big", () => {
    expect(headline(report([]))).toBe("Every folder of 1 GB or more has a card");
  });
});

describe("shownRows", () => {
  it("shows the biggest first and counts the rest", () => {
    const r = report([9, 8, 7, 6, 5, 4, 3, 2, 1, 1, 1, 1]);
    const some = shownRows(r, false);
    expect(some.rows.length).toBe(8);
    expect(some.hidden).toBe(4);
    expect(some.rows[0].path).toBe("/Users/me/folder0");
    expect(shownRows(r, true).rows.length).toBe(12);
    expect(shownRows(r, true).hidden).toBe(0);
  });

  it("hides nothing for one or two rows past the limit", () => {
    expect(shownRows(report([9, 8, 7, 6, 5, 4, 3, 2, 1]), false).hidden).toBe(0);
  });
});
