//! Commit search: a small query language parsed once (`parse_query`) into a boolean expression
//! over per-commit terms, and a paged, cancellable revwalk over it (`search_commits`).

use git2::{DiffLineType, DiffOptions, ErrorCode, Oid, Repository};
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use thiserror::Error;

use crate::graph::{walk_fingerprint, GraphCommit, GraphSelection, WalkCache};
use crate::history::HistoryError;
use crate::line_history::{line_history_ids, LineRange};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchTerm {
    /// Message contains it, or SHA prefix when 4–40 hex chars.
    Text(String),
    /// Author name or email contains it.
    Author(String),
    /// Committer name or email contains it.
    Committer(String),
    /// Full message contains it.
    Message(String),
    /// SHA prefix, lowercase hex, 1–40 chars.
    Commit(String),
    /// libgit2 pathspec pattern.
    Path(String),
    /// The commit changed the file at exactly this path (#1257): no pattern, never a folder.
    File(String),
    /// The commit's tree holds a file the libgit2 pathspec pattern matches (#1257).
    Tree(String),
    /// An added or removed line contains it.
    Contents(String),
    /// Days since 1970-01-01, inclusive.
    After(i64),
    /// Days since 1970-01-01, inclusive.
    Before(i64),
    /// Where the walk starts, not a test of each commit; only ever a top-level AND term.
    Branch(String),
    /// The commit changed these lines of the file, followed back through earlier changes like
    /// line history (#447). The lines are the file's at the `branch:` term's tip, else HEAD.
    Lines { path: String, lines: LineRange },
    /// `merges:only` / `merges:none` (#450): the commit has more than one parent, or not.
    Merges(MergeFilter),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeFilter {
    /// `merges:only`: commits with two or more parents.
    OnlyMerges,
    /// `merges:none`: commits with at most one parent.
    NoMerges,
}

/// A parsed query (#450): terms joined by AND (adjacent terms, or `and`), OR and NOT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchExpr {
    Term(SearchTerm),
    Not(Box<SearchExpr>),
    /// Every part matches. At least two parts, none of them an `And` itself.
    And(Vec<SearchExpr>),
    /// Any part matches. At least two parts, none of them an `Or` itself.
    Or(Vec<SearchExpr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub expr: SearchExpr,
}

impl SearchQuery {
    /// The parts every match must satisfy: the top-level `And`'s parts, or the whole query.
    pub fn top_level(&self) -> &[SearchExpr] {
        match &self.expr {
            SearchExpr::And(parts) => parts,
            expr => std::slice::from_ref(expr),
        }
    }

    /// The `branch:` term's name, if any. `parse_query` only accepts one at the top level.
    pub fn branch(&self) -> Option<&str> {
        self.top_level().iter().find_map(|part| match part {
            SearchExpr::Term(SearchTerm::Branch(name)) => Some(name.as_str()),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageLimits {
    pub matches: usize,
    pub scan: usize,
    /// Wall-clock budget for scanning one page, counted from when the walk stands at the
    /// cursor: the set-up before (sorting the history) is not charged to it (#834). Checked after each scanned commit, so a page always scans at least one
    /// commit (a zero budget still makes progress). Keeps a page with expensive
    /// `path:`/`contents:` diffs from holding the single repo worker for long.
    pub time: Duration,
}

impl PageLimits {
    pub const DEFAULT: PageLimits = PageLimits {
        matches: 100,
        scan: 20_000,
        time: Duration::from_millis(250),
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPage {
    pub commits: Vec<GraphCommit>,
    pub next_cursor: Option<String>,
    pub scanned: usize,
}

#[derive(Debug, Error)]
pub enum SearchError {
    /// The query doesn't parse, or names something that isn't there. The worker answers it as
    /// `ErrorKind::InvalidSearchQuery`, decided from this variant (#527), and the search field
    /// shows its text (#450).
    #[error("Invalid search: {message}")]
    InvalidQuery { message: String },
    #[error("The history changed since this search started. Search again.")]
    StaleCursor,
    #[error("Search cancelled.")]
    Cancelled,
    #[error("failed to search commits: {0}")]
    Git(#[from] git2::Error),
}

fn invalid(message: impl Into<String>) -> SearchError {
    SearchError::InvalidQuery {
        message: message.into(),
    }
}

/// The keys a `key:value` term can use (#450). The frontend's search help is checked against
/// them through `frontend/src/ipc/generated/wire-constants.ts` (#497).
pub const KEYS: [&str; 13] = [
    "author",
    "committer",
    "message",
    "commit",
    "path",
    "file",
    "tree",
    "contents",
    "after",
    "before",
    "branch",
    "line",
    "merges",
];

const OR_NEEDS_TERMS: &str = "\"or\" needs a term on both sides.";
const AND_NEEDS_TERMS: &str = "\"and\" needs a term on both sides.";
const NOT_NEEDS_TERM: &str = "\"not\" or \"-\" needs a term right after it, like -wip.";
const MISSING_CLOSE: &str = "Missing closing parenthesis.";
const UNMATCHED_CLOSE: &str = "Unmatched \")\". Put it in quotes to search for it literally.";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    And,
    Or,
    Not,
    Term(SearchTerm),
}

/// Parses a search query (#450).
///
/// Tokens are separated by whitespace. `(` and `)` group; a bare `and`, `or` or `not` (any case)
/// is an operator; a `-` at the start of a token negates what follows it. Every other token is
/// a term: `key:value` (key is `[A-Za-z]+`, case-insensitive) or a bare value; a value is either
/// `"quoted"` (with `\"` and `\\` escapes) or runs to the next whitespace or to a `)` that
/// closes a group (a `(` inside a value keeps its `)`, so `fix(ui)` stays one word).
///
/// Precedence, loosest first: `or`, then AND (adjacent terms or `and`), then `not`/`-`.
/// `branch:` sets where the walk starts, so it may only appear once, ANDed at the top level.
pub fn parse_query(input: &str) -> Result<SearchQuery, SearchError> {
    let tokens = tokenize(input)?;
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
    };
    let expr = parser.or()?;
    if parser.pos < tokens.len() {
        // `or()` only stops early at a `)` without its `(`.
        return Err(invalid(UNMATCHED_CLOSE));
    }
    let query = SearchQuery { expr };

    let branches = count_branch_terms(&query.expr);
    if branches > 1 {
        return Err(invalid("Use at most one branch: term."));
    }
    if branches == 1 && query.branch().is_none() {
        return Err(invalid(
            "branch: picks where the search starts, so it can't be negated or used with or.",
        ));
    }
    Ok(query)
}

fn count_branch_terms(expr: &SearchExpr) -> usize {
    match expr {
        SearchExpr::Term(SearchTerm::Branch(_)) => 1,
        SearchExpr::Term(_) => 0,
        SearchExpr::Not(inner) => count_branch_terms(inner),
        SearchExpr::And(parts) | SearchExpr::Or(parts) => {
            parts.iter().map(count_branch_terms).sum()
        }
    }
}

/// `and`/`or`/`not` (any case) at `i`, when it is a whole token: followed by the end,
/// whitespace or a parenthesis.
fn operator_at(chars: &[char], i: usize) -> Option<(Token, usize)> {
    for (word, token) in [("and", Token::And), ("or", Token::Or), ("not", Token::Not)] {
        let len = word.len();
        if i + len > chars.len() {
            continue;
        }
        let candidate: String = chars[i..i + len].iter().collect();
        let ends = chars
            .get(i + len)
            .is_none_or(|c| c.is_whitespace() || matches!(c, '(' | ')'));
        if ends && candidate.eq_ignore_ascii_case(word) {
            return Some((token, len));
        }
    }
    None
}

fn tokenize(input: &str) -> Result<Vec<Token>, SearchError> {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut tokens = Vec::new();
    // Every pass takes at least one char, so the input's length bounds the passes: an index
    // that stopped advancing (a bug) ends the loop rather than hanging or filling memory.
    for _ in 0..chars.len() {
        if i >= chars.len() {
            break;
        }
        match chars[i] {
            c if c.is_whitespace() => {
                i += 1;
                continue;
            }
            '(' => {
                tokens.push(Token::Open);
                i += 1;
                continue;
            }
            ')' => {
                tokens.push(Token::Close);
                i += 1;
                continue;
            }
            '-' => {
                if chars
                    .get(i + 1)
                    .is_none_or(|c| c.is_whitespace() || *c == ')')
                {
                    return Err(invalid(NOT_NEEDS_TERM));
                }
                tokens.push(Token::Not);
                i += 1;
                continue;
            }
            _ => {}
        }
        if let Some((token, len)) = operator_at(&chars, i) {
            tokens.push(token);
            i += len;
            continue;
        }

        let (key, start) = key_at(&chars, i)?;
        let (value, next) = if chars[start] == '"' {
            quoted_value(&chars, start)?
        } else {
            bare_value(&chars, start)
        };
        i = next;
        tokens.push(Token::Term(term(key.as_deref(), value)?));
    }
    Ok(tokens)
}

/// The `key:` of the term at `i`, if it has one: a run of ASCII letters immediately followed
/// by `:`, checked to be one of [`KEYS`] and to have a value. Returns the key (lower case) and
/// where the term's value starts (`i` itself without a key).
fn key_at(chars: &[char], i: usize) -> Result<(Option<String>, usize), SearchError> {
    let end = i + chars[i..]
        .iter()
        .take_while(|c| c.is_ascii_alphabetic())
        .count();
    if !(end > i && end < chars.len() && chars[end] == ':') {
        return Ok((None, i));
    }
    let key: String = chars[i..end].iter().collect::<String>().to_lowercase();
    if !KEYS.contains(&key.as_str()) {
        let raw: String = chars[i..end].iter().collect();
        return Err(invalid(format!(
            "Unknown search key \"{raw}:\". Put the text in quotes to search for it literally."
        )));
    }
    let start = end + 1;
    if start >= chars.len() || chars[start].is_whitespace() || chars[start] == ')' {
        return Err(invalid(format!("{key}: needs a value.")));
    }
    if chars[start] == '(' {
        return Err(invalid(format!(
            "{key}: takes one value. For several, repeat it: ({key}:a or {key}:b)."
        )));
    }
    Ok((Some(key), start))
}

/// The `"quoted"` value starting at `i` (at its opening quote), with `\"` and `\\` escapes,
/// and the index after its closing quote.
fn quoted_value(chars: &[char], i: usize) -> Result<(String, usize), SearchError> {
    // An iterator, not index arithmetic: it always advances, so the loop that grows `value`
    // always ends.
    let mut rest = chars[i + 1..].iter();
    let mut value = String::new();
    let mut closed = false;
    while let Some(&c) = rest.next() {
        match c {
            '"' => {
                closed = true;
                break;
            }
            '\\' if matches!(rest.as_slice().first(), Some('"' | '\\')) => {
                value.extend(rest.next());
            }
            c => value.push(c),
        }
    }
    let next = chars.len() - rest.as_slice().len();
    if !closed {
        return Err(invalid("Missing closing quote."));
    }
    if value.is_empty() {
        return Err(invalid("Empty quotes don't match anything."));
    }
    Ok((value, next))
}

/// The unquoted value starting at `i`, up to the next whitespace or a `)` that closes a group,
/// and the index after it.
fn bare_value(chars: &[char], i: usize) -> (String, usize) {
    // Parentheses opened inside the value; a `)` beyond them closes a group instead.
    let mut depth = 0usize;
    let len = chars[i..]
        .iter()
        .take_while(|&&c| match c {
            c if c.is_whitespace() => false,
            '(' => {
                depth += 1;
                true
            }
            ')' if depth == 0 => false,
            ')' => {
                depth -= 1;
                true
            }
            _ => true,
        })
        .count();
    (chars[i..i + len].iter().collect(), i + len)
}

fn term(key: Option<&str>, value: String) -> Result<SearchTerm, SearchError> {
    Ok(match key {
        None => SearchTerm::Text(value),
        Some("author") => SearchTerm::Author(value),
        Some("committer") => SearchTerm::Committer(value),
        Some("message") => SearchTerm::Message(value),
        Some("commit") => {
            if value.is_empty() || value.len() > 40 || !value.chars().all(|c| c.is_ascii_hexdigit())
            {
                return Err(invalid("commit: expects a hexadecimal SHA prefix."));
            }
            SearchTerm::Commit(value.to_lowercase())
        }
        Some("path") => SearchTerm::Path(value),
        Some("file") => SearchTerm::File(
            plain_path(&value)
                .ok_or_else(|| {
                    invalid(
                        "file: expects a file's path from the repository root, like src/main.rs.",
                    )
                })?
                .to_string(),
        ),
        Some("tree") => SearchTerm::Tree(value),
        Some("contents") => SearchTerm::Contents(value),
        Some("after") => SearchTerm::After(
            parse_day(&value).ok_or_else(|| invalid("after: expects a date like 2026-01-31."))?,
        ),
        Some("before") => SearchTerm::Before(
            parse_day(&value).ok_or_else(|| invalid("before: expects a date like 2026-01-31."))?,
        ),
        Some("branch") => SearchTerm::Branch(value),
        Some("line") => parse_line_term(&value)?,
        Some("merges") => SearchTerm::Merges(match value.to_lowercase().as_str() {
            "only" => MergeFilter::OnlyMerges,
            "none" => MergeFilter::NoMerges,
            _ => return Err(invalid("merges: expects only or none.")),
        }),
        Some(other) => unreachable!("unhandled search key {other}"),
    })
}

/// Recursive descent over the tokens: `or := and ("or" and)*`,
/// `and := unary (["and"] unary)*`, `unary := ("not" | "-") unary | "(" or ")" | term`.
struct Parser<'t> {
    tokens: &'t [Token],
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn previous(&self) -> Option<&Token> {
        self.pos.checked_sub(1).and_then(|p| self.tokens.get(p))
    }

    fn or(&mut self) -> Result<SearchExpr, SearchError> {
        let mut parts = vec![self.and()?];
        // Every pass takes at least one token; see `tokenize` for why the passes are bounded.
        for _ in 0..self.tokens.len() {
            if self.peek() != Some(&Token::Or) {
                break;
            }
            self.pos += 1;
            parts.push(self.and()?);
        }
        Ok(join(parts, false))
    }

    fn and(&mut self) -> Result<SearchExpr, SearchError> {
        let mut parts = Vec::new();
        // Every pass but the last takes at least one token; see `tokenize` for why the passes
        // are bounded.
        for _ in 0..=self.tokens.len() {
            match self.peek() {
                None | Some(Token::Close) | Some(Token::Or) => break,
                Some(Token::And) => {
                    self.pos += 1;
                    if parts.is_empty()
                        || matches!(
                            self.peek(),
                            None | Some(Token::Close | Token::Or | Token::And)
                        )
                    {
                        return Err(invalid(AND_NEEDS_TERMS));
                    }
                }
                Some(_) => parts.push(self.unary()?),
            }
        }
        if parts.is_empty() {
            return Err(invalid(match (self.previous(), self.peek()) {
                (_, Some(Token::Or)) | (Some(Token::Or), _) => OR_NEEDS_TERMS,
                (None, None) => "Type something to search for.",
                (Some(Token::Open), Some(Token::Close)) => {
                    "Empty parentheses don't match anything."
                }
                (Some(Token::Open), None) => MISSING_CLOSE,
                _ => UNMATCHED_CLOSE,
            }));
        }
        Ok(join(parts, true))
    }

    fn unary(&mut self) -> Result<SearchExpr, SearchError> {
        let token = self.peek().cloned();
        self.pos += 1;
        match token {
            Some(Token::Not) => {
                if matches!(
                    self.peek(),
                    None | Some(Token::Close | Token::Or | Token::And)
                ) {
                    return Err(invalid(NOT_NEEDS_TERM));
                }
                Ok(SearchExpr::Not(Box::new(self.unary()?)))
            }
            Some(Token::Open) => {
                let inner = self.or()?;
                if self.peek() != Some(&Token::Close) {
                    return Err(invalid(MISSING_CLOSE));
                }
                self.pos += 1;
                Ok(inner)
            }
            Some(Token::Term(term)) => Ok(SearchExpr::Term(term)),
            // `and()` only calls this on a token that starts a term.
            other => unreachable!("unary() at {other:?}"),
        }
    }
}

/// One part as itself; several as an `And` (`all`) or `Or`, flattening nested ones of the same
/// kind so `a (b c)` is `And[a, b, c]`.
fn join(parts: Vec<SearchExpr>, all: bool) -> SearchExpr {
    if parts.len() == 1 {
        return parts.into_iter().next().expect("one part");
    }
    let mut flat = Vec::with_capacity(parts.len());
    for part in parts {
        match part {
            SearchExpr::And(inner) if all => flat.extend(inner),
            SearchExpr::Or(inner) if !all => flat.extend(inner),
            other => flat.push(other),
        }
    }
    if all {
        SearchExpr::And(flat)
    } else {
        SearchExpr::Or(flat)
    }
}

/// `<path>:<from>-<to>` or `<path>:<line>` → a `Lines` term. The path is everything before the
/// last `:`, so it may hold colons itself.
fn parse_line_term(value: &str) -> Result<SearchTerm, SearchError> {
    const EXPECTS: &str = "line: expects a file and lines, like line:src/main.rs:10-20.";
    let (path, range) = value.rsplit_once(':').ok_or_else(|| invalid(EXPECTS))?;
    let number = |text: &str| -> Result<usize, SearchError> {
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid(EXPECTS));
        }
        text.parse().map_err(|_| invalid(EXPECTS))
    };
    let (start, end) = match range.split_once('-') {
        Some((start, end)) => (number(start)?, number(end)?),
        None => {
            let line = number(range)?;
            (line, line)
        }
    };
    if path.is_empty() {
        return Err(invalid(EXPECTS));
    }
    if start == 0 || end < start {
        return Err(invalid(
            "line: needs lines counted from 1, the first no higher than the last.",
        ));
    }
    Ok(SearchTerm::Lines {
        path: path.to_string(),
        lines: LineRange { start, end },
    })
}

/// `YYYY-MM-DD` → days since 1970-01-01, or `None` when malformed or not a real calendar day.
fn parse_day(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let digits = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = &value[range];
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let year = digits(0..4)?;
    let month = digits(5..7)?;
    let day = digits(8..10)?;
    if !(1..=12).contains(&month) {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(1..=days_in_month).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
pub(crate) fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// One page of commits matching `query`, walking `TOPOLOGICAL | TIME` from the query's
/// `branch:` term, or else from the graph's `selection` (local and remote branches alike, see
/// [`GraphSelection`]; missing names are skipped). Without a `branch:` term, a selection of
/// exactly one branch walks first parents only, like `graph_log` for the same selection, so
/// search and graph list the same commits (#380, #385). "Collapse merges"
/// (`selection.first_parent`) does not narrow the search: it still finds the commits a collapsed
/// merge holds (#617).
///
/// A page ends after `limits.matches` matches, `limits.scan` commits scanned in this call, or
/// once `limits.time` has elapsed since the walk reached the cursor (checked after each commit,
/// so at least one is scanned); in every case `next_cursor` resumes right after the last
/// scanned commit while any remain.
/// `cursor` resumes a previous page; it is rejected as `StaleCursor` when the walk's start
/// points moved since it was issued. `cancel` is polled once before the walk, every
/// [`crate::graph::CANCEL_INTERVAL`] commits while the walk is sorted (not when a
/// [`WalkCache`] already holds it), and before each scanned commit; when it returns `true`
/// the search stops with `Cancelled`.
pub fn search_commits(
    repo: &Repository,
    query: &SearchQuery,
    selection: &GraphSelection,
    cursor: Option<&str>,
    limits: PageLimits,
    cancel: &dyn Fn() -> bool,
) -> Result<SearchPage, SearchError> {
    search_commits_cached(
        repo,
        &mut WalkCache::default(),
        query,
        selection,
        cursor,
        limits,
        cancel,
    )
}

/// [`search_commits`], with the walk order and the badges kept in `cache` (#835): a later page
/// of the same walk starts at its cursor without walking again.
pub fn search_commits_cached(
    repo: &Repository,
    cache: &mut WalkCache,
    query: &SearchQuery,
    selection: &GraphSelection,
    cursor: Option<&str>,
    limits: PageLimits,
    cancel: &dyn Fn() -> bool,
) -> Result<SearchPage, SearchError> {
    let Some(walk) = prepare_walk(repo, cache, query, selection, cursor, cancel)? else {
        return Ok(SearchPage {
            commits: vec![],
            next_cursor: None,
            scanned: 0,
        });
    };
    let decorations = cache.decorations(repo)?;
    let mut commits = Vec::new();
    let (scanned, next_cursor) =
        walk.scan(repo, &decorations.mailmap, limits, cancel, &mut |commit| {
            commits.push(decorations.graph_commit(commit));
        })?;
    Ok(SearchPage {
        commits,
        next_cursor,
        scanned,
    })
}

/// One chunk of a match count (#776): how many commits a stretch of the search's walk matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchCount {
    pub matches: usize,
    /// Resumes the count right after the last scanned commit; `None` once the walk is done.
    pub next_cursor: Option<String>,
    /// Commits scanned from the start of the walk, as [`SearchPage::scanned`].
    pub scanned: usize,
}

/// Counts the commits `query` matches, as [`search_commits`] would list them, without building
/// them: one chunk, ending as a page does (`limits`), its cursor as a page's. The total is the
/// sum of the chunks' `matches` once `next_cursor` is `None`. `cancel` as for
/// [`search_commits`].
pub fn count_search_matches(
    repo: &Repository,
    query: &SearchQuery,
    selection: &GraphSelection,
    cursor: Option<&str>,
    limits: PageLimits,
    cancel: &dyn Fn() -> bool,
) -> Result<SearchCount, SearchError> {
    count_search_matches_cached(
        repo,
        &mut WalkCache::default(),
        query,
        selection,
        cursor,
        limits,
        cancel,
    )
}

/// [`count_search_matches`] with the walk order kept in `cache`, as
/// [`search_commits_cached`].
pub fn count_search_matches_cached(
    repo: &Repository,
    cache: &mut WalkCache,
    query: &SearchQuery,
    selection: &GraphSelection,
    cursor: Option<&str>,
    limits: PageLimits,
    cancel: &dyn Fn() -> bool,
) -> Result<SearchCount, SearchError> {
    let Some(walk) = prepare_walk(repo, cache, query, selection, cursor, cancel)? else {
        return Ok(SearchCount {
            matches: 0,
            next_cursor: None,
            scanned: 0,
        });
    };
    let mut matches = 0;
    let mailmap = crate::mailmap::Mailmap::load(repo);
    let (scanned, next_cursor) =
        walk.scan(repo, &mailmap, limits, cancel, &mut |_| matches += 1)?;
    Ok(SearchCount {
        matches,
        next_cursor,
        scanned,
    })
}

/// A search's walk standing at its cursor, ready to test commits.
struct PreparedWalk<'q> {
    node: Node,
    /// `contents:` looks only at the files of the `path:` and `file:` terms ANDed at the top
    /// level.
    paths: Vec<&'q str>,
    files: Vec<&'q str>,
    order: std::sync::Arc<[Oid]>,
    offset: usize,
    fingerprint: String,
}

/// Checks the cursor, then prepares the query and sorts the walk; `None` when the selection
/// starts nowhere.
fn prepare_walk<'q>(
    repo: &Repository,
    cache: &mut WalkCache,
    query: &'q SearchQuery,
    selection: &GraphSelection,
    cursor: Option<&str>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<PreparedWalk<'q>>, SearchError> {
    let starts = start_points(repo, query, selection)?;
    let first_parent = query.branch().is_none() && selection.isolates_one_branch();
    let fingerprint = walk_fingerprint(&starts, first_parent, selection.order)?;
    let offset = match cursor {
        None => 0,
        Some(cursor) => {
            let (offset, print) = cursor.rsplit_once(':').ok_or(SearchError::StaleCursor)?;
            let offset: usize = offset.parse().map_err(|_| SearchError::StaleCursor)?;
            if print != fingerprint {
                return Err(SearchError::StaleCursor);
            }
            offset
        }
    };

    if cancel() {
        return Err(SearchError::Cancelled);
    }
    if starts.is_empty() {
        return Ok(None);
    }

    let node = prepare(repo, query, &starts, cancel)?;
    let paths: Vec<&str> = query
        .top_level()
        .iter()
        .filter_map(|part| match part {
            SearchExpr::Term(SearchTerm::Path(p)) => Some(p.as_str()),
            _ => None,
        })
        .collect();
    let files: Vec<&str> = query
        .top_level()
        .iter()
        .filter_map(|part| match part {
            SearchExpr::Term(SearchTerm::File(p)) => Some(p.as_str()),
            _ => None,
        })
        .collect();

    let Some(order) = cache.sorted(repo, &starts, first_parent, selection.order, cancel)? else {
        return Err(SearchError::Cancelled);
    };
    Ok(Some(PreparedWalk {
        node,
        paths,
        files,
        order,
        offset,
        fingerprint,
    }))
}

impl PreparedWalk<'_> {
    /// Scans from the cursor until `limits` end the stretch, handing each match to `on_match`;
    /// returns the position reached (`scanned`) and the cursor that resumes there.
    fn scan(
        &self,
        repo: &Repository,
        mailmap: &crate::mailmap::Mailmap,
        limits: PageLimits,
        cancel: &dyn Fn() -> bool,
        on_match: &mut dyn FnMut(&git2::Commit),
    ) -> Result<(usize, Option<String>), SearchError> {
        // The time budget starts here, once the walk stands at the cursor (#834): sorting the
        // history (or finding it in `cache`) grows with the history and is not charged to it.
        let started = Instant::now();
        let mut trees = TreeCache::default();
        let mut position = self.offset;
        let mut scanned_here = 0;
        let mut found = 0;
        while found < limits.matches
            && scanned_here < limits.scan
            && (scanned_here == 0 || started.elapsed() < limits.time)
        {
            if cancel() {
                return Err(SearchError::Cancelled);
            }
            let Some(&oid) = self.order.get(position) else {
                break;
            };
            let commit = repo.find_commit(oid)?;
            position += 1;
            scanned_here += 1;
            let scope = Scope {
                paths: &self.paths,
                files: &self.files,
                mailmap,
            };
            if Subject::new(repo, &commit, scope, &mut trees).eval(&self.node)? {
                found += 1;
                on_match(&commit);
            }
        }
        let next_cursor =
            (position < self.order.len()).then(|| format!("{position}:{}", self.fingerprint));
        Ok((position, next_cursor))
    }
}

fn start_points(
    repo: &Repository,
    query: &SearchQuery,
    selection: &GraphSelection,
) -> Result<Vec<Oid>, SearchError> {
    let Some(name) = query.branch() else {
        // The same start points as the graph for this selection.
        return Ok(selection.start_oids(repo)?);
    };
    let resolved = ["refs/heads/", "refs/remotes/", "refs/tags/"]
        .iter()
        .find_map(|prefix| repo.find_reference(&format!("{prefix}{name}")).ok());
    let commit = resolved
        .and_then(|r| r.peel_to_commit().ok())
        .ok_or_else(|| invalid(format!("No branch named \"{name}\".")))?;
    Ok(vec![commit.id()])
}

/// A search term ready for matching: lowercased once.
enum Prepared {
    /// The commits a `line:` term's line history lists, computed once per page.
    Lines(HashSet<Oid>),
    Commit(String),
    Merges(MergeFilter),
    After(i64),
    Before(i64),
    Author(String),
    Committer(String),
    Text {
        needle: String,
        sha: bool,
    },
    Message(String),
    Path {
        pattern: String,
        /// The pattern as a plain path (no glob, no pathspec syntax), compared by tree
        /// entries instead of a diff (#848).
        literal: Option<String>,
    },
    File(String),
    Tree(TreePattern),
    Contents(String),
}

/// A `tree:` pattern ready for matching.
struct TreePattern {
    /// The pattern as a plain path ([`literal_path`]): looked up in the tree, file or folder.
    literal: Option<String>,
    spec: git2::Pathspec,
    /// Whether a folder (by its tree id and path) holds a matching file, for the folders the
    /// scan has read: from one commit to the next most folders are the same.
    folders: RefCell<HashMap<(Oid, String), bool>>,
}

impl TreePattern {
    /// Folders remembered at most; a scan that reads more starts over.
    const KEPT_FOLDERS: usize = 100_000;
}

impl Prepared {
    fn cost(&self) -> u8 {
        match self {
            Prepared::Lines(_) | Prepared::Commit(_) | Prepared::Merges(_) => 0,
            Prepared::After(_) | Prepared::Before(_) => 1,
            Prepared::Author(_) | Prepared::Committer(_) => 2,
            Prepared::Text { .. } | Prepared::Message(_) => 3,
            Prepared::Path { .. } | Prepared::File(_) | Prepared::Tree(_) => 4,
            Prepared::Contents(_) => 5,
        }
    }
}

/// A query ready for matching: the parts of every `And`/`Or` ordered cheapest first, so the
/// expensive diff-based terms run only when the cheap ones haven't decided already.
enum Node {
    Term(Prepared),
    Not(Box<Node>),
    /// Every part matches; empty matches every commit (a query of only `branch:`).
    And(Vec<Node>),
    Or(Vec<Node>),
}

impl Node {
    /// The most expensive term inside.
    fn cost(&self) -> u8 {
        match self {
            Node::Term(term) => term.cost(),
            Node::Not(inner) => inner.cost(),
            Node::And(parts) | Node::Or(parts) => parts.iter().map(Node::cost).max().unwrap_or(0),
        }
    }
}

/// `starts` are the walk's start points: with a `branch:` term, the one that names the commit
/// `line:` terms read their lines from (HEAD otherwise).
fn prepare(
    repo: &Repository,
    query: &SearchQuery,
    starts: &[Oid],
    cancel: &dyn Fn() -> bool,
) -> Result<Node, SearchError> {
    let ctx = PrepareContext {
        repo,
        starts,
        has_branch: query.branch().is_some(),
        cancel,
    };
    Ok(ctx.node(&query.expr)?.unwrap_or(Node::And(Vec::new())))
}

struct PrepareContext<'a> {
    repo: &'a Repository,
    starts: &'a [Oid],
    has_branch: bool,
    cancel: &'a dyn Fn() -> bool,
}

