import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { RemoteInfo } from "../ipc/RepoClient";
import { PushBranchDialog } from "./PushBranchDialog";

const remote = (name: string): RemoteInfo => ({ name, fetchUrl: name, pushUrl: null, authMode: null, authUsername: null });
const commit = { id: "abc1234def5678abc1234def5678abc1234def56", shortId: "abc1234" };

describe("PushBranchDialog's What to push (#1398)", () => {
  function renderDialog() {
    const onPush = vi.fn();
    const onPushCommit = vi.fn();
    render(
      <PushBranchDialog
        localBranch="main"
        remotes={[remote("origin")]}
        branchUpstream="origin/main"
        commit={commit}
        onPush={onPush}
        onPushCommit={onPushCommit}
        onCancel={() => {}}
      />,
    );
    return { onPush, onPushCommit };
  }

  it("pushes the branch tip by default", () => {
    const { onPush, onPushCommit } = renderDialog();
    expect(screen.getByLabelText("What to push")).toHaveValue("tip");
    fireEvent.click(screen.getByRole("button", { name: "Push" }));
    expect(onPush).toHaveBeenCalledWith("origin", "main", false);
    expect(onPushCommit).not.toHaveBeenCalled();
  });

  it("pushes the selected commit to the remote branch instead, without setting an upstream", () => {
    const { onPush, onPushCommit } = renderDialog();
    const what = screen.getByLabelText("What to push");
    expect(screen.getByRole("option", { name: "Commit abc1234" })).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Branch tip (main)" })).toBeInTheDocument();
    fireEvent.change(what, { target: { value: "commit" } });
    expect(screen.getByLabelText("Set as upstream")).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Remote branch"), { target: { value: "review" } });
    fireEvent.click(screen.getByRole("button", { name: "Push" }));
    expect(onPushCommit).toHaveBeenCalledWith("origin", "review", commit.id);
    expect(onPush).not.toHaveBeenCalled();
  });

  it("has no What to push without a selected commit", () => {
    render(
      <PushBranchDialog localBranch="main" remotes={[remote("origin")]} branchUpstream={null} onPush={() => {}} onCancel={() => {}} />,
    );
    expect(screen.queryByLabelText("What to push")).toBeNull();
  });
});
