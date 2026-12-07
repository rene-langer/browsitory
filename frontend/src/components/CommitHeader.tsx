import { Fragment, useEffect, useState, type KeyboardEvent } from "react";
import { CircleAlert, CircleCheck, CircleHelp, CircleX, Tag, type LucideIcon } from "lucide-react";
import type {
  CommitDetails,
  CommitPerson,
  CommitSignature,
  CommitStats,
  ForgeRepository,
  GraphCommit,
  RepoClient,
  TagInfo,
} from "../ipc/RepoClient";
import type { SelectedRow } from "../state/useAppState";
import { copyText } from "../lib/clipboard";
import { describeError, type DescribedError } from "../lib/errorMessages";
import { formatAbsoluteDate, formatRelativeDate } from "../lib/formatDate";
import { useDateFormat } from "../state/useDateFormat";
import { filesChangedLabel } from "../lib/lineStats";
import { parseMessageLinks } from "../lib/messageLinks";
import { commitUrl } from "../lib/forgeLinks";
import { useForgeLinks } from "../state/forgeLinksContext";
import { shortKey, signatureLabel, type SignatureTone } from "../lib/signatureStatus";
import styles from "./CommitHeader.module.css";
import { LineStatsBadge } from "./LineStatsBadge";
import { InlineError } from "./primitives/InlineError";

/**
 * A message with its URLs and issue references as links (#612). The links are spans, not
 * anchors, so the webview never navigates and a copy is plain text; a click or Enter opens one
 * through `onOpen`.
 */
function MessageText({
  text,
  issueForge,
  onOpen,
}: {
  text: string;
  issueForge: ForgeRepository | null;
  onOpen: (url: string) => void;
}) {
  return parseMessageLinks(text, issueForge).map((segment, index) =>
    segment.kind === "text" ? (
      <Fragment key={index}>{segment.text}</Fragment>
    ) : (
      <span
        key={index}
        role="link"
        tabIndex={0}
        className={styles.messageLink}
        title={segment.url}
        onClick={() => onOpen(segment.url)}
        onKeyDown={(event: KeyboardEvent) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          onOpen(segment.url);
        }}
      >
        {segment.text}
      </span>
    ),
  );
}

/** How many refs "Contained in" shows before "Show N more". */
const REFS_SHOWN = 8;

function DateTime({ timestamp }: { timestamp: number }) {
  const dateFormat = useDateFormat();
  return (
    <>
      <time dateTime={new Date(timestamp * 1000).toISOString()}>{formatAbsoluteDate(timestamp, dateFormat)}</time>{" "}
      <span className={styles.relative}>({formatRelativeDate(timestamp)})</span>
    </>
  );
}

const samePerson = (a: CommitPerson, b: CommitPerson) => a.name === b.name && a.email === b.email;

/**
 * "Contained in" (#641): the branches, remote branches and tags whose tip is or contains the
 * commit, the first `REFS_SHOWN` and the rest on request.
 */
function ContainedIn({ details }: { details: CommitDetails }) {
  const [expanded, setExpanded] = useState(false);
  const refs = [
    ...details.branches.map((name) => ({ name, kind: "branch" })),
    ...details.remoteBranches.map((name) => ({ name, kind: "remote" })),
    ...details.tags.map((name) => ({ name, kind: "tag" })),
  ];
  const shown = expanded ? refs : refs.slice(0, REFS_SHOWN);
  const hidden = refs.length - shown.length;
  return (
    <>
      {refs.length === 0 && details.complete && <span className={styles.relative}>No branch or tag</span>}
      {shown.map((ref) => (
        <span key={`${ref.kind}:${ref.name}`} className={styles.ref} data-kind={ref.kind} title={refTitle(ref.kind)}>
          {/* The graph badge's tag icon, not a "#" that reads as an issue reference (#1024). */}
          {ref.kind === "tag" && <Tag size={10} aria-hidden="true" className={styles.refIcon} />}
          {ref.name}
        </span>
      ))}
      {hidden > 0 && (
        <button type="button" className={styles.linkButton} onClick={() => setExpanded(true)}>
          Show {hidden} more
        </button>
      )}
      {!details.complete && <span className={styles.relative}>Not every branch and tag was checked.</span>}
    </>
  );
}