impl PrepareContext<'_> {
    /// `None` for a `branch:` term, which tests nothing (`parse_query` keeps it at the top
    /// level, so it is only ever dropped from the top-level `And`).
    fn node(&self, expr: &SearchExpr) -> Result<Option<Node>, SearchError> {
        let sorted = |parts: &[SearchExpr]| -> Result<Vec<Node>, SearchError> {
            let mut nodes = Vec::with_capacity(parts.len());
            for part in parts {
                nodes.extend(self.node(part)?);
            }
            nodes.sort_by_key(Node::cost);
            Ok(nodes)
        };
        Ok(Some(match expr {
            SearchExpr::Term(term) => match self.term(term)? {
                Some(prepared) => Node::Term(prepared),
                None => return Ok(None),
            },
            SearchExpr::Not(inner) => {
                Node::Not(Box::new(self.node(inner)?.unwrap_or(Node::And(Vec::new()))))
            }
            SearchExpr::And(parts) => Node::And(sorted(parts)?),
            SearchExpr::Or(parts) => Node::Or(sorted(parts)?),
        }))
    }

    fn term(&self, term: &SearchTerm) -> Result<Option<Prepared>, SearchError> {
        Ok(Some(match term {
            SearchTerm::Text(t) => Prepared::Text {
                needle: t.to_lowercase(),
                sha: (4..=40).contains(&t.len()) && t.chars().all(|c| c.is_ascii_hexdigit()),
            },
            SearchTerm::Author(t) => Prepared::Author(t.to_lowercase()),
            SearchTerm::Committer(t) => Prepared::Committer(t.to_lowercase()),
            SearchTerm::Message(t) => Prepared::Message(t.to_lowercase()),
            SearchTerm::Commit(t) => Prepared::Commit(t.to_lowercase()),
            SearchTerm::Path(t) => Prepared::Path {
                pattern: t.clone(),
                literal: literal_path(t).map(str::to_string),
            },
            SearchTerm::File(t) => Prepared::File(t.clone()),
            SearchTerm::Tree(t) => Prepared::Tree(TreePattern {
                literal: literal_path(t).map(str::to_string),
                spec: git2::Pathspec::new([t.as_str()])?,
                folders: RefCell::new(HashMap::new()),
            }),
            SearchTerm::Contents(t) => Prepared::Contents(t.to_lowercase()),
            SearchTerm::After(d) => Prepared::After(*d),
            SearchTerm::Before(d) => Prepared::Before(*d),
            SearchTerm::Merges(filter) => Prepared::Merges(*filter),
            SearchTerm::Lines { path, lines } => Prepared::Lines(line_term_commits(
                self.repo,
                self.has_branch,
                self.starts,
                path,
                *lines,
                self.cancel,
            )?),
            SearchTerm::Branch(_) => return Ok(None),
        }))
    }
}

