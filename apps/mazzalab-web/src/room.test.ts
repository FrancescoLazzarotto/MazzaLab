import { describe, expect, it } from "vitest";
import { MAX_PATH_POINTS, addPathPoint, addSpeaker, centimetres, changePathPoint, removePathPoint, startingPath, changeSpeaker, extentOf, fromPicture, hasSpeakers, metres, nextSpeakerName, removeSpeaker, toPicture } from "./room";

describe("the picture of a room", () => {
  it("is at least 4 by 3 metres and has room round what is in it", () => {
    expect(extentOf(undefined)).toEqual({ x: 400, y: 300 });
    const wide = extentOf({ speakers: [{ name: "A", x: 900, y: 0, channel: 0 }] });
    expect(wide.x).toBeGreaterThanOrEqual(1125);
    expect(wide.x / wide.y).toBeCloseTo(4 / 3, 1);
    // The sound itself is kept in view too.
    expect(extentOf({ speakers: [] }, { x: 0, y: 2000 }).y).toBeGreaterThanOrEqual(2500);
  });

  it("turns a point of the picture into centimetres and back, the stage being up", () => {
    const extent = { x: 400, y: 300 };
    expect(fromPicture(extent, 0.5, 0.5)).toEqual({ x: 0, y: 0 });
    expect(fromPicture(extent, 1, 0)).toEqual({ x: 400, y: 300 });
    expect(fromPicture(extent, -3, 9)).toEqual({ x: -400, y: -300 });
    expect(toPicture(extent, 0, 0)).toEqual({ x: 400, y: 300 });
    expect(toPicture(extent, -400, 300)).toEqual({ x: 0, y: 0 });
  });
});

describe("the speakers", () => {
  it("are added on the first free channel, in front, with names that are not taken", () => {
    let room = addSpeaker(undefined);
    room = addSpeaker(room);
    expect(room.speakers.map((speaker) => speaker.channel)).toEqual([0, 1]);
    expect(room.speakers.map((speaker) => speaker.name)).toEqual(["Speaker 1", "Speaker 2"]);
    expect(room.speakers[0].x).toBeLessThan(0);
    expect(room.speakers[1].x).toBeGreaterThan(0);
    room = removeSpeaker(room, 0);
    // Channel 0 is free again.
    expect(addSpeaker(room).speakers.at(-1)?.channel).toBe(0);
    expect(nextSpeakerName([{ name: "Speaker 2", x: 0, y: 0, channel: 0 }])).toBe("Speaker 3");
  });

  it("can be changed one at a time", () => {
    const room = changeSpeaker(addSpeaker(addSpeaker(undefined)), 1, { x: 50, name: "Right" });
    expect(room.speakers[1]).toMatchObject({ x: 50, name: "Right" });
    expect(room.speakers[0].name).toBe("Speaker 1");
  });

  it("make a room that pans only when there is one", () => {
    expect(hasSpeakers(undefined)).toBe(false);
    expect(hasSpeakers({ speakers: [] })).toBe(false);
    expect(hasSpeakers(addSpeaker(undefined))).toBe(true);
  });
});

describe("metres", () => {
  it("are written and read in whole centimetres", () => {
    expect(metres(250)).toBe("2.5");
    expect(metres(-300)).toBe("-3");
    expect(centimetres("2,5")).toBe(250);
    expect(centimetres(" -3 ")).toBe(-300);
    expect(centimetres("")).toBeUndefined();
    expect(centimetres("far")).toBeUndefined();
    expect(centimetres("101")).toBeUndefined();
  });
});

describe("a path through the room", () => {
  it("starts with two points and grows from the last", () => {
    const path = startingPath();
    expect(path).toHaveLength(2);
    const longer = addPathPoint(path);
    expect(longer).toHaveLength(3);
    expect(longer[2].x).toBe(path[1].x + 150);
    let many = path;
    for (let i = 0; i < 50; i++) many = addPathPoint(many);
    expect(many).toHaveLength(MAX_PATH_POINTS);
  });

  it("moves a point and keeps at least two", () => {
    const path = addPathPoint(startingPath());
    expect(changePathPoint(path, 1, { y: 50 })[1].y).toBe(50);
    expect(changePathPoint(path, 1, { y: 50 })[0]).toEqual(path[0]);
    expect(removePathPoint(path, 1)).toHaveLength(2);
    expect(removePathPoint(removePathPoint(path, 1), 0)).toHaveLength(2);
  });
});
