//! The headers of a `git format-patch` mail (#658): who wrote the change, when, and its message,
//! read the way `git am` (through `git mailinfo`) reads them, for "Apply as commits".
//!
//! Only what `git format-patch` and libgit2 write is understood: `From:`, `Date:` and `Subject:`
//! headers (folded lines joined, RFC 2047 encoded words decoded), the `[PATCH …]` prefix
//! dropped from the subject, and the message body up to the `---` line before the diff (git's
//! `patchbreak`). In-body `From:`, `Subject:` and `Date:` lines at the start of the message, as
//! `git format-patch --from` and `git send-email` write them, replace the mail's own and are left
//! out of the message (`check_inbody_header`, #1362).
//!
//! It also writes those headers as `git format-patch` does (`pp_user_info`, `pp_email_subject`
//! and `add_rfc2047` in git's `pretty.c`), for Export as patch (#1228): libgit2's mails carry
//! the author's name and the subject raw.

/// What a mail says about its commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mail {
    pub author_name: String,
    pub author_email: String,
    /// Seconds since the epoch and the offset from UTC in minutes, when `Date:` could be read.
    pub time: Option<(i64, i32)>,
    /// The subject without its `[PATCH n/m]` prefix.
    pub subject: String,
    /// The message body (without the subject), trailing blank lines removed.
    pub body: String,
}

impl Mail {
    /// The commit message: the subject, then the body after a blank line.
    pub fn message(&self) -> String {
        if self.body.is_empty() {
            format!("{}\n", self.subject)
        } else {
            format!("{}\n\n{}\n", self.subject, self.body)
        }
    }
}

/// `part`'s mail headers, or `None` when it isn't a mail (a plain diff, or a mail without a
/// `From:` header naming its author).
pub fn parse(part: &[u8]) -> Option<Mail> {
    let text = String::from_utf8_lossy(part);
    let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut first = true;
    for line in lines.by_ref() {
        if first {
            first = false;
            // The mbox separator `From <id> Mon Sep 17 00:00:00 2001`.
            if line.starts_with("From ") {
                continue;
            }
        }
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            let (_, value) = headers.last_mut()?;
            value.push(' ');
            value.push_str(line.trim());
            continue;
        }
        let (name, value) = line.split_once(':')?;
        if name.is_empty() || name.contains(char::is_whitespace) {
            return None;
        }
        headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
    }
    if !headers.iter().any(|(name, _)| name == "from") {
        return None;
    }
    let mut in_body = InBody::default();
    let mut body: Vec<&str> = Vec::new();
    for line in lines {
        if in_body.reading && in_body.take(line) {
            continue;
        }
        if patch_break(line) {
            break;
        }
        body.push(line);
    }
    in_body.flush();
    let header = |name: &str| {
        in_body
            .headers
            .iter()
            .chain(&headers)
            .find(|(n, _)| n == name)
            .map(|(_, v)| decode_words(v))
    };
    let (author_name, author_email) = parse_address(&header("from")?)?;
    let subject = strip_prefix(&header("subject").unwrap_or_default());
    let time = header("date").and_then(|d| parse_date(&d));
    while body.last().is_some_and(|l| l.trim().is_empty()) {
        body.pop();
    }
    while body.first().is_some_and(|l| l.trim().is_empty()) {
        body.remove(0);
    }
    Some(Mail {
        author_name,
        author_email,
        time,
        subject,
        body: body.join("\n"),
    })
}

/// The in-body headers at the start of a mail's message, as git's `mailinfo` reads them
/// (`handle_commit_msg`, `check_inbody_header`).
struct InBody {
    /// Still at the start of the message, where in-body headers may stand.
    reading: bool,
    /// Each read (lowercased name, value), at most one per name.
    headers: Vec<(String, String)>,
    /// The header being read, which a folded line may continue.
    pending: Option<(String, String)>,
}