/// The commits a `line:` term matches: line history of `path`'s `range` as it is at the
/// `branch:` term's tip (`starts` holds exactly that commit then), or else at HEAD. As a set
/// computed up front it is a plain per-commit test, so `not` and `or` apply to it like to any
/// other term.
fn line_term_commits(
    repo: &Repository,
    has_branch: bool,
    starts: &[Oid],
    path: &str,
    range: LineRange,
    cancel: &dyn Fn() -> bool,
) -> Result<HashSet<Oid>, SearchError> {
    let start = if has_branch {
        starts.first().copied()
    } else {
        match repo.head() {
            Ok(head) => Some(head.peel_to_commit()?.id()),
            Err(e) if matches!(e.code(), ErrorCode::UnbornBranch | ErrorCode::NotFound) => None,
            Err(e) => return Err(e.into()),
        }
    };
    let Some(start) = start else {
        return Ok(HashSet::new());
    };
    match line_history_ids(repo, start, path, range, cancel) {
        Ok(Some(ids)) => Ok(ids),
        Ok(None) => Err(SearchError::Cancelled),
        Err(HistoryError::Git(e)) => Err(e.into()),
        Err(e) => Err(invalid(format!("line: {e}"))),
    }
}

fn signature_contains(
    mailmap: &crate::mailmap::Mailmap,
    commit: &git2::Commit,
    signature: &git2::Signature,
    needle: &str,
) -> bool {
    let (name, email) = mailmap.identity(commit, signature);
    contains_ignoring_case(&name, needle) || contains_ignoring_case(&email, needle)
}

