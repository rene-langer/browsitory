import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type {
  OperationLogEntry,
  OperationLogPage,
  OperationOutcome,
  ProgramRun,
  RepoClient,
  Rerun,
  TransferErrorKind,
} from "../ipc/RepoClient";
import { copyText } from "../lib/clipboard";
import { hintForKind } from "../lib/errorMessages";
import { type DateStyle, formatAbsoluteDate, formatTime } from "../lib/formatDate";
import { formatNumber } from "../lib/formatNumber";
import { useDateFormat } from "../state/useDateFormat";
import { CopyDetailsButton } from "./primitives/InlineError";
import { Overlay } from "./primitives/Overlay";
import { Panel } from "./primitives/Panel";
import styles from "./OperationLogDialog.module.css";

/**
 * Runs a logged operation again (#890), and says why it can't (`null`: it can), for instance when
 * its remote is gone.
 */
export interface RunAgain {
  run: (rerun: Rerun) => void;
  blockedReason: (rerun: Rerun) => string | null;
}

/** How many entries one page asks for. */
export const OPERATION_LOG_PAGE = 100;

/** The name the backend gives a fetch the "Fetch automatically" setting started. */
const AUTOMATIC_FETCH = "Fetch all (automatic)";

const OUTCOME_ICON: Record<OperationOutcome, string> = {
  Running: "…",
  Succeeded: "✓",
  Stopped: "‖",
  Failed: "✕",
  Cancelled: "⊘",
};

const TRANSFER_ERROR: Record<TransferErrorKind, string> = {
  NonFastForward: "The remote has commits this branch doesn't",
  RejectedRemoteRef: "The remote rejected the reference",
  StaleLease: "The remote branch changed since the last fetch",
  MissingCredential: "No saved credential",
  CredentialStoreFailure: "The credential store failed",
  SshAgentFailure: "The SSH agent failed",
  TransferFailed: "The transfer failed",
  Cancelled: "Cancelled",
  HookFailed: "The pre-push hook failed",
  LockHeld: "Another Git program held a lock file",
  ProxyUnsupported: "An http:// remote can't go through the proxy",
  SshHostKey: "The SSH host key isn't trusted",
  SshKeyPassphrase: "The SSH key needs its passphrase",
};

/** A cancel is the user's own doing, not a failure. */
function isFailure(entry: OperationLogEntry): boolean {
  return entry.outcome === "Failed";
}

// The word between an operation and its remote (#1022): "Fetch from broken" reads as what it
// is, "Fetch broken" as a verdict.
const TARGET_PREPOSITION: Record<string, string> = {
  Fetch: "from",
  Push: "to",
  "Push tags": "to",
};

function title(entry: OperationLogEntry): string {
  if (entry.target === null) return entry.name;
  const preposition = TARGET_PREPOSITION[entry.name];
  return preposition === undefined ? `${entry.name} ${entry.target}` : `${entry.name} ${preposition} ${entry.target}`;
}

/**
 * Why it failed, in the app's words (#1022): the transfer's own failure, else the next step the
 * error's kind has. `null` when only git's text says why.
 */
function cause(entry: OperationLogEntry): string | null {
  if (entry.transferError !== null && entry.transferError !== "TransferFailed") return TRANSFER_ERROR[entry.transferError];
  return entry.errorKind === null ? null : hintForKind(entry.errorKind);
}

/** What Copy details copies: the title, the cause and git's full text, then the facts. */
function details(entry: OperationLogEntry, dateFormat: DateStyle): string {
  const lines = [title(entry)];
  const why = cause(entry);
  if (why !== null) lines.push(why);
  if (entry.message !== null) lines.push(entry.message);
  lines.push(
    `Result: ${entry.outcome}`,
    `Started: ${formatStarted(entry.startedAt, dateFormat)}`,
    `Duration: ${formatDuration(entry.durationMs, dateFormat)}`,
  );
  if (entry.transferError !== null) lines.push(`Transfer: ${TRANSFER_ERROR[entry.transferError]}`);
  for (const param of entry.params) lines.push(`${param.name}: ${param.value}`);
  for (const failure of entry.remoteFailures) {
    lines.push(`${failure.remoteName}: ${failure.message || TRANSFER_ERROR[failure.error]}`);
  }
  return lines.join("\n");
}

// `startedAt` is in milliseconds; seconds show, as operations often start within one minute.
function formatStartTime(startedAt: number, dateFormat: DateStyle): string {
  return formatTime(startedAt / 1000, dateFormat, undefined, { seconds: true });
}

function formatStarted(startedAt: number, dateFormat: DateStyle): string {
  return formatAbsoluteDate(startedAt / 1000, dateFormat, undefined, { seconds: true });
}

