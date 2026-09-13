import { describe, expect, it } from "vitest";
import { fmt, isLive } from "./labels";

describe("fmt", () => {
  it("formats numbers and numeric CSV text", () => {
    expect(fmt(2.84)).toBe("2.8");
    expect(fmt("12.345", 2)).toBe("12.35");
    expect(fmt(0)).toBe("0.0");
  });

  it("shows a dash for missing values", () => {
    expect(fmt(null)).toBe("—");
    expect(fmt(undefined)).toBe("—");
    expect(fmt("")).toBe("—");
  });
});

describe("isLive", () => {
  it("is false before arming and after the end", () => {
    expect(isLive("idle")).toBe(false);
    expect(isLive("done")).toBe(false);
    expect(isLive("aborted")).toBe(false);
    expect(isLive("configured")).toBe(true);
    expect(isLive("rest_post")).toBe(true);
  });
});