/// Whether `haystack` lowercased contains `needle` (already lowercased), as
/// `haystack.to_lowercase().contains(needle)` says, without lowercasing a copy of an ASCII
/// haystack (#848). A non-ASCII haystack still takes Unicode lowercasing: a letter such as
/// U+212A KELVIN SIGN lowercases to an ASCII one.
fn contains_ignoring_case(haystack: &str, needle: &str) -> bool {
    if haystack.is_ascii() && needle.is_ascii() {
        ascii_contains_ignoring_case(haystack.as_bytes(), needle.as_bytes())
    } else {
        haystack.to_lowercase().contains(needle)
    }
}

/// Whether ASCII `haystack` contains the lowercase ASCII `needle`, comparing letters
/// without case.
fn ascii_contains_ignoring_case(haystack: &[u8], needle: &[u8]) -> bool {
    needle.is_empty()
        || haystack
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
}

/// Whether the hexadecimal form of `id` starts with `prefix` (lowercase hex), without
/// formatting the id (#848).
fn id_starts_with(id: Oid, prefix: &str) -> bool {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = id.as_bytes();
    prefix.len() <= bytes.len() * 2
        && prefix.bytes().enumerate().all(|(index, digit)| {
            let byte = bytes[index / 2];
            let nibble = if index % 2 == 0 {
                byte >> 4
            } else {
                byte & 0x0f
            };
            HEX[usize::from(nibble)] == digit
        })
}