function formatDuration(ms: number | null, dateFormat: DateStyle): string {
  if (ms === null) return "running";
  if (ms < 1000) return `${formatNumber(ms, dateFormat)} ms`;
  const tenths = { minimumFractionDigits: 1, maximumFractionDigits: 1 };
  return `${formatNumber(ms / 1000, dateFormat, tenths)} s`;
}

/** The last part of a program's path: "pre-push" for `/repo/.git/hooks/pre-push`. */
function programName(program: string): string {
  return program.split(/[\\/]/).pop() || program;
}

/** Newer entries first; an entry already listed is replaced by its newer copy. */
function merge(current: OperationLogEntry[], fresh: OperationLogEntry[]): OperationLogEntry[] {
  const byId = new Map(current.map((entry) => [entry.id, entry]));
  for (const entry of fresh) byId.set(entry.id, entry);
  return [...byId.values()].sort((a, b) => b.id - a.id);
}

/**
 * The operation log (#889): what the app ran in this repository, newest first, kept by the
 * backend in memory for this session (#887). Opened from the palette, the Help menu and the error
 * banner's "Show details" (`focus: "latestFailed"` selects the newest failed operation). It
 * follows the log live while open.
 */
export function OperationLogDialog({
  client,
  repoPath,
  focus,
  runAgain,
  onClose,
}: {
  client: RepoClient;
  repoPath: string;
  focus: "latest" | "latestFailed";
  /** Run again (#890): offered on a failed operation that can be run again. */
  runAgain?: RunAgain;
  onClose: () => void;
}) {
  const [entries, setEntries] = useState<OperationLogEntry[] | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [failedOnly, setFailedOnly] = useState(false);
  const [hideAutomatic, setHideAutomatic] = useState(false);
  const dateFormat = useDateFormat();
  // The repository key the backend names this log by; change events carry the same key.
  const repoKey = useRef<string | null>(null);
  const focused = useRef(false);

  const showNewest = useCallback(
    (page: OperationLogPage) => {
      repoKey.current = page.repo;
      setEntries((current) => merge(current ?? [], page.entries));
      // A live refresh only adds newer entries; whether older ones follow stays as it was.
      if (!focused.current) {
        focused.current = true;
        setHasMore(page.hasMore);
        const first =
          focus === "latestFailed" ? (page.entries.find(isFailure) ?? page.entries[0]) : page.entries[0];
        setSelectedId(first?.id ?? null);
      }
    },
    [focus],
  );

  useEffect(() => {
    const loadNewest = () =>
      client.listOperations(repoPath, null, OPERATION_LOG_PAGE).then(showNewest, (err: unknown) => {
        setError(`Couldn't read the operation log: ${String(err)}`);
      });
    void loadNewest();
    return client.subscribeOperationLog((change) => {
      if (repoKey.current !== null && change.repo === repoKey.current) void loadNewest();
    });
  }, [client, repoPath, showNewest]);

  const loadOlder = async () => {
    const oldest = entries?.[entries.length - 1];
    if (oldest === undefined) return;
    try {
      const page = await client.listOperations(repoPath, oldest.id, OPERATION_LOG_PAGE);
      setEntries((current) => merge(current ?? [], page.entries));
      setHasMore(page.hasMore);
    } catch (err) {
      setError(`Couldn't read the operation log: ${String(err)}`);
    }
  };

  const shown = useMemo(
    () =>
      (entries ?? []).filter(
        (entry) => (!failedOnly || isFailure(entry)) && (!hideAutomatic || entry.name !== AUTOMATIC_FETCH),
      ),
    [entries, failedOnly, hideAutomatic],
  );
  const selected = shown.find((entry) => entry.id === selectedId) ?? null;

  return (
    <Overlay onClose={onClose} ariaLabel="Operation log">
      <Panel
        title="Operation log"
        footer={
          <button type="button" onClick={onClose}>
            Close
          </button>
        }
        bodyClassName={styles.body}
      >
        <div className={styles.filters}>
          <label>
            <input type="checkbox" checked={failedOnly} onChange={(event) => setFailedOnly(event.target.checked)} />{" "}
            Failed only
          </label>
          <label>
            <input
              type="checkbox"
              checked={hideAutomatic}
              onChange={(event) => setHideAutomatic(event.target.checked)}
            />{" "}
            Hide automatic fetches
          </label>
        </div>
        {error !== null && (
          <p role="alert" className={styles.error}>
            {error}
          </p>
        )}
        {entries === null ? (
          error === null && <p className={styles.muted}>Loading…</p>
        ) : entries.length === 0 ? (
          <p className={styles.muted}>No operations yet.</p>
        ) : (
          <div className={styles.columns}>
            <div className={styles.listColumn}>
              {shown.length === 0 ? (
                <p className={styles.muted}>No operations match the filters.</p>
              ) : (
                <ul className={styles.list} aria-label="Operations">
                  {shown.map((entry) => (
                    <li key={entry.id}>
                      <button
                        type="button"
                        className={`${styles.row} ${isFailure(entry) ? styles.failed : ""}`}
                        aria-current={entry.id === selectedId ? "true" : undefined}
                        aria-label={`${title(entry)}, ${entry.outcome}, ${formatStartTime(entry.startedAt, dateFormat)}, ${formatDuration(entry.durationMs, dateFormat)}`}
                        onClick={() => setSelectedId(entry.id)}
                      >
                        <span className={styles.icon} aria-hidden="true">
                          {OUTCOME_ICON[entry.outcome]}
                        </span>
                        <span className={styles.rowTitle}>{title(entry)}</span>
                        <span className={styles.rowMeta}>
                          {formatStartTime(entry.startedAt, dateFormat)} · {formatDuration(entry.durationMs, dateFormat)}
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              )}
              {hasMore && (
                <button type="button" onClick={() => void loadOlder()}>
                  Load older operations
                </button>
              )}
            </div>
            {selected !== null && <OperationDetails entry={selected} runAgain={runAgain} />}
          </div>
        )}
      </Panel>
    </Overlay>
  );
}

function OperationDetails({ entry, runAgain }: { entry: OperationLogEntry; runAgain: RunAgain | undefined }) {
  const dateFormat = useDateFormat();
  // Only fetches, pulls and pushes carry a `rerun` (owner decision on #890), and only a failure
  // is offered again.
  const rerun = entry.outcome === "Failed" ? entry.rerun : null;
  const blocked = rerun !== null && runAgain !== undefined ? runAgain.blockedReason(rerun) : null;
  const why = cause(entry);
  // Cause first (#1022): in the app's words, then git's own text, then the facts, then Run again.
  return (
    <section className={styles.details} aria-label="Operation details">
      <h3 className={styles.detailsTitle}>{title(entry)}</h3>
      {why !== null && <p className={styles.cause}>{why}</p>}
      {entry.message !== null && <p className={styles.message}>{entry.message}</p>}
      <dl className={styles.facts}>
        <dt>Result</dt>
        <dd>{entry.outcome}</dd>
        <dt>Started</dt>
        <dd>{formatStarted(entry.startedAt, dateFormat)}</dd>
        <dt>Duration</dt>
        <dd>{formatDuration(entry.durationMs, dateFormat)}</dd>
        {entry.transferError !== null && (
          <>
            <dt>Transfer</dt>
            <dd>{TRANSFER_ERROR[entry.transferError]}</dd>
          </>
        )}
        {entry.params.map((param) => (
          <ParamRow key={param.name} name={param.name} value={param.value} />
        ))}
      </dl>
      {entry.remoteFailures.length > 0 && (
        <>
          <h4 className={styles.subTitle}>Remotes that failed</h4>
          <ul className={styles.failures}>
            {entry.remoteFailures.map((failure) => (
              <li key={failure.remoteName}>
                {failure.remoteName}: {failure.message || TRANSFER_ERROR[failure.error]}
              </li>
            ))}
          </ul>
        </>
      )}
      {entry.runs.map((run, index) => (
        <RunOutput key={index} run={run} />
      ))}
      <div className={styles.runAgain}>
        {rerun !== null && runAgain !== undefined && (
          <>
            <button type="button" disabled={blocked !== null} onClick={() => runAgain.run(rerun)}>
              Run again
            </button>
            {blocked !== null && <span className={styles.muted}>{blocked}</span>}
          </>
        )}
        <CopyDetailsButton key={entry.id} text={details(entry, dateFormat)} className="" />
      </div>
    </section>
  );
}

function ParamRow({ name, value }: { name: string; value: string }) {
  return (
    <>
      <dt>{name}</dt>
      <dd>{value}</dd>
    </>
  );
}

function RunOutput({ run }: { run: ProgramRun }) {
  const name = programName(run.program);
  const [copyError, setCopyError] = useState<string | null>(null);
  return (
    <div className={styles.run}>
      <div className={styles.runHeader}>
        <code className={styles.command}>{[run.program, ...run.args].join(" ")}</code>
        <span className={styles.runStatus}>{run.status}</span>
        <button
          type="button"
          aria-label={`Copy output of ${name}`}
          onClick={() =>
            void copyText(run.output).then(
              () => setCopyError(null),
              (err: unknown) => setCopyError(String(err)),
            )
          }
        >
          Copy
        </button>
      </div>
      <pre className={styles.output} aria-label={`Output of ${name}`} tabIndex={0}>
        {run.output === "" ? "(no output)" : run.output}
      </pre>
      {copyError !== null && <p role="alert">{copyError}</p>}
    </div>
  );
}
