import { describe, expect, it } from "vitest";
import { blankDescription, defaultFits, descriptionJson, idFrom, placeholdersOf, problemsOf, withMessage } from "./deviceDescription";

describe("device descriptions", () => {
  it("finds placeholders and leaves doubled braces alone", () => {
    expect(placeholdersOf("/ch/{channel}/mix/fader {level} {channel}")).toEqual(["channel", "level"]);
    expect(placeholdersOf("{{\"a\": {value}}}")).toEqual(["value"]);
    expect(placeholdersOf("no parameters")).toEqual([]);
  });

  it("makes an id from a name", () => {
    expect(idFrom("Behringer X32 (Réseau)")).toBe("behringer-x32-reseau");
    expect(idFrom("  --  ")).toBe("");
  });

  it("adds a parameter for each new placeholder and keeps the ones it has", () => {
    const first = withMessage({ name: "Fader", message: "" }, "/fader {level}");
    expect(first.parameters).toEqual([{ name: "level", type: "string", default: "" }]);
    const kept = withMessage({ ...first, parameters: [{ name: "level", type: "number", default: 0.5, min: 0, max: 1 }] }, "/fader {level} {channel}");
    expect(kept.parameters?.map((parameter) => parameter.name)).toEqual(["level", "channel"]);
    expect(kept.parameters?.[0].type).toBe("number");
  });

  it("says what is wrong, as the server will", () => {
    expect(problemsOf(blankDescription()).map((problem) => problem.code)).toEqual(["id", "name", "commandIncomplete"]);
    const sound = { ...blankDescription(), id: "x32", name: "X32", commands: [{ name: "Go", message: "/go" }] };
    expect(problemsOf(sound)).toEqual([]);
    const undeclared = { ...sound, commands: [{ name: "Go", message: "/go {n}" }] };
    expect(problemsOf(undeclared)).toEqual([{ code: "undeclared", command: 0, name: "n" }]);
    const bad = { ...sound, commands: [{ name: "Go", message: "/go {n}", parameters: [{ name: "n", type: "integer" as const, default: "2.5" }] }] };
    expect(problemsOf(bad)).toEqual([{ code: "badDefault", command: 0, name: "n" }]);
  });

  it("checks a default against the type and the range", () => {
    expect(defaultFits({ name: "a", default: "anything" })).toBe(true);
    expect(defaultFits({ name: "a", type: "integer", default: 3 })).toBe(true);
    expect(defaultFits({ name: "a", type: "integer", default: 3.5 })).toBe(false);
    expect(defaultFits({ name: "a", type: "number", default: 3.5, max: 3 })).toBe(false);
    expect(defaultFits({ name: "a", type: "number", default: "" })).toBe(false);
  });

  it("writes only what is filled in", () => {
    const text = descriptionJson({ ...blankDescription(), id: "relay", name: " Relay ", protocol: "http_get", port: 80, manufacturer: " ", commands: [{ name: "On", message: "/on" }] });
    expect(JSON.parse(text)).toEqual({ schema: 1, id: "relay", name: "Relay", protocol: "http_get", commands: [{ name: "On", message: "/on" }] });
  });
});