/// `pattern` as a plain path when a `path:` term with it matches exactly the changes to that
/// file or to everything under that folder (#848): no wildcard or escape (`*?[]\\`), no
/// leading `!`, `#` or `/`, no whitespace or control character, no empty, `.` or `..`
/// component. One trailing `/` is dropped, as libgit2's pathspec does. Anything else keeps
/// the diff with the pathspec.
fn literal_path(pattern: &str) -> Option<&str> {
    let path = pattern.strip_suffix('/').unwrap_or(pattern);
    let plain = !path.is_empty()
        && !path.starts_with(['/', '!', '#'])
        && !path.bytes().any(|byte| {
            matches!(byte, b'*' | b'?' | b'[' | b']' | b'\\')
                || byte.is_ascii_whitespace()
                || byte.is_ascii_control()
        })
        && path
            .split('/')
            .all(|component| !matches!(component, "" | "." | ".."));
    plain.then_some(path)
}

/// `value` when it is a plain path from the repository root, as a `file:` term takes it (#1257):
/// not empty, no leading or trailing `/`, no empty, `.` or `..` component. Any other character
/// is part of a name.
fn plain_path(value: &str) -> Option<&str> {
    value
        .split('/')
        .all(|component| !matches!(component, "" | "." | ".."))
        .then_some(value)
}

/// The entry at exactly `path` in `tree` when it isn't a folder: a file, a link or a
/// submodule, with its id and (normalized) mode.
fn file_entry(tree: &git2::Tree, path: &str) -> Result<Option<(Oid, i32)>, git2::Error> {
    match tree.get_path(std::path::Path::new(path)) {
        Ok(entry) if entry.kind() == Some(git2::ObjectType::Tree) => Ok(None),
        Ok(entry) => Ok(Some((entry.id(), entry.filemode()))),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether the commit with tree `new` changes the file at exactly `path` against its first
/// parent's tree `old` (`None` for a root commit): the file is added, removed, or its content
/// or mode differs. A folder at `path` counts as no file, as in `git diff-tree -r`.
fn file_changed(
    new: &git2::Tree,
    old: Option<&git2::Tree>,
    path: &str,
) -> Result<bool, git2::Error> {
    if old.map(git2::Tree::id) == Some(new.id()) {
        return Ok(false);
    }
    let before = match old {
        Some(tree) => file_entry(tree, path)?,
        None => None,
    };
    Ok(file_entry(new, path)? != before)
}

/// Whether `tree` (at `prefix`, `""` or a folder's path ending in `/`) holds a file `pattern`
/// matches. Each folder's answer is kept in `pattern.folders`, so a later commit reads only the
/// folders it changed.
fn tree_holds(
    repo: &Repository,
    tree: &git2::Tree,
    prefix: &str,
    pattern: &TreePattern,
) -> Result<bool, git2::Error> {
    for entry in tree.iter() {
        let path = format!("{prefix}{}", String::from_utf8_lossy(entry.name_bytes()));
        let found = if entry.kind() == Some(git2::ObjectType::Tree) {
            let key = (entry.id(), path);
            let known = pattern.folders.borrow().get(&key).copied();
            match known {
                Some(found) => found,
                None => {
                    let folder = repo.find_tree(key.0)?;
                    let found = tree_holds(repo, &folder, &format!("{}/", key.1), pattern)?;
                    let mut folders = pattern.folders.borrow_mut();
                    if folders.len() >= TreePattern::KEPT_FOLDERS {
                        folders.clear();
                    }
                    folders.insert(key, found);
                    found
                }
            }
        } else {
            pattern
                .spec
                .matches_path(std::path::Path::new(&path), git2::PathspecFlags::DEFAULT)
        };
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `commit` changes `path` (a [`literal_path`]) against its first parent (the empty
/// tree for a root commit), read from the tree entries at `path` on both sides; `None` when
/// they can't tell without a diff. The same entry on both sides, or no entry on either, is no
/// change; a file (blob) on one side with a different one or none on the other is a change.
/// Folders that differ, submodules and a mode-only change are left to the diff, so its rules
/// (an empty folder, a normalized mode) keep deciding.
fn path_changed(new: &git2::Tree, old: Option<&git2::Tree>, path: &str) -> Option<bool> {
    type Entry = Option<(Oid, i32, Option<git2::ObjectType>)>;
    // `Err` when the lookup failed for another reason than a missing path: left to the diff.
    let entry = |tree: &git2::Tree| -> Result<Entry, ()> {
        match tree.get_path(std::path::Path::new(path)) {
            Ok(entry) => Ok(Some((entry.id(), entry.filemode_raw(), entry.kind()))),
            Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
            Err(_) => Err(()),
        }
    };
    if old.map(git2::Tree::id) == Some(new.id()) {
        return Some(false);
    }
    let new = entry(new).ok()?;
    let old = match old {
        Some(tree) => entry(tree).ok()?,
        None => None,
    };
    let blob = |side: &Entry| matches!(side, Some((_, _, Some(git2::ObjectType::Blob))));
    match (&old, &new) {
        (None, None) => Some(false),
        (Some(a), Some(b)) if a == b => Some(false),
        (Some((a, _, _)), Some((b, _, _))) if blob(&old) && blob(&new) && a != b => Some(true),
        (None, Some(_)) if blob(&new) => Some(true),
        (Some(_), None) if blob(&old) => Some(true),
        _ => None,
    }
}

/// Diff of a commit's tree `new` against its first parent's `old` (`None`, the empty tree, for
/// a root commit), limited to `paths` when non-empty: patterns, or with `literal` plain paths
/// (each also takes in what is under a folder of that name).
fn first_parent_diff<'r>(
    repo: &'r Repository,
    new: &git2::Tree,
    old: Option<&git2::Tree>,
    paths: &[&str],
    literal: bool,
) -> Result<git2::Diff<'r>, git2::Error> {
    #[cfg(test)]
    tests::DIFFS_BUILT.with(|count| count.set(count.get() + 1));
    let mut opts = DiffOptions::new();
    for path in paths {
        opts.pathspec(path);
    }
    opts.disable_pathspec_match(literal);
    repo.diff_tree_to_tree(old, Some(new), Some(&mut opts))
}

/// The last trees a search read (#848). Walking newest first, a commit's first parent is
/// usually the next commit scanned, so its tree, read as the parent's side of one commit, is
/// the next commit's own: a large root tree is read once instead of twice (libgit2 doesn't
/// cache trees above a few kilobytes).
#[derive(Default)]
struct TreeCache<'r> {
    trees: Vec<git2::Tree<'r>>,
}

impl<'r> TreeCache<'r> {
    const KEPT: usize = 2;

    fn tree(&mut self, repo: &'r Repository, id: Oid) -> Result<git2::Tree<'r>, git2::Error> {
        if let Some(tree) = self.trees.iter().find(|tree| tree.id() == id) {
            return Ok(tree.clone());
        }
        let tree = repo.find_tree(id)?;
        self.trees.insert(0, tree.clone());
        self.trees.truncate(Self::KEPT);
        Ok(tree)
    }
}

/// The files `contents:` looks at: those of the top-level `path:` patterns and `file:` paths, or
/// every file when there are none.
#[derive(Clone, Copy)]
struct Scope<'a> {
    paths: &'a [&'a str],
    files: &'a [&'a str],
    /// `author:` and `committer:` match the identities the rows show (#1275).
    mailmap: &'a crate::mailmap::Mailmap,
}

