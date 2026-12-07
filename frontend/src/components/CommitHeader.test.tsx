import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { CommitDetails, CommitSignature, ForgeRepository, GraphCommit, RepoClient } from "../ipc/RepoClient";
import { formatAbsoluteDate } from "../lib/formatDate";
import { CommitHeader } from "./CommitHeader";
import { fakeRepoClient } from "../test/fakeRepoClient";
import { ForgeLinksContext, type ForgeLinks } from "../state/forgeLinksContext";

const FULL_ID = "abc1234567890abcdef1234567890abcdef12345";
const PARENT_ID = "def4567890abcdef1234567890abcdef12345678";

const commit: GraphCommit = {
  id: FULL_ID,
  shortId: "abc1234",
  summary: "Fix the thing",
  authorName: "Jane Doe",
  authorEmail: "jane@example.com",
  timestamp: 1_700_000_000,
  parentIds: [PARENT_ID],
  branchRefs: [],
  remoteBranchRefs: [],
};

const UNSIGNED: CommitSignature = { status: "unsigned", format: null, signer: null, key: null, detail: null };

function clientWithMessage(
  message: string,
  signature: CommitSignature | Promise<CommitSignature> | Error = UNSIGNED,
): RepoClient {
  return fakeRepoClient({
    getCommitMessage: vi.fn(async () => message),
    getCommitSignature: vi.fn(async () => {
      if (signature instanceof Error) throw signature;
      return signature;
    }),
  });
}

function renderHeader(overrides: Partial<React.ComponentProps<typeof CommitHeader>> = {}) {
  return render(
    <CommitHeader
      repoPath="/repo"
      client={clientWithMessage("Fix the thing\n")}
      commitId={FULL_ID}
      commit={commit}
      knownCommitIds={new Set()}
      onSelectRow={() => {}}
      {...overrides}
    />,
  );
}

