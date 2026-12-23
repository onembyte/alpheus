import { describe, expect, it } from "vitest";
import { gainNote } from "./gain";

const GB = 1048576;

describe("gainNote", () => {
  // 2026-12-13: a 12 GB virtual machine whose disks shared blocks.
  it("says what the disk gained when that is less than what was removed", () => {
    expect(gainNote({ freed_kb: 12 * GB, disk_gain_kb: 9.2 * GB })).toBe("disk gained 9.2 GB");
    expect(gainNote({ freed_kb: 12 * GB, disk_gain_kb: 0 })).toBe("disk gained nothing measurable");
  });

  it("says nothing when they agree, or when it was never measured", () => {
    expect(gainNote({ freed_kb: 12 * GB, disk_gain_kb: 11.5 * GB })).toBeNull();
    expect(gainNote({ freed_kb: 12 * GB, disk_gain_kb: 14 * GB })).toBeNull();
    expect(gainNote({ freed_kb: 12 * GB, disk_gain_kb: null })).toBeNull();
    expect(gainNote({ freed_kb: 12 * GB })).toBeNull();
  });

  it("leaves small differences alone", () => {
    expect(gainNote({ freed_kb: 40 * 1024, disk_gain_kb: 0 })).toBeNull();
  });
});
