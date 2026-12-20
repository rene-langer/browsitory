import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import type { RepoClient } from "./ipc/RepoClient";
import { fakeRepoClient } from "./test/fakeRepoClient";
import { DEFAULT_ZOOM, writeZoom } from "./lib/zoom";

vi.setConfig({ testTimeout: 20_000 });

afterEach(() => {
  writeZoom(DEFAULT_ZOOM);
  localStorage.clear();
});

function fakeClient(overrides: Partial<RepoClient> = {}): RepoClient {
  return fakeRepoClient(overrides, "empty");
}

async function chooseHelpItem(name: string) {
  fireEvent.click(await screen.findByRole("button", { name: "Help" }));
  fireEvent.click(await screen.findByRole("menuitem", { name }));
}

// #1491: the log a bug report needs, one click away: the desktop app's log folder, the
// extension's output channel.
describe("the log from the Help menu", () => {
  it("opens the log folder in the desktop app", async () => {
    const openLogs = vi.fn(async () => {});
    render(<App client={fakeClient({ openLogs })} />);
    await chooseHelpItem("Open log folder");
    await waitFor(() => expect(openLogs).toHaveBeenCalledOnce());
  });

  it("shows the Browsitory output in VSCode", async () => {
    const openLogs = vi.fn(async () => {});
    render(<App toolHost="vscode" client={fakeClient({ openLogs })} />);
    await chooseHelpItem("Show Browsitory output");
    await waitFor(() => expect(openLogs).toHaveBeenCalledOnce());
  });

  it("says why the folder didn't open", async () => {
    const openLogs = vi.fn(async () => {
      throw new Error("no file manager");
    });
    render(<App client={fakeClient({ openLogs })} />);
    await chooseHelpItem("Open log folder");
    expect(await screen.findByText("Couldn't open the log folder: no file manager")).toBeInTheDocument();
  });
});

// #1459: Ctrl/Cmd+= / - / 0 zoom the desktop window, kept on this computer.
describe("window zoom", () => {
  const key = (key: string, modifiers: Partial<KeyboardEventInit> = {}) =>
    fireEvent.keyDown(window, { key, ctrlKey: true, ...modifiers });

  it("zooms in, out and back with the keys and keeps the level", async () => {
    const setZoom = vi.fn(async () => {});
    render(<App client={fakeClient({ setZoom })} />);
    await screen.findByRole("button", { name: "Help" });

    key("=");
    await waitFor(() => expect(setZoom).toHaveBeenLastCalledWith(1.1));
    key("+", { shiftKey: true });
    await waitFor(() => expect(setZoom).toHaveBeenLastCalledWith(1.25));
    expect(localStorage.getItem("zoom")).toBe("125");
    key("-");
    await waitFor(() => expect(setZoom).toHaveBeenLastCalledWith(1.1));
    key("0", { code: "Digit0" });
    await waitFor(() => expect(setZoom).toHaveBeenLastCalledWith(1));
    expect(localStorage.getItem("zoom")).toBe("100");
  });

  it("applies the kept level at start", async () => {
    localStorage.setItem("zoom", "150");
    const setZoom = vi.fn(async () => {});
    render(<App client={fakeClient({ setZoom })} />);
    await waitFor(() => expect(setZoom).toHaveBeenCalledWith(1.5));
  });

  it("leaves the window alone at start at 100 %", async () => {
    const setZoom = vi.fn(async () => {});
    render(<App client={fakeClient({ setZoom })} />);
    await screen.findByRole("button", { name: "Help" });
    expect(setZoom).not.toHaveBeenCalled();
  });

  it("leaves zooming to VSCode in the extension", async () => {
    localStorage.setItem("zoom", "150");
    const setZoom = vi.fn(async () => {});
    render(<App toolHost="vscode" client={fakeClient({ setZoom })} />);
    await screen.findByRole("button", { name: "Help" });
    key("=");
    expect(setZoom).not.toHaveBeenCalled();
  });
});