impl Default for InBody {
    fn default() -> Self {
        InBody {
            reading: true,
            headers: Vec::new(),
            pending: None,
        }
    }
}

impl InBody {
    /// Whether `line` belongs to the in-body headers (or is a blank line before them); the first
    /// line that doesn't ends them.
    fn take(&mut self, line: &str) -> bool {
        if line.trim_end_matches('\r').is_empty() {
            // A blank line after headers ends them; blank lines before any are skipped.
            if self.pending.is_some() {
                self.flush();
                self.reading = false;
            }
            return true;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = &mut self.pending {
                value.push(' ');
                value.push_str(line.trim());
                return true;
            }
        }
        self.flush();
        // The line's end counts as the blank after `[PATCH]`, as git's newline does.
        if line.starts_with("[PATCH]")
            && (line.len() == 7 || line[7..].starts_with(|c: char| c.is_ascii_whitespace()))
        {
            self.headers.retain(|(name, _)| name != "subject");
            self.headers.push(("subject".to_string(), line.to_string()));
            return true;
        }
        for name in ["from", "subject", "date"] {
            if self.seen(name) {
                continue;
            }
            let Some(prefix) = line.get(..name.len()) else {
                continue;
            };
            if prefix.eq_ignore_ascii_case(name) && line[name.len()..].starts_with(':') {
                let value = line[name.len() + 1..].trim();
                self.pending = Some((name.to_string(), value.to_string()));
                return true;
            }
        }
        self.reading = false;
        false
    }

    /// Whether `name` was read; only asked once the pending header is flushed.
    fn seen(&self, name: &str) -> bool {
        self.headers.iter().any(|(n, _)| n == name)
    }

    fn flush(&mut self) {
        self.headers.extend(self.pending.take());
    }
}

/// Whether `line` ends the message and starts the patch (git's `patchbreak`): a `diff -` or
/// `Index: ` line, `---` followed by blanks only, or `--- <file>`.
fn patch_break(line: &str) -> bool {
    if line.starts_with("diff -") || line.starts_with("Index: ") {
        return true;
    }
    let Some(rest) = line.strip_prefix("---") else {
        return false;
    };
    let file = rest
        .strip_prefix(' ')
        .is_some_and(|name| name.starts_with(|c: char| !c.is_ascii_whitespace()));
    file || rest.chars().all(|c| c.is_ascii_whitespace())
}

/// `Name <email>`, `"Name" <email>` or a bare address. An empty name becomes the address, as a
/// signature needs one.
fn parse_address(value: &str) -> Option<(String, String)> {
    let (name, email) = match (value.rfind('<'), value.rfind('>')) {
        (Some(open), Some(close)) if open < close => {
            (value[..open].trim(), value[open + 1..close].trim())
        }
        _ => ("", value.trim()),
    };
    if email.is_empty() {
        return None;
    }
    let name = match name.strip_prefix('"').and_then(|n| n.strip_suffix('"')) {
        Some(quoted) => unquote(quoted),
        None => name.to_string(),
    };
    let name = if name.trim().is_empty() {
        email.to_string()
    } else {
        name.trim().to_string()
    };
    Some((name, email.to_string()))
}

/// The text of an RFC 822 quoted string (without its quotes): each `\x` stands for `x`.
fn unquote(quoted: &str) -> String {
    let mut out = String::with_capacity(quoted.len());
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            other => out.push(other),
        }
    }
    out
}

/// RFC 2822 limits a header line to 78 columns, RFC 2047 one holding encoded words to 76.
const MAX_LINE: usize = 78;
const MAX_ENCODED_LINE: usize = 76;