/**
 * "Follows" (#1323): the nearest tag before the commit and how many commits after it, as
 * `git describe --tags` finds it. The tag goes to its commit when that is loaded; Copy describe
 * copies `git describe`'s text.
 */
function Follows({
  details,
  knownCommitIds,
  onSelectRow,
  onCopy,
}: {
  details: CommitDetails;
  knownCommitIds: ReadonlySet<string>;
  onSelectRow: (row: SelectedRow) => void;
  onCopy: (text: string) => void;
}) {
  const describe = details.describe;
  if (describe === null) {
    return <span className={styles.relative}>Not every tag was checked.</span>;
  }
  const after = describe.distance === 1 ? "1 commit" : `${describe.distance} commits`;
  return (
    <>
      {knownCommitIds.has(describe.tagCommitId) ? (
        <button
          type="button"
          className={`${styles.ref} ${styles.refButton}`}
          data-kind="tag"
          aria-label={`Go to tag ${describe.tag}`}
          onClick={() => onSelectRow({ commitId: describe.tagCommitId })}
        >
          <Tag size={10} aria-hidden="true" className={styles.refIcon} />
          {describe.tag}
        </button>
      ) : (
        <span className={styles.ref} data-kind="tag" title="Tag">
          <Tag size={10} aria-hidden="true" className={styles.refIcon} />
          {describe.tag}
        </span>
      )}
      {/* The spaces keep the copied and spoken text apart; the row's gap spaces it on screen. */}
      {describe.distance > 0 && <span> + {after}</span>}{" "}
      <button type="button" className={styles.linkButton} onClick={() => onCopy(describe.text)}>
        Copy describe
      </button>
    </>
  );
}

/**
 * An annotated tag on the commit (#1297): its tagger and date, its full message with links, and
 * its signature status (#1298), checked when the section first shows; an unsigned tag (or a
 * failed check) has no signature row.
 */
function TagSection({
  repoPath,
  client,
  tag,
  issueForge,
  onOpen,
}: {
  repoPath: string;
  client: RepoClient;
  tag: TagInfo;
  issueForge: ForgeRepository | null;
  onOpen: (url: string) => void;
}) {
  // undefined = still checking, null = unsigned or the check failed (row hidden).
  const [signature, setSignature] = useState<CommitSignature | null | undefined>(undefined);
  useEffect(() => {
    let ignore = false;
    Promise.resolve()
      .then(() => client.getTagSignature(repoPath, tag.name))
      .then((next) => {
        if (!ignore) setSignature(next.status === "unsigned" ? null : next);
      })
      .catch(() => {
        if (!ignore) setSignature(null);
      });
    return () => {
      ignore = true;
    };
  }, [client, repoPath, tag.name]);
  const heading = `Tag ${tag.name}`;
  const message = (tag.message ?? "").trimEnd();
  return (
    <section className={styles.notes} aria-label={heading}>
      <h3 className={styles.notesHeading}>{heading}</h3>
      <dl className={styles.meta}>
        {(tag.taggerName !== null || tag.timestamp !== null) && (
          <>
            <dt>Tagger</dt>
            <dd>
              {tag.taggerName}
              {tag.taggerName !== null && tag.timestamp !== null && ", "}
              {tag.timestamp !== null && <DateTime timestamp={tag.timestamp} />}
            </dd>
          </>
        )}
        {signature === undefined && (
          <>
            <dt>Signature</dt>
            <dd className={styles.relative}>Checking signature…</dd>
          </>
        )}
        {signature != null && signature.status !== "unsigned" && (
          <>
            <dt>Signature</dt>
            <dd>
              <SignatureRow signature={signature} status={signature.status} />
            </dd>
          </>
        )}
      </dl>
      {message !== "" && (
        <pre className={styles.body}>
          <MessageText text={message} issueForge={issueForge} onOpen={onOpen} />
        </pre>
      )}
    </section>
  );
}

/** A checked signature: the status pill (icon and words), the signer and the short key. */
function SignatureRow({
  signature,
  status,
}: {
  signature: CommitSignature;
  status: Exclude<CommitSignature["status"], "unsigned">;
}) {
  const label = signatureLabel(status);
  return (
    <>
      <span className={styles.signature} data-tone={label.tone} title={signature.detail ?? undefined}>
        <SignatureIcon tone={label.tone} />
        {label.text}
      </span>
      {signature.signer !== null && <span>{signature.signer}</span>}
      {signature.key !== null && (
        <code className={styles.sha} title={signature.key}>
          {shortKey(signature.key)}
        </code>
      )}
    </>
  );
}

