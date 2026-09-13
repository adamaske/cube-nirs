import { describe, expect, it } from "vitest";
import { keyAction, type KeyLike } from "./keys";

const key = (over: Partial<KeyLike>): KeyLike => ({
  code: "",
  key: "",
  repeat: false,
  target: null,
  ...over,
});

describe("keyAction", () => {
  it("maps Space to advance in both windows", () => {
    expect(keyAction(key({ code: "Space", key: " " }), "main")).toBe("advance");
    expect(keyAction(key({ code: "Space", key: " " }), "subject")).toBe("advance");
  });

  it("maps d to DNF only in the control panel", () => {
    expect(keyAction(key({ code: "KeyD", key: "d" }), "main")).toBe("dnf");
    expect(keyAction(key({ code: "KeyD", key: "D" }), "main")).toBe("dnf");
    expect(keyAction(key({ code: "KeyD", key: "d" }), "subject")).toBeNull();
  });

  it("ignores auto-repeat and typing in form fields", () => {
    expect(keyAction(key({ code: "Space", repeat: true }), "main")).toBeNull();
    const input = { tagName: "INPUT" } as unknown as EventTarget;
    expect(keyAction(key({ code: "Space", target: input }), "main")).toBeNull();
  });
});