/// One commit being matched, with what several terms share computed at most once.
struct Subject<'a, 'r> {
    repo: &'r Repository,
    commit: &'a git2::Commit<'r>,
    /// The message lowercased, for a message that isn't ASCII; built at most once.
    message: OnceCell<String>,
    day: i64,
    /// The top-level `path:` patterns; `contents:` looks only at their files (and the
    /// top-level `file:` terms' files).
    paths: &'a [&'a str],
    /// The top-level `file:` paths.
    files: &'a [&'a str],
    mailmap: &'a crate::mailmap::Mailmap,
    /// Diff against the first parent limited to `paths`; built at most once.
    scoped: Option<git2::Diff<'r>>,
    /// Diff against the first parent limited to `files`; built at most once.
    file_scoped: Option<git2::Diff<'r>>,
    trees: &'a mut TreeCache<'r>,
    /// The commit's tree and its first parent's (`None` for a root commit); read at most once.
    sides: Option<(git2::Tree<'r>, Option<git2::Tree<'r>>)>,
}

impl<'a, 'r> Subject<'a, 'r> {
    fn new(
        repo: &'r Repository,
        commit: &'a git2::Commit<'r>,
        scope: Scope<'a>,
        trees: &'a mut TreeCache<'r>,
    ) -> Self {
        let when = commit.time();
        Self {
            repo,
            commit,
            message: OnceCell::new(),
            day: (when.seconds() + i64::from(when.offset_minutes()) * 60).div_euclid(86_400),
            paths: scope.paths,
            files: scope.files,
            mailmap: scope.mailmap,
            scoped: None,
            file_scoped: None,
            trees,
            sides: None,
        }
    }

    /// The commit's tree and its first parent's: `None` for a root commit, or when the parent
    /// isn't there (a shallow clone's boundary).
    fn sides(&mut self) -> Result<(git2::Tree<'r>, Option<git2::Tree<'r>>), git2::Error> {
        if self.sides.is_none() {
            let new = self.trees.tree(self.repo, self.commit.tree_id())?;
            let old = match self.commit.parent(0) {
                Ok(parent) => Some(self.trees.tree(self.repo, parent.tree_id())?),
                Err(_) => None,
            };
            self.sides = Some((new, old));
        }
        Ok(self.sides.clone().expect("sides just read"))
    }

    /// Whether the message (as lossy UTF-8) lowercased contains `needle` (already lowercased):
    /// an ASCII message is compared in place, any other lowercased once (#848).
    fn message_contains(&self, needle: &str) -> bool {
        let bytes = self.commit.message_bytes();
        if bytes.is_ascii() && needle.is_ascii() {
            return ascii_contains_ignoring_case(bytes, needle.as_bytes());
        }
        self.message
            .get_or_init(|| String::from_utf8_lossy(bytes).to_lowercase())
            .contains(needle)
    }

    fn scoped_diff(&mut self) -> Result<&git2::Diff<'r>, git2::Error> {
        if self.scoped.is_none() {
            let (new, old) = self.sides()?;
            self.scoped = Some(first_parent_diff(
                self.repo,
                &new,
                old.as_ref(),
                self.paths,
                false,
            )?);
        }
        Ok(self.scoped.as_ref().expect("diff just built"))
    }

    fn file_scoped_diff(&mut self) -> Result<&git2::Diff<'r>, git2::Error> {
        if self.file_scoped.is_none() {
            let (new, old) = self.sides()?;
            self.file_scoped = Some(first_parent_diff(
                self.repo,
                &new,
                old.as_ref(),
                self.files,
                true,
            )?);
        }
        Ok(self.file_scoped.as_ref().expect("diff just built"))
    }

    /// `contents:`: an added or removed line of the files in scope contains `needle`.
    fn contents(&mut self, needle: &str) -> Result<bool, git2::Error> {
        if (!self.paths.is_empty() || self.files.is_empty())
            && diff_lines_contain(self.scoped_diff()?, needle, None)?
        {
            return Ok(true);
        }
        if self.files.is_empty() {
            return Ok(false);
        }
        let files = self.files;
        diff_lines_contain(self.file_scoped_diff()?, needle, Some(files))
    }

    fn eval(&mut self, node: &Node) -> Result<bool, git2::Error> {
        Ok(match node {
            Node::Term(term) => self.term(term)?,
            Node::Not(inner) => !self.eval(inner)?,
            Node::And(parts) => {
                for part in parts {
                    if !self.eval(part)? {
                        return Ok(false);
                    }
                }
                true
            }
            Node::Or(parts) => {
                for part in parts {
                    if self.eval(part)? {
                        return Ok(true);
                    }
                }
                false
            }
        })
    }

    fn term(&mut self, term: &Prepared) -> Result<bool, git2::Error> {
        let commit = self.commit;
        Ok(match term {
            Prepared::Lines(ids) => ids.contains(&commit.id()),
            Prepared::Commit(prefix) => id_starts_with(commit.id(), prefix),
            Prepared::Merges(MergeFilter::OnlyMerges) => commit.parent_count() > 1,
            Prepared::Merges(MergeFilter::NoMerges) => commit.parent_count() <= 1,
            Prepared::After(d) => self.day >= *d,
            Prepared::Before(d) => self.day <= *d,
            Prepared::Author(n) => signature_contains(self.mailmap, commit, &commit.author(), n),
            Prepared::Committer(n) => {
                signature_contains(self.mailmap, commit, &commit.committer(), n)
            }
            Prepared::Text { needle, sha } => {
                (*sha && id_starts_with(commit.id(), needle)) || self.message_contains(needle)
            }
            Prepared::Message(t) => self.message_contains(t),
            Prepared::Path { pattern, literal } => {
                let (new, old) = self.sides()?;
                let changed = literal
                    .as_deref()
                    .and_then(|path| path_changed(&new, old.as_ref(), path));
                if let Some(changed) = changed {
                    changed
                } else if self.paths == [pattern.as_str()] {
                    self.scoped_diff()?.deltas().len() > 0
                } else {
                    first_parent_diff(self.repo, &new, old.as_ref(), &[pattern.as_str()], false)?
                        .deltas()
                        .len()
                        > 0
                }
            }
            Prepared::File(path) => {
                let (new, old) = self.sides()?;
                file_changed(&new, old.as_ref(), path)?
            }
            Prepared::Tree(pattern) => {
                let tree = self.trees.tree(self.repo, commit.tree_id())?;
                match &pattern.literal {
                    Some(path) => match tree.get_path(std::path::Path::new(path)) {
                        Ok(_) => true,
                        Err(error) if error.code() == ErrorCode::NotFound => false,
                        Err(error) => return Err(error),
                    },
                    None => tree_holds(self.repo, &tree, "", pattern)?,
                }
            }
            Prepared::Contents(needle) => self.contents(needle)?,
        })
    }
}