describe("CommitHeader", () => {
  it("shows author, full SHA, subject, body and parents", async () => {
    renderHeader({
      client: clientWithMessage("Fix the thing\n\nLonger explanation\nover two lines.\n"),
      knownCommitIds: new Set([PARENT_ID]),
    });

    expect(screen.getByText(/Jane Doe/)).toBeInTheDocument();
    expect(screen.getByText(/jane@example.com/)).toBeInTheDocument();
    expect(screen.getByText(FULL_ID)).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Fix the thing" })).toBeInTheDocument();
    expect(await screen.findByText(/Longer explanation/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: `Go to parent ${PARENT_ID.slice(0, 7)}` })).toBeInTheDocument();
  });

  it("selects a parent commit when its link is clicked", async () => {
    const onSelectRow = vi.fn();
    renderHeader({ knownCommitIds: new Set([PARENT_ID]), onSelectRow });

    fireEvent.click(screen.getByRole("button", { name: /Go to parent/ }));

    expect(onSelectRow).toHaveBeenCalledWith({ commitId: PARENT_ID });
  });

  it("renders a parent that is not in the loaded history as plain text", () => {
    renderHeader();

    expect(screen.queryByRole("button", { name: /Go to parent/ })).toBeNull();
    expect(screen.getByText(PARENT_ID.slice(0, 7))).toBeInTheDocument();
  });

  it("links the loaded children and selects one on click (#618)", () => {
    const onSelectRow = vi.fn();
    const children = ["1111111aaaa", "2222222bbbb"];
    renderHeader({ childIds: children, onSelectRow });

    expect(screen.getByText("Children")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Go to child 2222222" }));
    expect(onSelectRow).toHaveBeenCalledWith({ commitId: "2222222bbbb" });
    expect(screen.getByRole("button", { name: "Go to child 1111111" })).toBeInTheDocument();
  });

  it("names a single child, and shows no row without children (#618)", () => {
    const { unmount } = renderHeader({ childIds: ["1111111aaaa"] });
    expect(screen.getByText("Child")).toBeInTheDocument();
    unmount();
    renderHeader();
    expect(screen.queryByText(/^Child/)).toBeNull();
  });

  it("copies the full SHA", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    renderHeader();

    fireEvent.click(screen.getByRole("button", { name: "Copy full SHA" }));

    await waitFor(() => expect(writeText).toHaveBeenCalledWith(FULL_ID));
  });

  it("says so when the SHA can't be copied (#614)", async () => {
    const writeText = vi.fn(async () => Promise.reject(new Error("Write permission denied.")));
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    renderHeader();

    fireEvent.click(screen.getByRole("button", { name: "Copy full SHA" }));

    expect(await screen.findByText("Couldn't copy the SHA: Write permission denied.")).toBeInTheDocument();
  });

  describe("annotated tags (#1297, #1298)", () => {
    const tagged = {
      name: "v1.0",
      targetId: "tagobject",
      commitId: FULL_ID,
      annotated: true,
      message: "Release 1.0\n\nSee https://example.com/notes\n",
      taggerName: "Ada Lovelace",
      timestamp: 1_700_000_500,
      creatorTimestamp: null,
      versionRank: 0,
    };

    it("shows each annotated tag's tagger, date and full message, with links", async () => {
      renderHeader({ tags: [tagged] });

      const section = await screen.findByRole("region", { name: "Tag v1.0" });
      expect(section).toHaveTextContent("Ada Lovelace");
      expect(section).toHaveTextContent(formatAbsoluteDate(1_700_000_500));
      expect(within(section).getByText(/Release 1\.0/)).toBeInTheDocument();
      expect(within(section).getByRole("link", { name: "https://example.com/notes" })).toBeInTheDocument();
    });

    it("shows a signed tag's signature status, checked by tag name", async () => {
      const getTagSignature = vi.fn(async () => ({
        status: "good" as const,
        format: "ssh" as const,
        signer: "ada@example.com",
        key: "SHA256:abcdefghijklmnopqrstuvwxyz",
        detail: null,
      }));
      const client = fakeRepoClient({
        getCommitMessage: vi.fn(async () => "Fix the thing\n"),
        getTagSignature,
      });
      renderHeader({ client, tags: [tagged] });

      const section = await screen.findByRole("region", { name: "Tag v1.0" });
      expect(await within(section).findByText("Good signature")).toBeInTheDocument();
      expect(within(section).getByText("ada@example.com")).toBeInTheDocument();
      expect(getTagSignature).toHaveBeenCalledWith("/repo", "v1.0");
    });

    it("shows no signature row for an unsigned tag, and no section for a lightweight one", async () => {
      const lightweight = { ...tagged, name: "light", annotated: false, message: null, taggerName: null, timestamp: null, creatorTimestamp: null, versionRank: 0 };
      renderHeader({ tags: [tagged, lightweight] });

      const section = await screen.findByRole("region", { name: "Tag v1.0" });
      await waitFor(() => expect(within(section).queryByText(/Checking signature/)).toBeNull());
      expect(within(section).queryByText(/signature/i)).toBeNull();
      expect(screen.queryByRole("region", { name: "Tag light" })).toBeNull();
    });
  });

  describe("signature row", () => {
    it("is hidden for an unsigned commit", async () => {
      renderHeader();
      await screen.findByText(FULL_ID);
      await waitFor(() => expect(screen.queryByText("Checking signature…")).not.toBeInTheDocument());
      expect(screen.queryByText("Signature")).not.toBeInTheDocument();
    });

    it("shows a good signature with signer and short key", async () => {
      renderHeader({
        client: clientWithMessage("Fix the thing\n", {
          status: "good",
          format: "openpgp",
          signer: "Jane Doe <jane@example.com>",
          key: "0123456789ABCDEF0123456789ABCDEF01234567",
          detail: null,
        }),
      });
      expect(await screen.findByText("Good signature")).toBeInTheDocument();
      expect(screen.getByText("Signature")).toBeInTheDocument();
      expect(screen.getByText(/Jane Doe <jane@example.com>/, { selector: "span" })).toBeInTheDocument();
      expect(screen.getByText("89ABCDEF01234567")).toHaveAttribute(
        "title",
        "0123456789ABCDEF0123456789ABCDEF01234567",
      );
    });

    it("shows the untrusted warning with the detail as a tooltip", async () => {
      renderHeader({
        client: clientWithMessage("Fix the thing\n", {
          status: "goodUntrusted",
          format: "ssh",
          signer: null,
          key: "SHA256:abcdefghijklmnop",
          detail: "signer is not in gpg.ssh.allowedSignersFile",
        }),
      });
      const pill = await screen.findByText("Valid signature, signer not trusted");
      expect(pill.closest("[data-tone]")).toHaveAttribute("data-tone", "warning");
      expect(pill.closest("[title]")).toHaveAttribute("title", "signer is not in gpg.ssh.allowedSignersFile");
    });

    it("marks a bad signature as danger", async () => {
      renderHeader({
        client: clientWithMessage("Fix the thing\n", {
          status: "bad", format: "openpgp", signer: null, key: null, detail: null,
        }),
      });
      const pill = await screen.findByText("Bad signature");
      expect(pill.closest("[data-tone]")).toHaveAttribute("data-tone", "danger");
    });

    it("shows the error status text", async () => {
      renderHeader({
        client: clientWithMessage("Fix the thing\n", {
          status: "error", format: "openpgp", signer: null, key: null, detail: "gpg was not found",
        }),
      });
      expect(await screen.findByText("Signature could not be checked")).toBeInTheDocument();
    });

    it("shows a loading text while checking", async () => {
      renderHeader({ client: clientWithMessage("Fix the thing\n", new Promise(() => {})) });
      expect(await screen.findByText("Checking signature…")).toBeInTheDocument();
    });

    it("hides the row when the fetch fails", async () => {
      renderHeader({ client: clientWithMessage("Fix the thing\n", new Error("boom")) });
      await waitFor(() => expect(screen.queryByText("Checking signature…")).not.toBeInTheDocument());
      expect(screen.queryByText("Signature")).not.toBeInTheDocument();
    });
  });

  describe("message links (#612)", () => {
    const forge: ForgeRepository = {
      provider: "GitHub",
      host: "github.com",
      owner: "acme",
      name: "app",
      remoteName: "origin",
    };
    const MESSAGE = "Fix the thing (#12)\n\nSee https://example.com/docs/a, and other/lib#3.\n  Indented line\n";

    function clientWithLinks(openExternalUrl: RepoClient["openExternalUrl"]): RepoClient {
      return fakeRepoClient({
        getCommitMessage: vi.fn(async () => MESSAGE),
        getCommitSignature: vi.fn(async () => UNSIGNED),
        openExternalUrl: vi.fn(openExternalUrl),
      });
    }

    it("links URLs and issue references and opens them in the browser", async () => {
      const client = clientWithLinks(async () => {});
      renderHeader({ client, commit: { ...commit, summary: "Fix the thing (#12)" }, issueForge: forge });

      const url = await screen.findByRole("link", { name: "https://example.com/docs/a" });
      expect(url).toHaveAttribute("title", "https://example.com/docs/a");
      fireEvent.click(url);
      await waitFor(() => expect(client.openExternalUrl).toHaveBeenLastCalledWith("https://example.com/docs/a"));

      const issue = screen.getByRole("link", { name: "#12" });
      expect(issue).toHaveAttribute("title", "https://github.com/acme/app/issues/12");
      fireEvent.click(issue);
      await waitFor(() => expect(client.openExternalUrl).toHaveBeenLastCalledWith("https://github.com/acme/app/issues/12"));

      const other = screen.getByRole("link", { name: "other/lib#3" });
      other.focus();
      fireEvent.keyDown(other, { key: "Enter" });
      await waitFor(() => expect(client.openExternalUrl).toHaveBeenLastCalledWith("https://github.com/other/lib/issues/3"));
      expect(client.openExternalUrl).toHaveBeenCalledTimes(3);
    });

    it("keeps the body's text and whitespace as it is", async () => {
      renderHeader({ client: clientWithLinks(async () => {}), issueForge: forge });

      await screen.findByRole("link", { name: "https://example.com/docs/a" });
      const body = document.querySelector("pre");
      expect(body?.textContent).toBe("See https://example.com/docs/a, and other/lib#3.\n  Indented line");
    });

    it("leaves issue references as text without a forge remote", async () => {
      renderHeader({ client: clientWithLinks(async () => {}), commit: { ...commit, summary: "Fix the thing (#12)" } });

      expect(await screen.findByRole("link", { name: "https://example.com/docs/a" })).toBeInTheDocument();
      expect(screen.queryByRole("link", { name: "#12" })).toBeNull();
      expect(screen.queryByRole("link", { name: "other/lib#3" })).toBeNull();
    });

    it("shows an inline error when the link can't be opened", async () => {
      renderHeader({
        client: clientWithLinks(async () => {
          throw new Error("Only http and https links can be opened: x");
        }),
        issueForge: forge,
      });

      fireEvent.click(await screen.findByRole("link", { name: "https://example.com/docs/a" }));

      expect(await screen.findByRole("alert")).toHaveTextContent(
        "Couldn't open the link: Only http and https links can be opened: x",
      );
      fireEvent.click(screen.getByRole("button", { name: "Dismiss error" }));
      expect(screen.queryByRole("alert")).toBeNull();
    });
  });
});

