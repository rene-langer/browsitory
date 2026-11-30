import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { RepoClient, Workspace } from "../ipc/RepoClient";
import { WorkspaceEditor } from "./WorkspaceEditor";
import { fakeRepoClient } from "../test/fakeRepoClient";

function fakeClient(overrides: Partial<RepoClient> = {}): RepoClient {
  return fakeRepoClient({
    pickRepoFolder: vi.fn().mockResolvedValue(null),
    scanReposInRoot: vi.fn().mockResolvedValue([]),
    ...overrides,
  });
}

describe("WorkspaceEditor", () => {
  it("lists a member repository by its tab name when it has one (#625)", async () => {
    const client = fakeClient({
      pickRepoFolder: vi.fn().mockResolvedValue("/work"),
      scanReposInRoot: vi.fn().mockResolvedValue(["/work/api", "/work/web"]),
    });
    const aliases = new Map([["/work/web", "storefront"]]);
    render(<WorkspaceEditor client={client} aliases={aliases} onSave={vi.fn()} onCancel={vi.fn()} />);
    fireEvent.click(screen.getByText("Choose root folder"));
    expect(await screen.findByText("storefront")).toHaveAttribute("title", "/work/web");
    expect(screen.getByText("api")).toBeInTheDocument();
  });

  describe("a root reached through another spelling (#1251)", () => {
    const linked: Workspace = {
      id: "ws-linked",
      name: "Linked",
      rootPath: "/link",
      memberPaths: ["/link/web"],
    };

    it("lists a member by the tab name kept under its canonical path, resolving all members in one call", async () => {
      const canonicalRepoPaths = vi.fn().mockResolvedValue(["/real/api", "/real/web"]);
      const client = fakeClient({
        scanReposInRoot: vi.fn().mockResolvedValue(["/link/api", "/link/web"]),
        canonicalRepoPaths,
      });
      const aliases = new Map([["/real/web", "storefront"]]);
      const onSave = vi.fn().mockResolvedValue(undefined);
      render(<WorkspaceEditor client={client} existing={linked} aliases={aliases} onSave={onSave} onCancel={vi.fn()} />);

      expect(await screen.findByText("storefront")).toHaveAttribute("title", "/link/web");
      expect(screen.getByText("api")).toHaveAttribute("title", "/link/api");
      expect(canonicalRepoPaths).toHaveBeenCalledTimes(1);
      expect(canonicalRepoPaths).toHaveBeenCalledWith(["/link/api", "/link/web"]);

      // The members stay as the scan lists them.
      expect(screen.getByLabelText("/link/web")).toBeChecked();
      expect(screen.getByLabelText("/link/api")).not.toBeChecked();
      fireEvent.click(screen.getByText("Save"));
      await waitFor(() => expect(onSave).toHaveBeenCalledWith("Linked", "/link", ["/link/web"]));
    });

    it("looks a member that resolves to no repository up by its scanned path", async () => {
      const client = fakeClient({
        scanReposInRoot: vi.fn().mockResolvedValue(["/link/api", "/link/web"]),
        canonicalRepoPaths: vi.fn().mockResolvedValue([null, "/real/web"]),
      });
      const aliases = new Map([
        ["/link/api", "backend"],
        ["/real/web", "storefront"],
      ]);
      render(<WorkspaceEditor client={client} existing={linked} aliases={aliases} onSave={vi.fn()} onCancel={vi.fn()} />);

      expect(await screen.findByText("backend")).toHaveAttribute("title", "/link/api");
      expect(screen.getByText("storefront")).toHaveAttribute("title", "/link/web");
    });

    it("still lists the members, by their scanned paths, when resolving them fails", async () => {
      const client = fakeClient({
        scanReposInRoot: vi.fn().mockResolvedValue(["/link/api", "/link/web"]),
        canonicalRepoPaths: vi.fn().mockRejectedValue(new Error("sidecar gone")),
      });
      const aliases = new Map([["/link/web", "storefront"]]);
      const onSave = vi.fn().mockResolvedValue(undefined);
      render(<WorkspaceEditor client={client} existing={linked} aliases={aliases} onSave={onSave} onCancel={vi.fn()} />);

      expect(await screen.findByText("storefront")).toHaveAttribute("title", "/link/web");
      expect(screen.getByText("api")).toBeInTheDocument();
      expect(screen.queryByText(/sidecar gone/)).not.toBeInTheDocument();
      fireEvent.click(screen.getByText("Save"));
      await waitFor(() => expect(onSave).toHaveBeenCalledWith("Linked", "/link", ["/link/web"]));
    });
  });

  describe("create mode", () => {
    it("shows a root-picker button before any root is chosen", () => {
      render(<WorkspaceEditor client={fakeClient()} onSave={vi.fn()} onCancel={vi.fn()} />);
      expect(screen.getByText("Choose root folder")).toBeInTheDocument();
      expect(screen.queryByRole("checkbox")).not.toBeInTheDocument();
    });

    it("scans the picked root and pre-checks every found repo, defaulting the name to the root's basename", async () => {
      const scanReposInRoot = vi.fn().mockResolvedValue(["/projects/root/a", "/projects/root/b"]);
      const client = fakeClient({
        pickRepoFolder: vi.fn().mockResolvedValue("/projects/root"),
        scanReposInRoot,
      });
      render(<WorkspaceEditor client={client} onSave={vi.fn()} onCancel={vi.fn()} />);
      expect(scanReposInRoot).not.toHaveBeenCalled();

      fireEvent.click(screen.getByText("Choose root folder"));

      await waitFor(() => expect(scanReposInRoot).toHaveBeenCalledWith("/projects/root"));
      await waitFor(() => expect(screen.getAllByRole("checkbox")).toHaveLength(2));
      for (const checkbox of screen.getAllByRole("checkbox")) {
        expect(checkbox).toBeChecked();
      }
      expect(screen.getByLabelText("Workspace name")).toHaveValue("root");
    });

    it("save calls onSave with the name, root, and only the checked members", async () => {
      const client = fakeClient({
        pickRepoFolder: vi.fn().mockResolvedValue("/projects/root"),
        scanReposInRoot: vi.fn().mockResolvedValue(["/projects/root/a", "/projects/root/b"]),
      });
      const onSave = vi.fn().mockResolvedValue(undefined);
      render(<WorkspaceEditor client={client} onSave={onSave} onCancel={vi.fn()} />);

      fireEvent.click(screen.getByText("Choose root folder"));
      await waitFor(() => expect(screen.getAllByRole("checkbox")).toHaveLength(2));

      fireEvent.click(screen.getByLabelText("/projects/root/b"));
      fireEvent.change(screen.getByLabelText("Workspace name"), { target: { value: "My Root" } });
      fireEvent.click(screen.getByText("Save"));

      await waitFor(() => expect(onSave).toHaveBeenCalledWith("My Root", "/projects/root", ["/projects/root/a"]));
    });

    it("save is disabled when no member is checked", async () => {
      const client = fakeClient({
        pickRepoFolder: vi.fn().mockResolvedValue("/projects/root"),
        scanReposInRoot: vi.fn().mockResolvedValue(["/projects/root/a"]),
      });
      render(<WorkspaceEditor client={client} onSave={vi.fn()} onCancel={vi.fn()} />);

      fireEvent.click(screen.getByText("Choose root folder"));
      await waitFor(() => expect(screen.getAllByRole("checkbox")).toHaveLength(1));
      fireEvent.click(screen.getByLabelText("/projects/root/a"));

      expect(screen.getByText("Save")).toBeDisabled();
    });

    it("cancelling the root-picker dialog leaves the picker step showing", async () => {
      const client = fakeClient({ pickRepoFolder: vi.fn().mockResolvedValue(null) });
      render(<WorkspaceEditor client={client} onSave={vi.fn()} onCancel={vi.fn()} />);

      fireEvent.click(screen.getByText("Choose root folder"));

      await waitFor(() => expect(client.pickRepoFolder).toHaveBeenCalled());
      expect(screen.getByText("Choose root folder")).toBeInTheDocument();
    });
  });

  describe("edit mode", () => {
    const existing: Workspace = {
      id: "ws-1",
      name: "Services",
      rootPath: "/projects/root",
      memberPaths: ["/projects/root/a"],
    };

    it("keeps save disabled until the explicit scan removes vanished saved members", async () => {
      let resolveScan!: (paths: string[]) => void;
      const scanReposInRoot = vi.fn().mockReturnValue(
        new Promise<string[]>((resolve) => {
          resolveScan = resolve;
        }),
      );
      const onSave = vi.fn().mockResolvedValue(undefined);
      render(
        <WorkspaceEditor
          client={fakeClient({ scanReposInRoot })}
          existing={{
            ...existing,
            memberPaths: ["/projects/root/a", "/projects/root/vanished"],
          }}
          onSave={onSave}
          onCancel={vi.fn()}
        />,
      );

      const saveButton = screen.getByRole("button", { name: "Save" });
      expect(saveButton).toBeDisabled();
      fireEvent.click(saveButton);
      expect(onSave).not.toHaveBeenCalled();

      await act(async () => resolveScan(["/projects/root/a"]));
      await waitFor(() => expect(saveButton).toBeEnabled());
      fireEvent.click(saveButton);

      await waitFor(() =>
        expect(onSave).toHaveBeenCalledWith("Services", "/projects/root", ["/projects/root/a"]),
      );
    });

    it("scans the existing root immediately, pre-checking current members and leaving new finds unchecked", async () => {
      const scanReposInRoot = vi.fn().mockResolvedValue(["/projects/root/a", "/projects/root/c"]);
      const client = fakeClient({
        scanReposInRoot,
      });
      render(<WorkspaceEditor client={client} existing={existing} onSave={vi.fn()} onCancel={vi.fn()} />);

      await waitFor(() => expect(scanReposInRoot).toHaveBeenCalledWith("/projects/root"));
      await waitFor(() => expect(screen.getAllByRole("checkbox")).toHaveLength(2));
      expect(screen.getByLabelText("/projects/root/a")).toBeChecked();
      expect(screen.getByLabelText("/projects/root/c")).not.toBeChecked();
      expect(screen.getByLabelText("Workspace name")).toHaveValue("Services");
      expect(screen.queryByText("Choose root folder")).not.toBeInTheDocument();
    });

    it("save calls onSave with the immutable existing root", async () => {
      const client = fakeClient({ scanReposInRoot: vi.fn().mockResolvedValue(["/projects/root/a"]) });
      const onSave = vi.fn().mockResolvedValue(undefined);
      render(<WorkspaceEditor client={client} existing={existing} onSave={onSave} onCancel={vi.fn()} />);

      await waitFor(() => expect(screen.getAllByRole("checkbox")).toHaveLength(1));
      fireEvent.click(screen.getByText("Save"));

      await waitFor(() => expect(onSave).toHaveBeenCalledWith("Services", "/projects/root", ["/projects/root/a"]));
    });

    it("drops saved members that are no longer returned by an explicit edit scan", async () => {
      const workspaceWithVanishedMember = {
        ...existing,
        memberPaths: ["/projects/root/a", "/projects/root/vanished"],
      };
      const client = fakeClient({
        scanReposInRoot: vi.fn().mockResolvedValue(["/projects/root/a", "/projects/root/c"]),
      });
      const onSave = vi.fn().mockResolvedValue(undefined);
      render(
        <WorkspaceEditor
          client={client}
          existing={workspaceWithVanishedMember}
          onSave={onSave}
          onCancel={vi.fn()}
        />,
      );

      await waitFor(() => expect(screen.getAllByRole("checkbox")).toHaveLength(2));
      fireEvent.click(screen.getByText("Save"));

      await waitFor(() =>
        expect(onSave).toHaveBeenCalledWith("Services", "/projects/root", ["/projects/root/a"]),
      );
    });
  });

  it("cancel calls onCancel", () => {
    const onCancel = vi.fn();
    render(<WorkspaceEditor client={fakeClient()} onSave={vi.fn()} onCancel={onCancel} />);
    fireEvent.click(screen.getByText("Cancel"));
    expect(onCancel).toHaveBeenCalled();
  });
});
