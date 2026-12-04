import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AddSubmoduleDialog } from "./AddSubmoduleDialog";
import { describedByText } from "../test/describedBy";

function renderDialog(overrides: Partial<Parameters<typeof AddSubmoduleDialog>[0]> = {}) {
  const props = {
    disabled: false,
    disabledReason: null,
    onAdd: vi.fn(async () => ({ failure: null as string | null, missingCredential: false })),
    onCancel: vi.fn(),
    ...overrides,
  };
  render(<AddSubmoduleDialog {...props} />);
  return props;
}

const field = (name: string) => screen.getByRole("textbox", { name });

describe("AddSubmoduleDialog (#1258)", () => {
  it("adds the URL in the folder it names after the repository, without a branch", async () => {
    const { onAdd } = renderDialog();
    expect(screen.getByRole("dialog", { name: "Add submodule" })).toBeInTheDocument();

    fireEvent.change(field("URL"), { target: { value: "  https://example.test/org/lib.git  " } });
    expect(field("Folder")).toHaveValue("lib");
    fireEvent.click(screen.getByRole("button", { name: "Add submodule" }));

    await waitFor(() => expect(onAdd).toHaveBeenCalledWith("https://example.test/org/lib.git", "lib", null, null));
  });

  it("keeps a folder the user typed, and passes a branch", async () => {
    const { onAdd } = renderDialog();

    fireEvent.change(field("Folder"), { target: { value: " libs/core " } });
    fireEvent.change(field("URL"), { target: { value: "../core.git" } });
    fireEvent.change(field("Branch"), { target: { value: " dev " } });
    expect(field("Folder")).toHaveValue(" libs/core ");
    fireEvent.click(screen.getByRole("button", { name: "Add submodule" }));

    await waitFor(() => expect(onAdd).toHaveBeenCalledWith("../core.git", "libs/core", "dev", null));
  });

  it("says what is missing while the URL or the folder is empty", () => {
    renderDialog();
    const add = screen.getByRole("button", { name: "Add submodule" });

    expect(add).toBeDisabled();
    expect(describedByText(add)).toBe("Enter the repository's URL and the folder to put it in.");
    fireEvent.change(field("URL"), { target: { value: "https://example.test/lib.git" } });
    fireEvent.change(field("Folder"), { target: { value: "  " } });
    expect(add).toBeDisabled();
    fireEvent.change(field("Folder"), { target: { value: "lib" } });
    expect(add).toBeEnabled();
  });

  it("shows a failure inline and keeps what was typed", async () => {
    const onAdd = vi.fn(async () => ({
      failure: "Couldn't add submodule lib: 'lib' already exists.",
      missingCredential: false,
    }));
    renderDialog({ onAdd });

    fireEvent.change(field("URL"), { target: { value: "https://example.test/lib.git" } });
    fireEvent.click(screen.getByRole("button", { name: "Add submodule" }));

    expect(await screen.findByText("Couldn't add submodule lib: 'lib' already exists.")).toBeInTheDocument();
    expect(field("URL")).toHaveValue("https://example.test/lib.git");
    expect(field("Folder")).toHaveValue("lib");
  });

  it("waits while a repository operation runs, and says why", () => {
    const { onAdd } = renderDialog({ disabled: true, disabledReason: "A rebase is in progress." });

    fireEvent.change(field("URL"), { target: { value: "https://example.test/lib.git" } });
    const add = screen.getByRole("button", { name: "Add submodule" });
    expect(add).toBeDisabled();
    expect(describedByText(add)).toBe("A rebase is in progress.");
    fireEvent.click(add);
    expect(onAdd).not.toHaveBeenCalled();
  });

  // #1287: like Clone, a token for an https URL, sent only with its username.
  it("offers HTTPS credentials for an https URL only, and passes the typed token", async () => {
    const { onAdd } = renderDialog();

    fireEvent.change(field("URL"), { target: { value: "git@example.test:org/lib.git" } });
    expect(screen.queryByRole("button", { name: "HTTPS credentials (optional)" })).toBeNull();
    fireEvent.change(field("URL"), { target: { value: "https://example.test/org/lib.git" } });
    const toggle = screen.getByRole("button", { name: "HTTPS credentials (optional)" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    fireEvent.change(field("Username"), { target: { value: " alice " } });
    fireEvent.change(screen.getByLabelText("Token"), { target: { value: "tok" } });
    fireEvent.click(screen.getByRole("button", { name: "Add submodule" }));

    await waitFor(() =>
      expect(onAdd).toHaveBeenCalledWith("https://example.test/org/lib.git", "lib", null, {
        username: "alice",
        token: "tok",
      }),
    );
  });

  it("sends no token without a username, nor for a URL that isn't https", async () => {
    const { onAdd } = renderDialog();

    fireEvent.change(field("URL"), { target: { value: "https://example.test/org/lib.git" } });
    fireEvent.click(screen.getByRole("button", { name: "HTTPS credentials (optional)" }));
    fireEvent.change(screen.getByLabelText("Token"), { target: { value: "tok" } });
    fireEvent.click(screen.getByRole("button", { name: "Add submodule" }));
    await waitFor(() => expect(onAdd).toHaveBeenCalledTimes(1));
    expect(onAdd).toHaveBeenLastCalledWith("https://example.test/org/lib.git", "lib", null, null);

    fireEvent.change(field("Username"), { target: { value: "alice" } });
    fireEvent.change(field("URL"), { target: { value: "ssh://git@example.test/org/lib.git" } });
    fireEvent.click(screen.getByRole("button", { name: "Add submodule" }));
    await waitFor(() => expect(onAdd).toHaveBeenCalledTimes(2));
    expect(onAdd).toHaveBeenLastCalledWith("ssh://git@example.test/org/lib.git", "lib", null, null);
  });

  it("opens the token fields when the repository needs a credential", async () => {
    const failure = "Couldn't add submodule lib: This repository needs a username and token.";
    const onAdd = vi.fn(async () => ({ failure, missingCredential: true }));
    renderDialog({ onAdd });

    fireEvent.change(field("URL"), { target: { value: "https://example.test/org/lib.git" } });
    fireEvent.click(screen.getByRole("button", { name: "Add submodule" }));

    expect(await screen.findByText(failure)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "HTTPS credentials (optional)" })).toHaveAttribute("aria-expanded", "true");
    expect(field("Username")).toHaveValue("");
    expect(screen.getByText("Saved to your system keychain only if the submodule is added.")).toBeInTheDocument();
  });

  it("cancels", () => {
    const { onCancel } = renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });
});