describe("CommitHeader line totals (#620)", () => {
  it("shows the files changed and the lines added and removed", () => {
    renderHeader({ lineStats: { filesChanged: 4, insertions: 120, deletions: 37, files: [] } });

    const totals = screen.getByText("Size").nextElementSibling as HTMLElement;
    expect(totals).toHaveTextContent("4 files changed, 120 lines added, 37 removed+120−37");
  });

  it("has no totals while counting or for a commit over the cap", () => {
    renderHeader({ lineStats: undefined });
    expect(screen.queryByText("Size")).toBeNull();
    cleanup();
    renderHeader({ lineStats: null });
    expect(screen.queryByText("Size")).toBeNull();
  });
});

describe("CommitHeader details (#641)", () => {
  const jane = { name: "Jane Doe", email: "jane@example.com", timestamp: 1_700_000_000 };
  const details = (overrides: Partial<CommitDetails> = {}): CommitDetails => ({
    author: jane,
    committer: jane,
    branches: [],
    remoteBranches: [],
    tags: [],
    complete: true,
    notes: [],
    describe: null,
    describeComplete: true,
    ...overrides,
  });
  const clientWithDetails = (answer: CommitDetails | Error) =>
    fakeRepoClient({
      getCommitMessage: vi.fn(async () => "Fix the thing\n"),
      getCommitSignature: vi.fn(async () => UNSIGNED),
      getCommitDetails: vi.fn(async () => {
        if (answer instanceof Error) throw answer;
        return answer;
      }),
    });
  const row = (term: string) => screen.getByText(term, { selector: "dt" }).nextElementSibling as HTMLElement;

  it("shows the date as YYYY-MM-DD HH:MM", () => {
    renderHeader();
    expect(row("Date")).toHaveTextContent(formatAbsoluteDate(commit.timestamp));
    expect(row("Date").textContent).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2} /);
  });

  it("shows a committer who isn't the author, with the commit time", async () => {
    const bob = { name: "Bob", email: "bob@example.com", timestamp: 1_700_000_600 };
    renderHeader({ client: clientWithDetails(details({ author: { ...jane, timestamp: 1_699_000_000 }, committer: bob })) });

    expect(await screen.findByText("Committer", { selector: "dt" })).toBeInTheDocument();
    expect(row("Committer")).toHaveTextContent(`Bob <bob@example.com>, ${formatAbsoluteDate(bob.timestamp)}`);
    // The Date row is the author's time once the details are in, not the graph's commit time.
    expect(row("Date")).toHaveTextContent(formatAbsoluteDate(1_699_000_000));
  });

  it("shows the commit time when the author committed it later (a rebase or an amend)", async () => {
    renderHeader({ client: clientWithDetails(details({ committer: { ...jane, timestamp: 1_700_009_000 } })) });

    expect(await screen.findByText("Committed", { selector: "dt" })).toBeInTheDocument();
    expect(row("Committed")).toHaveTextContent(formatAbsoluteDate(1_700_009_000));
    expect(screen.queryByText("Committer", { selector: "dt" })).toBeNull();
  });

  it("has no committer row when the author committed it at the same time", async () => {
    renderHeader({ client: clientWithDetails(details({ branches: ["main"] })) });

    expect(await screen.findByText("Contained in", { selector: "dt" })).toBeInTheDocument();
    expect(screen.queryByText("Committer", { selector: "dt" })).toBeNull();
    expect(screen.queryByText("Committed", { selector: "dt" })).toBeNull();
  });

  it("lists the branches, remote branches and tags that contain the commit", async () => {
    renderHeader({
      client: clientWithDetails(details({ branches: ["main", "topic"], remoteBranches: ["origin/main"], tags: ["v1.0"] })),
    });

    await screen.findByText("Contained in", { selector: "dt" });
    const list = within(row("Contained in"));
    expect(list.getByText("main")).toHaveAttribute("data-kind", "branch");
    expect(list.getByText("topic")).toHaveAttribute("data-kind", "branch");
    expect(list.getByText("origin/main")).toHaveAttribute("data-kind", "remote");
    expect(list.getByText("v1.0")).toHaveAttribute("data-kind", "tag");
  });

  // #1024: the graph badge's tag icon, not a "#" that reads as an issue reference.
  it("marks a tag with the graph's tag icon", async () => {
    renderHeader({ client: clientWithDetails(details({ branches: ["main"], tags: ["v1.0"] })) });
    await screen.findByText("Contained in", { selector: "dt" });
    const list = within(row("Contained in"));
    const tag = list.getByText("v1.0");
    expect(tag.querySelector("svg.lucide-tag")).not.toBeNull();
    expect(tag.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
    expect(list.getByText("main").querySelector("svg")).toBeNull();
  });

  it("says when no branch or tag contains the commit", async () => {
    renderHeader({ client: clientWithDetails(details()) });

    await screen.findByText("Contained in", { selector: "dt" });
    expect(row("Contained in")).toHaveTextContent("No branch or tag");
  });

  it("says the list may be short when the backend ran out of time", async () => {
    renderHeader({ client: clientWithDetails(details({ branches: ["main"], complete: false })) });

    await screen.findByText("Contained in", { selector: "dt" });
    expect(row("Contained in")).toHaveTextContent("main");
    expect(row("Contained in")).toHaveTextContent("Not every branch and tag was checked.");
  });

  it("shows the first refs of a long list and the rest on request", async () => {
    const tags = Array.from({ length: 12 }, (_, i) => `v${i + 1}`);
    renderHeader({ client: clientWithDetails(details({ tags })) });

    await screen.findByText("Contained in", { selector: "dt" });
    const list = within(row("Contained in"));
    expect(list.getByText("v8")).toBeInTheDocument();
    expect(list.queryByText("v9")).toBeNull();
    fireEvent.click(list.getByRole("button", { name: "Show 4 more" }));
    expect(list.getByText("v12")).toBeInTheDocument();
    expect(list.queryByRole("button", { name: /more/ })).toBeNull();
  });

  // #1277: as `git show` prints them, "Notes:" for refs/notes/commits, "Notes (<name>):" for another ref.
  it("shows the commit's notes under the message, another ref's with its name", async () => {
    renderHeader({
      client: clientWithDetails(
        details({
          notes: [
            { notesRef: "refs/notes/commits", message: "Reviewed by CI: green\n\nSecond paragraph" },
            { notesRef: "refs/notes/review", message: "LGTM" },
          ],
        }),
      ),
    });

    const notes = await screen.findByRole("region", { name: "Notes" });
    expect(within(notes).getByText(/Reviewed by CI: green/)).toBeInTheDocument();
    expect(notes.querySelector("pre")?.textContent).toBe("Reviewed by CI: green\n\nSecond paragraph");
    const review = screen.getByRole("region", { name: "Notes (review)" });
    expect(within(review).getByText("LGTM")).toBeInTheDocument();
  });

  it("shows no notes section for a commit without notes", async () => {
    renderHeader({ client: clientWithDetails(details({ branches: ["main"] })) });

    await screen.findByText("Contained in", { selector: "dt" });
    expect(screen.queryByRole("region", { name: /^Notes/ })).toBeNull();
  });

  it("shows no committer or refs rows when the details can't be read", async () => {
    const client = clientWithDetails(new Error("boom"));
    renderHeader({ client });

    await waitFor(() => expect(client.getCommitDetails).toHaveBeenCalled());
    await screen.findByText("SHA", { selector: "dt" });
    expect(screen.queryByText("Contained in", { selector: "dt" })).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("CommitHeader Follows (#1323)", () => {
  const jane = { name: "Jane Doe", email: "jane@example.com", timestamp: 1_700_000_000 };
  const TAG_COMMIT = "0123456789abcdef0123456789abcdef01234567";
  const withDescribe = (describe: CommitDetails["describe"], describeComplete = true) =>
    fakeRepoClient({
      getCommitMessage: vi.fn(async () => "Fix the thing\n"),
      getCommitSignature: vi.fn(async () => UNSIGNED),
      getCommitDetails: vi.fn(async () => ({
        author: jane,
        committer: jane,
        branches: ["main"],
        remoteBranches: [],
        tags: [],
        complete: true,
        notes: [],
        describe,
        describeComplete,
      })),
    });
  const row = (term: string) => screen.getByText(term, { selector: "dt" }).nextElementSibling as HTMLElement;

  it("shows the nearest tag before the commit and how many commits after it", async () => {
    renderHeader({
      client: withDescribe({ tag: "v1.4.0", tagCommitId: TAG_COMMIT, distance: 12, text: "v1.4.0-12-gabc1234" }),
    });

    await screen.findByText("Follows", { selector: "dt" });
    expect(row("Follows")).toHaveTextContent("v1.4.0 + 12 commits");
  });

  it("says one commit in the singular, and the tag alone when the commit is tagged", async () => {
    renderHeader({ client: withDescribe({ tag: "v2", tagCommitId: TAG_COMMIT, distance: 1, text: "v2-1-gabc1234" }) });
    await screen.findByText("Follows", { selector: "dt" });
    expect(row("Follows")).toHaveTextContent("v2 + 1 commit");
    expect(row("Follows")).not.toHaveTextContent("commits");
    cleanup();

    renderHeader({ client: withDescribe({ tag: "v3", tagCommitId: FULL_ID, distance: 0, text: "v3" }) });
    await screen.findByText("Follows", { selector: "dt" });
    expect(row("Follows")).toHaveTextContent(/^v3\b/);
    expect(row("Follows")).not.toHaveTextContent("+");
  });

  it("has no Follows row when no tag is before the commit", async () => {
    renderHeader({ client: withDescribe(null) });
    await screen.findByText("Contained in", { selector: "dt" });
    expect(screen.queryByText("Follows", { selector: "dt" })).toBeNull();
  });

  it("says so when the time ran out before every tag was checked", async () => {
    renderHeader({ client: withDescribe(null, false) });
    await screen.findByText("Follows", { selector: "dt" });
    expect(row("Follows")).toHaveTextContent("Not every tag was checked.");
  });

  it("goes to the tag's commit when it is in the loaded history", async () => {
    const onSelectRow = vi.fn();
    renderHeader({
      client: withDescribe({ tag: "v1.4.0", tagCommitId: TAG_COMMIT, distance: 12, text: "v1.4.0-12-gabc1234" }),
      knownCommitIds: new Set([TAG_COMMIT]),
      onSelectRow,
    });

    fireEvent.click(await screen.findByRole("button", { name: "Go to tag v1.4.0" }));
    expect(onSelectRow).toHaveBeenCalledWith({ commitId: TAG_COMMIT });
  });

  it("shows the tag as text when its commit isn't loaded", async () => {
    renderHeader({
      client: withDescribe({ tag: "v1.4.0", tagCommitId: TAG_COMMIT, distance: 12, text: "v1.4.0-12-gabc1234" }),
    });
    await screen.findByText("Follows", { selector: "dt" });
    expect(screen.queryByRole("button", { name: "Go to tag v1.4.0" })).toBeNull();
    expect(within(row("Follows")).getByText("v1.4.0")).toHaveAttribute("data-kind", "tag");
  });

  it("copies the describe", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    renderHeader({
      client: withDescribe({ tag: "v1.4.0", tagCommitId: TAG_COMMIT, distance: 12, text: "v1.4.0-12-gabc1234" }),
    });

    fireEvent.click(await screen.findByRole("button", { name: "Copy describe" }));

    await waitFor(() => expect(writeText).toHaveBeenCalledWith("v1.4.0-12-gabc1234"));
  });
});

describe("CommitHeader forge links and notes (#1347, #1352)", () => {
  const jane = { name: "Jane Doe", email: "jane@example.com", timestamp: 1_700_000_000 };
  const details = (overrides: Partial<CommitDetails> = {}): CommitDetails => ({
    author: jane,
    committer: jane,
    branches: ["main"],
    remoteBranches: ["origin/main"],
    tags: [],
    complete: true,
    notes: [],
    describe: null,
    describeComplete: true,
    ...overrides,
  });
  const clientFor = (answer: CommitDetails, overrides: Partial<RepoClient> = {}) =>
    fakeRepoClient({
      getCommitMessage: vi.fn(async () => "Fix the thing\n"),
      getCommitSignature: vi.fn(async () => UNSIGNED),
      getCommitDetails: vi.fn(async () => answer),
      ...overrides,
    });
  const forge = (): ForgeLinks => ({
    remotes: [],
    web: { provider: "Bitbucket", url: "https://bitbucket.org/team/app" },
    name: "Bitbucket",
    open: vi.fn(),
    copy: vi.fn(),
  });
  const sha = () => screen.getByText("SHA", { selector: "dt" }).nextElementSibling as HTMLElement;

  it("opens the commit on the forge and copies its link, next to the SHA", async () => {
    const links = forge();
    render(
      <ForgeLinksContext.Provider value={links}>
        <CommitHeader repoPath="/repo" client={clientFor(details())} commitId={FULL_ID} commit={commit} knownCommitIds={new Set()} onSelectRow={() => {}} />
      </ForgeLinksContext.Provider>,
    );
    await screen.findByText("Contained in", { selector: "dt" });
    const open = within(sha()).getByRole("button", { name: "Open on Bitbucket" });
    expect(open).not.toHaveAttribute("title");
    fireEvent.click(open);
    expect(links.open).toHaveBeenCalledWith(`https://bitbucket.org/team/app/commits/${FULL_ID}`);
    fireEvent.click(within(sha()).getByRole("button", { name: "Copy link" }));
    expect(links.copy).toHaveBeenCalledWith(`https://bitbucket.org/team/app/commits/${FULL_ID}`, "link to commit");
  });

  it("warns that a commit on no remote branch may not be on the forge yet", async () => {
    render(
      <ForgeLinksContext.Provider value={forge()}>
        <CommitHeader
          repoPath="/repo"
          client={clientFor(details({ remoteBranches: [] }))}
          commitId={FULL_ID}
          commit={commit}
          knownCommitIds={new Set()}
          onSelectRow={() => {}}
        />
      </ForgeLinksContext.Provider>,
    );
    await screen.findByText("Contained in", { selector: "dt" });
    const notPushed = "Not pushed: the link may not work yet";
    expect(within(sha()).getByRole("button", { name: "Open on Bitbucket" })).toHaveAttribute("title", notPushed);
    expect(within(sha()).getByRole("button", { name: "Copy link" })).toHaveAttribute("title", notPushed);
  });

  it("has no forge buttons without a forge remote", async () => {
    renderHeader({ client: clientFor(details()) });
    await screen.findByText("Contained in", { selector: "dt" });
    expect(within(sha()).queryByRole("button", { name: /^Open on/ })).toBeNull();
    expect(within(sha()).queryByRole("button", { name: "Copy link" })).toBeNull();
  });

  it("edits the note of the editable ref; another display ref's note is read-only, naming that ref", async () => {
    const onEditNote = vi.fn();
    renderHeader({
      onEditNote,
      client: clientFor(
        details({
          notes: [
            { notesRef: "refs/notes/review", message: "LGTM" },
            { notesRef: "refs/notes/ci", message: "green" },
          ],
        }),
        { getNote: vi.fn(async () => ({ notesRef: "refs/notes/review", message: "LGTM" })) },
      ),
    });
    const review = await screen.findByRole("region", { name: "Notes (review)" });
    fireEvent.click(await within(review).findByRole("button", { name: "Edit note" }));
    expect(onEditNote).toHaveBeenCalledWith(FULL_ID);
    const ci = screen.getByRole("region", { name: "Notes (ci)" });
    expect(within(ci).queryByRole("button", { name: "Edit note" })).toBeNull();
    expect(within(ci).getByRole("heading", { name: "Notes (ci)" })).toHaveAttribute(
      "title",
      "Read-only here: Browsitory edits the notes in refs/notes/review.",
    );
  });

  it("reads the details again after a refresh, so a changed note shows", async () => {
    const getCommitDetails = vi
      .fn()
      .mockResolvedValueOnce(details({ notes: [{ notesRef: "refs/notes/commits", message: "old" }] }))
      .mockResolvedValue(details({ notes: [{ notesRef: "refs/notes/commits", message: "new" }] }));
    const client = clientFor(details(), { getCommitDetails });
    const props = { repoPath: "/repo", client, commitId: FULL_ID, commit, knownCommitIds: new Set<string>(), onSelectRow: () => {} };
    const { rerender } = render(<CommitHeader {...props} refreshGeneration={0} />);
    expect(await screen.findByText("old")).toBeInTheDocument();

    rerender(<CommitHeader {...props} refreshGeneration={1} />);
    expect(await screen.findByText("new")).toBeInTheDocument();
    expect(getCommitDetails).toHaveBeenCalledTimes(2);
  });
});
