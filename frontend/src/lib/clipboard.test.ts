import { afterEach, describe, expect, it, vi } from "vitest";
import { copyText, readText } from "./clipboard";

const original = Object.getOwnPropertyDescriptor(navigator, "clipboard");
const stubClipboard = (value: unknown) =>
  Object.defineProperty(navigator, "clipboard", { value, configurable: true });

describe("copyText (#614)", () => {
  afterEach(() => {
    if (original !== undefined) Object.defineProperty(navigator, "clipboard", original);
    else stubClipboard(undefined);
  });

  it("writes the text as plain text", async () => {
    const writeText = vi.fn(async () => {});
    stubClipboard({ writeText });
    await copyText("feat/foo");
    expect(writeText).toHaveBeenCalledWith("feat/foo");
  });

  it("rejects when the clipboard refuses the write", async () => {
    stubClipboard({ writeText: vi.fn(async () => Promise.reject(new Error("Write permission denied."))) });
    await expect(copyText("x")).rejects.toThrow("Write permission denied.");
  });

  it("rejects when there is no clipboard", async () => {
    stubClipboard(undefined);
    await expect(copyText("x")).rejects.toThrow("The clipboard isn't available.");
  });
});

describe("readText (#1321)", () => {
  afterEach(() => {
    if (original !== undefined) Object.defineProperty(navigator, "clipboard", original);
    else stubClipboard(undefined);
  });

  it("reads the clipboard's plain text", async () => {
    stubClipboard({ readText: vi.fn(async () => "diff --git a/x b/x\n") });
    await expect(readText()).resolves.toBe("diff --git a/x b/x\n");
  });

  it("rejects when the clipboard refuses the read", async () => {
    stubClipboard({ readText: vi.fn(async () => Promise.reject(new Error("Read permission denied."))) });
    await expect(readText()).rejects.toThrow("Read permission denied.");
  });

  it("rejects when there is no clipboard to read", async () => {
    stubClipboard({ writeText: vi.fn() });
    await expect(readText()).rejects.toThrow("The clipboard isn't available.");
  });
});