/// The `From:` header line (with its newline) for the author `name` <`email`>, as `git
/// format-patch` writes it: the name encoded when it isn't ASCII, quoted when it holds an
/// RFC 822 special, folded when the line gets too long.
pub(crate) fn from_header(name: &str, email: &str) -> String {
    let mut out = String::from("From: ");
    let mut max = MAX_LINE;
    if needs_encoding(name) {
        add_encoded(&mut out, name, true);
        max = MAX_ENCODED_LINE;
    } else if name.bytes().any(is_rfc822_special) {
        let mut quoted = String::from("\"");
        for c in name.chars() {
            if c == '"' || c == '\\' {
                quoted.push('\\');
            }
            quoted.push(c);
        }
        quoted.push('"');
        add_wrapped(&mut out, &quoted);
    } else {
        add_wrapped(&mut out, name);
    }
    if max < last_line_len(&out) + " <".len() + email.len() + ">".len() {
        out.push('\n');
    }
    out.push_str(&format!(" <{email}>\n"));
    out
}

/// The `Subject:` header line (with its newline) of mail `number` of `count`, then the MIME
/// headers when the commit's `message` isn't ASCII (see [`non_ascii`]), as `git format-patch`
/// writes them.
pub(crate) fn subject_headers(title: &str, number: usize, count: usize, message: &str) -> String {
    let mut out = if count > 1 {
        let width = count.to_string().len();
        format!("Subject: [PATCH {number:0width$}/{count}] ")
    } else {
        String::from("Subject: [PATCH] ")
    };
    if needs_encoding(title) {
        add_encoded(&mut out, title, false);
    } else {
        add_wrapped(&mut out, title);
    }
    out.push('\n');
    if message.bytes().any(non_ascii) {
        out.push_str(
            "MIME-Version: 1.0\n\
             Content-Type: text/plain; charset=UTF-8\n\
             Content-Transfer-Encoding: 8bit\n",
        );
    }
    out
}

/// Whether git encodes `text` in a header (`needs_rfc2047_encoding`).
fn needs_encoding(text: &str) -> bool {
    text.bytes().any(non_ascii) || text.contains('\n') || text.contains("=?")
}

/// What git's `pretty.c` counts as not ASCII (`non_ascii`): the high bit set, or ESC (the
/// escape sequences of ISO-2022 encodings).
fn non_ascii(byte: u8) -> bool {
    !byte.is_ascii() || byte == 0x1b
}

/// `is_rfc822_special` in git's `pretty.c`.
fn is_rfc822_special(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b':' | b';' | b'@' | b',' | b'.' | b'"' | b'\\'
    )
}

/// Whether git writes the ASCII `byte` as `=XX` in an encoded word (`is_rfc2047_special`); an
/// address's name keeps only RFC 2047's `phrase` characters.
fn is_encoded_special(byte: u8, address: bool) -> bool {
    if !(b' '..=b'~').contains(&byte) || matches!(byte, b' ' | b'=' | b'?' | b'_') {
        return true;
    }
    address && !(byte.is_ascii_alphanumeric() || matches!(byte, b'!' | b'*' | b'+' | b'-' | b'/'))
}

/// How many bytes of `out`'s last line are taken.
fn last_line_len(out: &str) -> usize {
    out.len() - out.rfind('\n').map_or(0, |at| at + 1)
}

/// Appends `text` as `=?UTF-8?q?…?=` encoded words, a new folded line starting before one would
/// pass 76 columns, never splitting a character (`add_rfc2047`).
fn add_encoded(out: &mut String, text: &str, address: bool) {
    const START: &str = "=?UTF-8?q?";
    let mut line_len = last_line_len(out) + START.len();
    out.push_str(START);
    for c in text.chars() {
        let mut buffer = [0; 4];
        let bytes = c.encode_utf8(&mut buffer).as_bytes();
        // A character of several bytes starts with one outside printable ASCII.
        let special = is_encoded_special(bytes[0], address);
        let encoded_len = if special { 3 * bytes.len() } else { 1 };
        if line_len + encoded_len + "?=".len() > MAX_ENCODED_LINE {
            out.push_str("?=\n ");
            out.push_str(START);
            line_len = 1 + START.len();
        }
        if special {
            for byte in bytes {
                out.push_str(&format!("={byte:02X}"));
            }
        } else {
            out.push(c);
        }
        line_len += encoded_len;
    }
    out.push_str("?=");
}

