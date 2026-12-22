import { describe, expect, it } from "vitest";
import type { DiskUsage } from "../types";
import { newestReading, watchUsage } from "./usage";

const free = (gb: number): DiskUsage => ({ total_kb: 228 * 1048576, free_kb: gb * 1048576 });

/** The window, the backend's tick and `df`, all moved by hand. */
function setup() {
  const shown: number[] = [];
  const asked: ((u: DiskUsage) => void)[] = [];
  let tick: (u: DiskUsage) => void = () => {};
  let focus: (focused: boolean) => void = () => {};
  const stopped: string[] = [];
  const usage = watchUsage((u) => shown.push(u.free_kb / 1048576), {
    read: () => new Promise((answer) => asked.push(answer)),
    onTick: (f) => {
      tick = f;
      return () => stopped.push("tick");
    },
    onFocus: (f) => {
      focus = f;
      return () => stopped.push("focus");
    },
  });
  return {
    shown,
    asked,
    stopped,
    usage,
    tick: (gb: number) => tick(free(gb)),
    focus: (f: boolean) => focus(f),
  };
}

const settle = () => new Promise((r) => setTimeout(r, 0));

describe("the free-space figure", () => {
  // 2026-12-13: the sidebar said 1.5 GB free while df said 9.6. The figure was
  // read after the scan, then space was freed outside Alpheus.
  it("follows space freed outside Alpheus, without a scan", async () => {
    const t = setup();
    t.usage.refresh();
    t.asked[0](free(1.5));
    await settle();
    expect(t.shown).toEqual([1.5]);
    t.tick(9.6);
    expect(t.shown).toEqual([1.5, 9.6]);
  });

  it("is read again when the window comes to the front, not when it leaves", async () => {
    const t = setup();
    t.focus(false);
    expect(t.asked.length).toBe(0);
    t.focus(true);
    expect(t.asked.length).toBe(1);
    t.asked[0](free(4));
    await settle();
    expect(t.shown).toEqual([4]);
  });

  it("never goes back to an older reading that answers late", async () => {
    const t = setup();
    t.usage.refresh();
    t.tick(9.6);
    t.asked[0](free(1.5));
    await settle();
    expect(t.shown).toEqual([9.6]);
  });

  it("stops listening", () => {
    const t = setup();
    t.usage.stop();
    t.tick(3);
    expect(t.stopped).toEqual(["tick", "focus"]);
    expect(t.shown).toEqual([]);
  });
});

describe("newestReading", () => {
  it("orders readings by when they were asked for", () => {
    const got: string[] = [];
    const ask = newestReading<string>((v) => got.push(v));
    const first = ask();
    const second = ask();
    second("second");
    first("first");
    ask()("third");
    expect(got).toEqual(["second", "third"]);
  });
});