/// True when an added or removed line of `diff` contains `needle` (already lowercased), in a
/// file whose old or new path is one of `files` when given. Binary deltas yield no lines, so
/// they never match.
fn diff_lines_contain(
    diff: &git2::Diff,
    needle: &str,
    files: Option<&[&str]>,
) -> Result<bool, git2::Error> {
    let mut found = false;
    // Set for each file before its lines: whether they count.
    let in_scope = std::cell::Cell::new(true);
    let result = diff.foreach(
        &mut |delta, _| {
            let named = |file: git2::DiffFile| {
                file.path_bytes().is_some_and(|path| {
                    files.is_some_and(|files| files.iter().any(|f| f.as_bytes() == path))
                })
            };
            in_scope.set(files.is_none() || named(delta.old_file()) || named(delta.new_file()));
            true
        },
        None,
        None,
        Some(&mut |_, _, line| {
            if in_scope.get()
                && matches!(
                    line.origin_value(),
                    DiffLineType::Addition | DiffLineType::Deletion
                )
                && String::from_utf8_lossy(line.content())
                    .to_lowercase()
                    .contains(needle)
            {
                found = true;
                return false; // stop the walk
            }
            true
        }),
    );
    match result {
        Ok(()) => Ok(found),
        Err(_) if found => Ok(true),
        Err(e) if e.code() == ErrorCode::User => Ok(true),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SearchTerm::*;

    thread_local! {
        /// How many first-parent diffs this test's thread built (#848).
        pub(super) static DIFFS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A commit of `files` (path, contents) on `parent`, written without moving any ref.
    fn commit_files(repo: &Repository, files: &[(&str, &str)], parent: Option<Oid>) -> Oid {
        let mut index = git2::Index::new().unwrap();
        for (path, contents) in files {
            let id = repo.blob(contents.as_bytes()).unwrap();
            index
                .add(&git2::IndexEntry {
                    ctime: git2::IndexTime::new(0, 0),
                    mtime: git2::IndexTime::new(0, 0),
                    dev: 0,
                    ino: 0,
                    mode: 0o100644,
                    uid: 0,
                    gid: 0,
                    file_size: contents.len() as u32,
                    id,
                    flags: 0,
                    flags_extended: 0,
                    path: path.as_bytes().to_vec(),
                })
                .unwrap();
        }
        let tree = repo.find_tree(index.write_tree_to(repo).unwrap()).unwrap();
        let signature =
            git2::Signature::new("Test User", "test@example.com", &git2::Time::new(1_000, 0))
                .unwrap();
        let parents: Vec<git2::Commit> = parent
            .iter()
            .map(|id| repo.find_commit(*id).unwrap())
            .collect();
        let parents: Vec<&git2::Commit> = parents.iter().collect();
        repo.commit(None, &signature, &signature, "c", &tree, &parents)
            .unwrap()
    }

    /// #848: a `path:` term naming a file, or a folder the commit leaves alone, is answered by
    /// comparing tree entries, without a diff per scanned commit.
    #[test]
    fn literal_path_terms_build_no_diff_for_commits_that_leave_the_path_alone() {
        let dir = tempfile::TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let mut tip = commit_files(&repo, &[("src/lib.rs", "l"), ("docs/a.md", "0")], None);
        for n in 1..20 {
            let docs = n.to_string();
            tip = commit_files(
                &repo,
                &[("src/lib.rs", "l"), ("docs/a.md", &docs)],
                Some(tip),
            );
        }
        tip = commit_files(
            &repo,
            &[("src/lib.rs", "l2"), ("docs/a.md", "19")],
            Some(tip),
        );
        repo.reference("refs/heads/main", tip, true, "test")
            .unwrap();
        let search = |query: &str| {
            DIFFS_BUILT.with(|count| count.set(0));
            let page = search_commits(
                &repo,
                &parse_query(query).unwrap(),
                &GraphSelection::default(),
                None,
                PageLimits {
                    time: Duration::MAX,
                    ..PageLimits::DEFAULT
                },
                &|| false,
            )
            .unwrap();
            (page.commits.len(), DIFFS_BUILT.with(std::cell::Cell::get))
        };

        // The root and the last commit change src/lib.rs.
        assert_eq!(search("path:src/lib.rs"), (2, 0), "(matches, diffs built)");
        // Only the two commits that change something under src/ need a closer look.
        assert_eq!(search("path:src"), (2, 2), "(matches, diffs built)");
        // A glob still needs a diff per commit.
        assert_eq!(search("path:src/*.rs"), (2, 21), "(matches, diffs built)");
        // A path that is in no commit: no diff either.
        assert_eq!(
            search("path:nowhere/at/all"),
            (0, 0),
            "(matches, diffs built)"
        );
        // A cheaper term that rules every commit out runs first: the glob builds no diff.
        assert_eq!(
            search("path:src/*.rs author:nobody"),
            (0, 0),
            "(matches, diffs built)"
        );
        // Whitespace is pathspec syntax to libgit2: such a path keeps the diff (which finds
        // nothing for a trailing space).
        assert_eq!(
            search("path:\"src/lib.rs \""),
            (0, 21),
            "(matches, diffs built)"
        );
    }

    /// The query's terms when it is a plain AND of terms.
    fn terms(input: &str) -> Vec<SearchTerm> {
        parse_query(input)
            .unwrap()
            .top_level()
            .iter()
            .map(|part| match part {
                SearchExpr::Term(term) => term.clone(),
                other => panic!("expected only terms in {input:?}, got {other:?}"),
            })
            .collect()
    }

    fn expr(input: &str) -> SearchExpr {
        parse_query(input).unwrap().expr
    }

    fn text(value: &str) -> SearchExpr {
        SearchExpr::Term(Text(value.into()))
    }

    fn not(inner: SearchExpr) -> SearchExpr {
        SearchExpr::Not(Box::new(inner))
    }

    fn error(input: &str) -> String {
        match parse_query(input) {
            Err(SearchError::InvalidQuery { message }) => message,
            other => panic!("expected InvalidQuery for {input:?}, got {other:?}"),
        }
    }

    #[test]
    fn bare_words_are_separate_text_terms() {
        assert_eq!(
            terms("  fix   Login "),
            vec![Text("fix".into()), Text("Login".into())]
        );
    }

    #[test]
    fn quotes_make_a_phrase_with_escapes() {
        assert_eq!(
            terms(r#""fix login" "say \"hi\" \\o/""#),
            vec![Text("fix login".into()), Text(r#"say "hi" \o/"#.into()),]
        );
    }

    #[test]
    fn a_backslash_before_any_other_char_stays_in_quotes() {
        assert_eq!(terms(r#""C:\dir\x""#), vec![Text(r"C:\dir\x".into())]);
    }

    #[test]
    fn quoted_text_with_a_colon_is_literal() {
        assert_eq!(terms(r#""fix: crash""#), vec![Text("fix: crash".into())]);
    }

    #[test]
    fn a_word_starting_with_a_colon_is_text_not_a_key() {
        assert_eq!(
            terms(":wq 12:30"),
            vec![Text(":wq".into()), Text("12:30".into())]
        );
    }

    #[test]
    fn every_key_parses_and_keys_ignore_case() {
        assert_eq!(
            terms(
                r#"Author:ada committer:bot message:"two words" COMMIT:AbC1 path:src/ contents:needle branch:main"#
            ),
            vec![
                Author("ada".into()),
                Committer("bot".into()),
                Message("two words".into()),
                Commit("abc1".into()),
                Path("src/".into()),
                Contents("needle".into()),
                Branch("main".into()),
            ]
        );
    }

    #[test]
    fn dates_parse_to_days_since_the_epoch() {
        assert_eq!(
            terms("after:2026-01-31 before:2024-02-29 after:1969-12-31"),
            vec![After(20_484), Before(19_782), After(-1),]
        );
    }

    #[test]
    fn unknown_key_suggests_quotes() {
        assert_eq!(
            error("feat: crash"),
            r#"Unknown search key "feat:". Put the text in quotes to search for it literally."#
        );
    }

    #[test]
    fn invalid_queries_have_specific_messages() {
        assert_eq!(error("   "), "Type something to search for.");
        assert_eq!(error("author:"), "author: needs a value.");
        assert_eq!(error("author: ada"), "author: needs a value.");
        assert_eq!(error(r#""abc"#), "Missing closing quote.");
        assert_eq!(error(r#""""#), "Empty quotes don't match anything.");
        assert_eq!(error(r#"author:"""#), "Empty quotes don't match anything.");
        assert_eq!(
            error("after:2026-13-01"),
            "after: expects a date like 2026-01-31."
        );
        assert_eq!(
            error("before:2026-02-30"),
            "before: expects a date like 2026-01-31."
        );
        assert_eq!(
            error("after:2026-1-5"),
            "after: expects a date like 2026-01-31."
        );
        assert_eq!(
            error("before:2023-02-29"),
            "before: expects a date like 2026-01-31."
        );
        assert_eq!(
            error("commit:xyz"),
            "commit: expects a hexadecimal SHA prefix."
        );
        assert_eq!(error("branch:a branch:b"), "Use at most one branch: term.");
        let expects = "line: expects a file and lines, like line:src/main.rs:10-20.";
        assert_eq!(error("line:src/main.rs"), expects);
        assert_eq!(error("line:src/main.rs:"), expects);
        assert_eq!(error("line::3-4"), expects);
        assert_eq!(error("line:a.rs:x-4"), expects);
        assert_eq!(error("line:a.rs:3-"), expects);
        assert_eq!(error("line:a.rs:-3"), expects);
        assert_eq!(
            error("line:a.rs:5-3"),
            "line: needs lines counted from 1, the first no higher than the last."
        );
        assert_eq!(
            error("line:a.rs:0-3"),
            "line: needs lines counted from 1, the first no higher than the last."
        );
    }

    #[test]
    fn line_terms_take_a_range_or_one_line_and_the_last_colon() {
        assert_eq!(
            terms(r#"line:src/a.rs:10-20 LINE:b.rs:7 line:"dir with space/c:d.rs:1-2""#),
            vec![
                Lines {
                    path: "src/a.rs".into(),
                    lines: LineRange { start: 10, end: 20 }
                },
                Lines {
                    path: "b.rs".into(),
                    lines: LineRange { start: 7, end: 7 }
                },
                Lines {
                    path: "dir with space/c:d.rs".into(),
                    lines: LineRange { start: 1, end: 2 }
                },
            ]
        );
    }

    #[test]
    fn adjacent_terms_and_explicit_and_both_mean_and() {
        assert_eq!(expr("a b"), expr("a AND b"));
        assert_eq!(expr("a and b"), SearchExpr::And(vec![text("a"), text("b")]));
    }

    #[test]
    fn or_binds_looser_than_and_and_not_binds_tightest() {
        assert_eq!(
            expr("a b or not c d"),
            SearchExpr::Or(vec![
                SearchExpr::And(vec![text("a"), text("b")]),
                SearchExpr::And(vec![not(text("c")), text("d")]),
            ])
        );
    }

    #[test]
    fn parentheses_group_and_nested_groups_flatten() {
        assert_eq!(
            expr("(a OR b) c"),
            SearchExpr::And(vec![SearchExpr::Or(vec![text("a"), text("b")]), text("c"),])
        );
        assert_eq!(
            expr("a (b (c d))"),
            SearchExpr::And(vec![text("a"), text("b"), text("c"), text("d")])
        );
        assert_eq!(
            expr("a or (b or c)"),
            SearchExpr::Or(vec![text("a"), text("b"), text("c")])
        );
        assert_eq!(expr("((a))"), text("a"));
    }

    #[test]
    fn a_leading_dash_negates_and_works_on_keys_and_groups() {
        assert_eq!(
            expr("-wip -author:bot -(a b)"),
            SearchExpr::And(vec![
                not(text("wip")),
                not(SearchExpr::Term(Author("bot".into()))),
                not(SearchExpr::And(vec![text("a"), text("b")])),
            ])
        );
        assert_eq!(expr("not not a"), not(not(text("a"))));
        assert_eq!(expr("NOT(a)"), not(text("a")));
    }

    #[test]
    fn operators_are_whole_words_and_quotes_make_them_text() {
        assert_eq!(
            terms(r#"order nothing "or" "not" a-b fix(ui) fix(ui):"#),
            vec![
                Text("order".into()),
                Text("nothing".into()),
                Text("or".into()),
                Text("not".into()),
                Text("a-b".into()),
                Text("fix(ui)".into()),
                Text("fix(ui):".into()),
            ]
        );
        assert_eq!(
            terms(r#""-wip" "(x)""#),
            vec![Text("-wip".into()), Text("(x)".into())]
        );
    }

    #[test]
    fn a_closing_parenthesis_ends_a_value() {
        assert_eq!(
            expr("(author:ada or path:src/a(b).rs)"),
            SearchExpr::Or(vec![
                SearchExpr::Term(Author("ada".into())),
                SearchExpr::Term(Path("src/a(b).rs".into())),
            ])
        );
    }

    #[test]
    fn merges_takes_only_or_none() {
        assert_eq!(
            terms("merges:only MERGES:None"),
            vec![
                Merges(MergeFilter::OnlyMerges),
                Merges(MergeFilter::NoMerges)
            ]
        );
        assert_eq!(error("merges:yes"), "merges: expects only or none.");
    }

    #[test]
    fn malformed_boolean_queries_have_specific_messages() {
        let or = "\"or\" needs a term on both sides.";
        let and = "\"and\" needs a term on both sides.";
        let not = "\"not\" or \"-\" needs a term right after it, like -wip.";
        let unmatched = "Unmatched \")\". Put it in quotes to search for it literally.";
        assert_eq!(error("or a"), or);
        assert_eq!(error("a or"), or);
        assert_eq!(error("a or or b"), or);
        assert_eq!(error("(or a)"), or);
        assert_eq!(error("(a or)"), or);
        assert_eq!(error("and a"), and);
        assert_eq!(error("a and"), and);
        assert_eq!(error("a and or b"), and);
        assert_eq!(error("not"), not);
        assert_eq!(error("a -"), not);
        assert_eq!(error("- a"), not);
        assert_eq!(error("(a -)"), not);
        assert_eq!(error("not or a"), not);
        assert_eq!(error("()"), "Empty parentheses don't match anything.");
        assert_eq!(error("(a"), "Missing closing parenthesis.");
        assert_eq!(error("(a (b)"), "Missing closing parenthesis.");
        assert_eq!(error("("), "Missing closing parenthesis.");
        assert_eq!(error("a)"), unmatched);
        assert_eq!(error(")"), unmatched);
        assert_eq!(error("(a))"), unmatched);
        assert_eq!(error("author:)"), "author: needs a value.");
        assert_eq!(
            error("author:(a or b)"),
            "author: takes one value. For several, repeat it: (author:a or author:b)."
        );
    }

    #[test]
    fn branch_must_be_a_single_top_level_and_term() {
        assert_eq!(
            parse_query("(a b) branch:main").unwrap().branch(),
            Some("main")
        );
        assert_eq!(parse_query("branch:main").unwrap().branch(), Some("main"));
        let message =
            "branch: picks where the search starts, so it can't be negated or used with or.";
        assert_eq!(error("-branch:main"), message);
        assert_eq!(error("a or branch:main"), message);
        assert_eq!(error("(a or b branch:main)"), message);
        assert_eq!(
            error("branch:a (branch:b)"),
            "Use at most one branch: term."
        );
    }

    #[test]
    fn invalid_query_text_names_the_search() {
        assert_eq!(
            parse_query("(").unwrap_err().to_string(),
            "Invalid search: Missing closing parenthesis."
        );
    }
}