/// Appends the ASCII `text`, breaking lines at whitespace to keep them within 78 columns and
/// indenting each new line by one space (git's `strbuf_add_wrapped_text` with the columns
/// `out`'s last line already takes, indent 1, width 78). `text` holds no ESC (that takes the
/// encoded route), so git's skipping of colour escapes never applies.
fn add_wrapped(out: &mut String, text: &str) {
    let bytes = text.as_bytes();
    let is_space = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r');
    let mut bol = 0;
    let mut pos = 0;
    let mut width = last_line_len(out) as i64;
    let mut space = Some(0);
    let mut indent = 0;
    loop {
        let at_end = pos == bytes.len();
        if at_end || is_space(bytes[pos]) {
            if width <= MAX_LINE as i64 || space.is_none() {
                if at_end && pos == bol {
                    return;
                }
                let start = match space {
                    Some(at) => at,
                    None => {
                        out.push_str(&" ".repeat(indent));
                        bol
                    }
                };
                out.push_str(&text[start..pos]);
                if at_end {
                    return;
                }
                space = Some(pos);
                if bytes[pos] == b'\t' {
                    width |= 0x07;
                }
                width += 1;
                pos += 1;
            } else {
                out.push('\n');
                let at = space.unwrap_or(bol);
                bol = at + usize::from(is_space(bytes[at]));
                pos = bol;
                space = None;
                indent = 1;
                width = 1;
            }
            continue;
        }
        // git's `utf8_width` gives a control character -1 columns.
        width += if bytes[pos].is_ascii_control() { -1 } else { 1 };
        pos += 1;
    }
}

/// The subject without the leading `[PATCH …]` groups `git format-patch` adds.
fn strip_prefix(subject: &str) -> String {
    let mut rest = subject.trim();
    while let Some(after) = rest.strip_prefix('[') {
        match after.find(']') {
            Some(end) => rest = after[end + 1..].trim_start(),
            None => break,
        }
    }
    rest.to_string()
}

/// Decodes RFC 2047 encoded words (`=?UTF-8?q?…?=`, `=?UTF-8?b?…?=`); whitespace between two
/// encoded words is dropped. Anything that doesn't decode is kept as it is.
fn decode_words(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    let mut after_word = false;
    while !rest.is_empty() {
        let Some(start) = rest.find("=?") else {
            out.push_str(rest);
            break;
        };
        let (before, word_start) = rest.split_at(start);
        let decoded = encoded_word(word_start);
        match decoded {
            Some((text, used)) => {
                if !(after_word && before.trim().is_empty()) {
                    out.push_str(before);
                }
                out.push_str(&text);
                rest = &word_start[used..];
                after_word = true;
            }
            None => {
                out.push_str(before);
                out.push_str("=?");
                rest = &word_start[2..];
                after_word = false;
            }
        }
    }
    out
}

/// The text of the encoded word at the start of `s` and how many bytes it took.
fn encoded_word(s: &str) -> Option<(String, usize)> {
    let inner = s.strip_prefix("=?")?;
    let (charset, inner) = inner.split_once('?')?;
    let (encoding, inner) = inner.split_once('?')?;
    let end = inner.find("?=")?;
    let payload = &inner[..end];
    let used = 2 + charset.len() + 1 + encoding.len() + 1 + end + 2;
    let bytes = match encoding {
        "Q" | "q" => decode_q(payload)?,
        "B" | "b" => decode_base64(payload)?,
        _ => return None,
    };
    let charset = charset.split('*').next().unwrap_or(charset);
    let text =
        if charset.eq_ignore_ascii_case("iso-8859-1") || charset.eq_ignore_ascii_case("latin1") {
            bytes.iter().map(|&b| char::from(b)).collect()
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        };
    Some((text, used))
}