function refTitle(kind: string): string {
  return kind === "branch" ? "Local branch" : kind === "remote" ? "Remote branch" : "Tag";
}

/**
 * Metadata block at the top of a selected commit's diff pane: subject, body, author, date, full
 * SHA (copyable), parents and children (#618). Author/date/parents come from the already-loaded
 * `GraphCommit` and the children from the loaded history; only the full message body and the
 * signature status need a `RepoClient` round trip, as do the committer and the branches and
 * tags that contain the commit (#641). URLs and, with `issueForge`, issue
 * references in the subject and body are links (#612). `lineStats` adds the commit's totals
 * (#620).
 */
export function CommitHeader({
  repoPath,
  client,
  commitId,
  commit,
  knownCommitIds,
  childIds = [],
  onSelectRow,
  issueForge = null,
  lineStats,
  tags = [],
  onEditNote,
  refreshGeneration = 0,
}: {
  repoPath: string;
  client: RepoClient;
  commitId: string;
  // Undefined when the commit is outside the loaded history window.
  commit: GraphCommit | undefined;
  // Ids present in the loaded history; a parent outside it cannot be selected.
  knownCommitIds: ReadonlySet<string>;
  // The loaded commits with this one as a parent (#618).
  childIds?: readonly string[];
  onSelectRow: (row: SelectedRow) => void;
  // The forge repository `#123` refers to (`issueForgeRepository`); `null` leaves it text.
  issueForge?: ForgeRepository | null;
  // "4 files changed, +120 −37" (#620); `undefined` while counting, `null` for a commit over the
  // backend's cap: no row then.
  lineStats?: CommitStats | null;
  // The repository's tags; each annotated one on this commit gets a Tag section (#1297).
  tags?: readonly TagInfo[];
  // Opens the note dialog (#1352): the editable note gets an Edit button.
  onEditNote?: (commitId: string) => void;
  // `useAppState`'s `refreshGeneration`: the details (notes, refs) are read again when it moves.
  refreshGeneration?: number;
}) {
  const [message, setMessage] = useState<string | null>(null);
  // undefined = still checking, null = unsigned or the check failed (row hidden).
  const [signature, setSignature] = useState<CommitSignature | null | undefined>(undefined);
  const [copied, setCopied] = useState(false);
  const [openError, setOpenError] = useState<DescribedError | null>(null);
  // null while loading or when it couldn't be read: the rows it adds are then left out.
  const [details, setDetails] = useState<CommitDetails | null>(null);

  useEffect(() => {
    let ignore = false;
    Promise.resolve()
      .then(() => client.getCommitMessage(repoPath, commitId))
      .then((next) => {
        if (!ignore) setMessage(next);
      })
      .catch(() => {
        // The subject from the graph row is still shown; the body is a nicety.
      });
    Promise.resolve()
      .then(() => {
        // Reset inside the chain (not synchronously in the effect) so a commit switch shows "checking".
        if (!ignore) setSignature(undefined);
        return client.getCommitSignature(repoPath, commitId);
      })
      .then((next) => {
        if (!ignore) setSignature(next.status === "unsigned" ? null : next);
      })
      .catch(() => {
        // Like the body: the header is complete without it.
        if (!ignore) setSignature(null);
      });
    return () => {
      ignore = true;
    };
  }, [client, repoPath, commitId]);
  // Apart, so a refresh reads a changed note or ref list again; the rows shown stay until then.
  useEffect(() => {
    let ignore = false;
    Promise.resolve()
      .then(() => client.getCommitDetails(repoPath, commitId))
      .then((next) => {
        if (!ignore) setDetails(next);
      })
      .catch(() => {
        // Like the signature: the header is complete without it.
      });
    return () => {
      ignore = true;
    };
  }, [client, repoPath, commitId, refreshGeneration]);
  // The notes ref Edit note writes (#1352), asked only when the commit has notes to mark.
  const hasNotes = (details?.notes.length ?? 0) > 0;
  const [editableRef, setEditableRef] = useState<string | null>(null);
  useEffect(() => {
    if (!hasNotes) return;
    let ignore = false;
    Promise.resolve()
      .then(() => client.getNote(repoPath, commitId))
      .then((note) => {
        if (!ignore) setEditableRef(note.notesRef);
      })
      .catch(() => {
        // Without it the notes show without an Edit button.
      });
    return () => {
      ignore = true;
    };
  }, [client, repoPath, commitId, hasNotes]);
  const forgeLinks = useForgeLinks();
  // A commit on no remote branch may not be on the forge yet (#1347), as VSCode's GitHub
  // extension warns.
  const notPushed =
    details !== null && details.complete && details.remoteBranches.length === 0
      ? "Not pushed: the link may not work yet"
      : undefined;
  // The graph's timestamp is the commit time; the details carry the author's own.
  const authorTime = details?.author.timestamp ?? commit?.timestamp;
  // A committer row only when it says something: another person (a patch applied, a
  // cherry-pick) or the same person later (a rebase, an amend).
  const committer = details?.committer ?? null;
  const otherCommitter = details !== null && !samePerson(details.author, details.committer);
  const laterCommit = details !== null && !otherCommitter && details.committer.timestamp !== details.author.timestamp;

  const subject = commit?.summary ?? message?.split("\n")[0] ?? "";
  const body = message === null ? "" : message.split("\n").slice(1).join("\n").trim();

  const label =
    signature != null && signature.status !== "unsigned" ? signatureLabel(signature.status) : null;

  const openLink = (url: string) => {
    setOpenError(null);
    Promise.resolve()
      .then(() => client.openExternalUrl(url))
      .catch((error: unknown) => {
        const described = describeError(error);
        setOpenError({ ...described, message: `Couldn't open the link: ${described.message}` });
      });
  };

  const copySha = () => {
    setOpenError(null);
    copyText(commitId)
      .then(() => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1500);
      })
      .catch((error: unknown) => {
        const described = describeError(error);
        setOpenError({ ...described, message: `Couldn't copy the SHA: ${described.message}` });
      });
  };

  const copyDescribe = (text: string) => {
    setOpenError(null);
    copyText(text).catch((error: unknown) => {
      const described = describeError(error);
      setOpenError({ ...described, message: `Couldn't copy the describe: ${described.message}` });
    });
  };

  return (
    <section className={styles.header} aria-label="Commit details">
      <h2 className={styles.subject}>
        <MessageText text={subject} issueForge={issueForge} onOpen={openLink} />
      </h2>
      {body !== "" && (
        <pre className={styles.body}>
          <MessageText text={body} issueForge={issueForge} onOpen={openLink} />
        </pre>
      )}
      {details?.notes.map((note) => {
        const heading = notesHeading(note.notesRef);
        const editable = editableRef === note.notesRef;
        return (
          <section key={note.notesRef} className={styles.notes} aria-label={heading}>
            <h3
              className={styles.notesHeading}
              title={editableRef !== null && !editable ? `Read-only here: Browsitory edits the notes in ${editableRef}.` : undefined}
            >
              {heading}
              {editable && onEditNote !== undefined && (
                <>
                  {" "}
                  <button type="button" className={styles.linkButton} aria-label="Edit note" onClick={() => onEditNote(commitId)}>
                    Edit
                  </button>
                </>
              )}
            </h3>
            <pre className={styles.body}>
              <MessageText text={note.message} issueForge={issueForge} onOpen={openLink} />
            </pre>
          </section>
        );
      })}
      {tags
        .filter((tag) => tag.annotated && tag.commitId === commitId)
        .map((tag) => (
          <TagSection key={tag.name} repoPath={repoPath} client={client} tag={tag} issueForge={issueForge} onOpen={openLink} />
        ))}
      {openError !== null && (
        <InlineError message={openError.message} hint={openError.hint} onDismiss={() => setOpenError(null)} />
      )}
      <dl className={styles.meta}>
        {commit !== undefined && (
          <>
            <dt>Author</dt>
            <dd>
              {commit.authorName} &lt;{commit.authorEmail}&gt;
            </dd>
            <dt>Date</dt>
            <dd>
              <DateTime timestamp={authorTime ?? commit.timestamp} />
            </dd>
          </>
        )}
        {otherCommitter && committer !== null && (
          <>
            <dt>Committer</dt>
            <dd>
              {committer.name} &lt;{committer.email}&gt;, <DateTime timestamp={committer.timestamp} />
            </dd>
          </>
        )}
        {laterCommit && committer !== null && (
          <>
            <dt>Committed</dt>
            <dd>
              <DateTime timestamp={committer.timestamp} />
            </dd>
          </>
        )}
        {signature === undefined && (
          <>
            <dt>Signature</dt>
            <dd className={styles.relative}>Checking signature…</dd>
          </>
        )}
        {signature != null && label !== null && (
          <>
            <dt>Signature</dt>
            <dd>
              <SignatureRow signature={signature} status={signature.status as Exclude<CommitSignature["status"], "unsigned">} />
            </dd>
          </>
        )}
        {lineStats != null && (
          <>
            <dt>Size</dt>
            <dd>
              {filesChangedLabel(lineStats.filesChanged)},{" "}
              <LineStatsBadge insertions={lineStats.insertions} deletions={lineStats.deletions} />
            </dd>
          </>
        )}
        {details !== null && (
          <>
            <dt>Contained in</dt>
            <dd className={styles.refs}>
              <ContainedIn key={commitId} details={details} />
            </dd>
          </>
        )}
        {details !== null && (details.describe !== null || !details.describeComplete) && (
          <>
            <dt>Follows</dt>
            <dd className={styles.refs}>
              <Follows details={details} knownCommitIds={knownCommitIds} onSelectRow={onSelectRow} onCopy={copyDescribe} />
            </dd>
          </>
        )}
        <dt>SHA</dt>
        <dd>
          <code className={styles.sha}>{commitId}</code>{" "}
          <button type="button" className={styles.linkButton} onClick={copySha} aria-label="Copy full SHA">
            {copied ? "Copied" : "Copy"}
          </button>
          {forgeLinks !== null && (
            <>
              {" "}
              <button
                type="button"
                className={styles.linkButton}
                title={notPushed}
                onClick={() => forgeLinks.open(commitUrl(forgeLinks.web, commitId))}
              >
                Open on {forgeLinks.name}
              </button>{" "}
              <button
                type="button"
                className={styles.linkButton}
                title={notPushed}
                onClick={() => forgeLinks.copy(commitUrl(forgeLinks.web, commitId), "link to commit")}
              >
                Copy link
              </button>
            </>
          )}
        </dd>
        {commit !== undefined && commit.parentIds.length > 0 && (
          <>
            <dt>{commit.parentIds.length === 1 ? "Parent" : "Parents"}</dt>
            <dd>
              {commit.parentIds.map((parentId) => {
                const shortId = parentId.slice(0, 7);
                return knownCommitIds.has(parentId) ? (
                  <button
                    key={parentId}
                    type="button"
                    className={styles.linkButton}
                    aria-label={`Go to parent ${shortId}`}
                    onClick={() => onSelectRow({ commitId: parentId })}
                  >
                    {shortId}
                  </button>
                ) : (
                  <code key={parentId} className={styles.sha}>
                    {shortId}
                  </code>
                );
              })}
            </dd>
          </>
        )}
        {childIds.length > 0 && (
          <>
            <dt>{childIds.length === 1 ? "Child" : "Children"}</dt>
            <dd>
              {childIds.map((childId) => {
                const shortId = childId.slice(0, 7);
                return (
                  <button
                    key={childId}
                    type="button"
                    className={styles.linkButton}
                    aria-label={`Go to child ${shortId}`}
                    onClick={() => onSelectRow({ commitId: childId })}
                  >
                    {shortId}
                  </button>
                );
              })}
            </dd>
          </>
        )}
      </dl>
    </section>
  );
}

/** As `git show` heads a note (#1277): "Notes" for `refs/notes/commits`, else "Notes (<name>)". */
function notesHeading(notesRef: string): string {
  if (notesRef === "refs/notes/commits") return "Notes";
  return `Notes (${notesRef.replace(/^refs\//, "").replace(/^notes\//, "")})`;
}

// Shape carries the tone too, so colour is never the only signal.
const SIGNATURE_ICON: Record<SignatureTone, LucideIcon> = {
  success: CircleCheck,
  warning: CircleAlert,
  danger: CircleX,
  neutral: CircleHelp,
};

function SignatureIcon({ tone }: { tone: SignatureTone }) {
  const Icon = SIGNATURE_ICON[tone];
  return <Icon size={12} aria-hidden="true" className={styles.signatureIcon} />;
}
