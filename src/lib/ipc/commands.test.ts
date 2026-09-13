import { describe, expect, it } from "vitest";
import { formatIpcError } from "./commands";

describe("formatIpcError", () => {
  it("passes the backend's plain sentence through", () => {
    expect(formatIpcError("Choose a project directory first.")).toBe(
      "Choose a project directory first."
    );
  });

  it("unwraps a single-key error object and Error instances", () => {
    expect(formatIpcError({ Message: "a session is already running" })).toBe(
      "a session is already running"
    );
    expect(formatIpcError(new Error("boom"))).toBe("boom");
  });

  it("never returns an empty string", () => {
    expect(formatIpcError(null)).toBe("Unknown error");
    expect(formatIpcError({ a: 1, b: 2 })).toBe('{"a":1,"b":2}');
  });
});