fn decode_q(payload: &str) -> Option<Vec<u8>> {
    let bytes = payload.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'_' => out.push(b' '),
            b'=' => {
                let hex = payload.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            other => out.push(other),
        }
        i += 1;
    }
    Some(out)
}

fn decode_base64(payload: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in payload.bytes().filter(|&c| c != b'=') {
        buffer = (buffer << 6) | value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// An RFC 2822 date (`Tue, 10 Nov 2026 12:34:56 +0100`): seconds since the epoch and the
/// offset in minutes.
fn parse_date(value: &str) -> Option<(i64, i32)> {
    let value = match value.split_once(',') {
        Some((_, rest)) => rest,
        None => value,
    };
    let mut parts = value.split_whitespace();
    let day: i64 = parts.next()?.parse().ok()?;
    let month = parts.next()?.to_ascii_lowercase();
    let month = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .position(|m| month.starts_with(m))? as i64
        + 1;
    let year: i64 = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next().map_or(Some(0), |s| s.parse().ok())?;
    let zone = parts.next().unwrap_or("+0000");
    let (sign, digits) = match zone.as_bytes().first()? {
        b'+' => (1, &zone[1..]),
        b'-' => (-1, &zone[1..]),
        _ => (1, "0000"),
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let offset =
        sign * (digits[..2].parse::<i32>().ok()? * 60 + digits[2..].parse::<i32>().ok()?);
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let local = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    Some((local - i64::from(offset) * 60, offset))
}

/// Days from 1970-01-01 to the given date in the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_format_patch_mail() {
        let mail = parse(
            b"From 1234567890123456789012345678901234567890 Mon Sep 17 00:00:00 2001\n\
              From: Ada Lovelace <ada@example.com>\n\
              Date: Tue, 10 Nov 2026 12:34:56 +0100\n\
              Subject: [PATCH 2/3] Fix the\n thing\n\
              \n\
              Longer text.\n\
              \n\
              Second paragraph.\n\
              ---\n f | 1 +\n\ndiff --git a/f b/f\n",
        )
        .unwrap();
        assert_eq!(mail.author_name, "Ada Lovelace");
        assert_eq!(mail.author_email, "ada@example.com");
        assert_eq!(mail.subject, "Fix the thing");
        assert_eq!(mail.body, "Longer text.\n\nSecond paragraph.");
        assert_eq!(mail.time, Some((1_794_310_496, 60)));
        assert_eq!(
            mail.message(),
            "Fix the thing\n\nLonger text.\n\nSecond paragraph.\n"
        );
    }

    #[test]
    fn a_plain_diff_is_not_a_mail() {
        assert_eq!(parse(b"diff --git a/f b/f\n--- a/f\n+++ b/f\n"), None);
        assert_eq!(parse(b"Subject: no author\n\nbody\n"), None);
    }

    #[test]
    fn decodes_encoded_words() {
        assert_eq!(
            decode_words("=?UTF-8?q?J=C3=BCrgen_M?= =?UTF-8?q?=C3=BCller?= <j@x>"),
            "Jürgen Müller <j@x>"
        );
        assert_eq!(decode_words("=?utf-8?b?SsO8cmdlbg==?="), "Jürgen");
        assert_eq!(decode_words("=?ISO-8859-1?Q?J=FCrgen?="), "Jürgen");
        assert_eq!(decode_words("plain =? text"), "plain =? text");
    }

    #[test]
    fn reads_addresses() {
        assert_eq!(
            parse_address("\"Doe, Jane\" <jane@x>"),
            Some(("Doe, Jane".into(), "jane@x".into()))
        );
        assert_eq!(
            parse_address("jane@x"),
            Some(("jane@x".into(), "jane@x".into()))
        );
        assert_eq!(parse_address("<>"), None);
    }

    /// The time of a mail whose `Date:` header is `date`.
    fn date_of(date: &str) -> Option<(i64, i32)> {
        let mail = format!("From: A <a@example.com>\nDate: {date}\nSubject: s\n\n---\n");
        parse(mail.as_bytes()).unwrap().time
    }

    #[test]
    fn reads_dates() {
        assert_eq!(date_of("Thu, 1 Jan 1970 00:00:00 +0000"), Some((0, 0)));
        assert_eq!(date_of("1 Jan 1970 01:00:00 -0130"), Some((9000, -90)));
        assert_eq!(date_of("not a date"), None);
        // git skips a time it can't read (`GIT_AUTHOR_DATE` gives `0 +0000` here).
        assert_eq!(date_of("Thu, 1 Jan 1970 25:00:00 +0000"), Some((0, 0)));
    }

    #[test]
    fn the_message_ends_where_git_s_patchbreak_ends_it() {
        for (line, ends) in [
            ("---", true),
            ("---  ", true),
            ("--- ", true),
            ("--- a/f", true),
            ("diff -u a/f b/f", true),
            ("diff --git a/f b/f", true),
            ("Index: f", true),
            ("---x", false),
            ("---  x", false),
            ("diff", false),
        ] {
            let mail = format!("From: A <a@x>\nSubject: s\n\nkeep\n{line}\nafter\n");
            let body = parse(mail.as_bytes()).unwrap().body;
            let expected = match ends {
                true => "keep".to_string(),
                false => format!("keep\n{line}\nafter"),
            };
            assert_eq!(body, expected, "{line:?}");
        }
    }

    #[test]
    fn in_body_headers_replace_the_mail_s_own() {
        let mail = parse(
            b"From: Sender <s@x>\n\
              Subject: [PATCH] sent\n\
              \n\
              From: Real <r@x>\n\
              Subject: [PATCH] real\n\tone\n\
              \n\
              text\n",
        )
        .unwrap();
        assert_eq!(
            (mail.author_name.as_str(), mail.author_email.as_str()),
            ("Real", "r@x")
        );
        assert_eq!(mail.subject, "real one");
        assert_eq!(mail.body, "text");

        // Without a blank line after them, the first other line starts the message.
        let mail = parse(b"From: S <s@x>\nSubject: s\n\nfrom:R <r@x>\ntext\n").unwrap();
        assert_eq!(mail.author_email, "r@x");
        assert_eq!(mail.body, "text");

        // A `[PATCH]` line is an in-body subject too.
        let mail = parse(b"From: S <s@x>\nSubject: s\n\n[PATCH] other\n\ntext\n").unwrap();
        assert_eq!(mail.subject, "other");
        assert_eq!(mail.body, "text");
    }

    #[test]
    fn each_in_body_header_is_read_once() {
        let mail =
            parse(b"From: S <s@x>\nSubject: s\n\nFrom: A <a@x>\nFrom: B <b@x>\n\ntext\n").unwrap();
        assert_eq!(mail.author_email, "a@x");
        assert_eq!(mail.body, "From: B <b@x>\n\ntext");
    }

    #[test]
    fn a_patch_line_replaces_the_in_body_subject_and_keeps_the_author() {
        let mail = parse(
            b"From: S <s@x>\nSubject: s\n\n\
              From: R <r@x>\n[PATCH]\n[PATCH] other\n\ntext\n",
        )
        .unwrap();
        assert_eq!(mail.author_email, "r@x");
        assert_eq!(mail.subject, "other");
        assert_eq!(mail.body, "text");
    }

    #[test]
    fn an_in_body_author_doesn_t_make_a_mail_of_a_text_without_one() {
        assert_eq!(parse(b"Subject: s\n\nFrom: A <a@x>\n\ntext\n"), None);
    }

    #[test]
    fn strips_the_patch_prefix() {
        assert_eq!(strip_prefix("[PATCH v2 1/2] [RFC] Do it"), "Do it");
        assert_eq!(strip_prefix("No prefix"), "No prefix");
    }
}
