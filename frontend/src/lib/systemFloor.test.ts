import { describe, expect, it } from "vitest";
import { minimumSystemVersions, unmetSystemFloor, unsupportedSystemMessage } from "./systemFloor";

describe("minimumSystemVersions (#1513)", () => {
  it("reads the floors of latest.json", () => {
    expect(minimumSystemVersions({ version: "1.2.0", minimumSystemVersions: { macos: "13.0", linux: "2.39" } })).toEqual({
      macos: "13.0",
      linux: "2.39",
    });
  });

  it("is empty for a manifest without floors, as every release before 1.0.0 has", () => {
    expect(minimumSystemVersions({ version: "0.30.0", platforms: {} })).toEqual({});
  });

  it("ignores floors that aren't strings, and a field that isn't an object", () => {
    expect(minimumSystemVersions({ minimumSystemVersions: { macos: 13, windows: "10.0.19041", linux: null } })).toEqual({
      windows: "10.0.19041",
    });
    expect(minimumSystemVersions({ minimumSystemVersions: "13.0" })).toEqual({});
    expect(minimumSystemVersions({ minimumSystemVersions: ["13.0"] })).toEqual({});
  });
});

describe("unmetSystemFloor (#1513)", () => {
  it("reports a macOS older than the release's floor", () => {
    expect(unmetSystemFloor({ macos: "13.0" }, { os: "macos", version: "12.7.4" })).toEqual({
      os: "macos",
      required: "13.0",
      current: "12.7.4",
    });
  });

  it("accepts the floor itself, however many parts either version has", () => {
    expect(unmetSystemFloor({ macos: "13.0" }, { os: "macos", version: "13" })).toBeNull();
    expect(unmetSystemFloor({ macos: "13" }, { os: "macos", version: "13.0.0" })).toBeNull();
    expect(unmetSystemFloor({ macos: "13.0" }, { os: "macos", version: "13.6.1" })).toBeNull();
    expect(unmetSystemFloor({ macos: "13.0" }, { os: "macos", version: "26.1" })).toBeNull();
  });

  it("compares the parts as numbers, not as text", () => {
    expect(unmetSystemFloor({ linux: "2.39" }, { os: "linux", version: "2.9" })).toEqual({
      os: "linux",
      required: "2.39",
      current: "2.9",
    });
    expect(unmetSystemFloor({ linux: "2.39" }, { os: "linux", version: "2.100" })).toBeNull();
  });

  it("compares a Windows build number", () => {
    expect(unmetSystemFloor({ windows: "10.0.19041" }, { os: "windows", version: "10.0.17763" })).toEqual({
      os: "windows",
      required: "10.0.19041",
      current: "10.0.17763",
    });
    expect(unmetSystemFloor({ windows: "10.0.19041" }, { os: "windows", version: "10.0.26100" })).toBeNull();
  });

  it("uses only the floor of the running system", () => {
    expect(unmetSystemFloor({ macos: "13.0", windows: "10.0.19041" }, { os: "linux", version: "2.31" })).toBeNull();
  });

  it("offers the release when either version can't be compared", () => {
    expect(unmetSystemFloor({ macos: "13.0" }, { os: "macos", version: null })).toBeNull();
    expect(unmetSystemFloor({ macos: "13.0" }, { os: "macos", version: "" })).toBeNull();
    expect(unmetSystemFloor({ macos: "13.0" }, { os: "macos", version: "12.7-beta" })).toBeNull();
    expect(unmetSystemFloor({ macos: "thirteen" }, { os: "macos", version: "12.7" })).toBeNull();
    expect(unmetSystemFloor({ macos: "13..0" }, { os: "macos", version: "12.7" })).toBeNull();
  });
});

describe("unsupportedSystemMessage (#1513)", () => {
  it("names the macOS the release needs and says the installed version is the last one", () => {
    expect(unsupportedSystemMessage("1.2.0", "1.1.0", { os: "macos", required: "13.0", current: "12.7.4" })).toBe(
      "Browsitory v1.2.0 needs macOS 13.0 or newer. This Mac has macOS 12.7.4, so v1.1.0 is the last version of Browsitory for it.",
    );
  });

  it("names the Windows build and the glibc version", () => {
    expect(unsupportedSystemMessage("1.2.0", "1.1.0", { os: "windows", required: "10.0.19041", current: "10.0.17763" })).toBe(
      "Browsitory v1.2.0 needs Windows build 10.0.19041 or newer. This computer has build 10.0.17763, so v1.1.0 is the last version of Browsitory for it.",
    );
    expect(unsupportedSystemMessage("1.2.0", "1.1.0", { os: "linux", required: "2.41", current: "2.39" })).toBe(
      "Browsitory v1.2.0 needs glibc 2.41 or newer. This system has glibc 2.39, so v1.1.0 is the last version of Browsitory for it.",
    );
  });
});
