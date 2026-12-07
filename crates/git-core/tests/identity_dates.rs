//! `GIT_AUTHOR_DATE` and `GIT_COMMITTER_DATE` in the commits Browsitory writes (#1337), in each
//! format git's `parse_date` reads, compared with the git CLI. The variables are this process's
//! own, so this binary holds a single test that sets them one case after the other.

mod common;

use common::{commit_all, init_repo, write_file};
use git_core::hooks::HookOptions;

const VARIABLES: [&str; 2] = ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"];

/// git's raw date: seconds since the epoch and `+hhmm`.
fn raw(time: git2::Time) -> String {
    let offset = time.offset_minutes();
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.abs();
    format!(
        "{} {sign}{:02}{:02}",
        time.seconds(),
        offset / 60,
        offset % 60
    )
}

/// Author and committer date of a commit made by Browsitory and by git under `env`; `None` when
/// one refused to commit.
type Dates = Option<(String, String)>;

fn both(env: &[(&str, &str)]) -> (Dates, Dates) {
    let (dir, mut repo) = init_repo();
    write_file(dir.path(), "base.txt", "base\n");
    commit_all(&repo, "base");
    for name in VARIABLES {
        std::env::remove_var(name);
    }
    for (name, value) in env {
        std::env::set_var(name, value);
    }
    let ours = git_core::commit::commit_with_options(
        &mut repo,
        "ours",
        common::allow_empty(),
        HookOptions::default(),
    );
    for name in VARIABLES {
        std::env::remove_var(name);
    }
    let ours = ours.ok().map(|id| {
        let commit = repo.find_commit(git2::Oid::from_str(&id).unwrap()).unwrap();
        let dates = (raw(commit.author().when()), raw(commit.committer().when()));
        dates
    });
    let mut command = test_support::git_command(dir.path());
    command.args(["commit", "--allow-empty", "-q", "-m", "git"]);
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command.output().unwrap();
    let theirs = output.status.success().then(|| {
        let log = test_support::git(
            dir.path(),
            &["log", "-1", "--format=%ad%n%cd", "--date=raw"],
        );
        let text = String::from_utf8(log.stdout).unwrap();
        let (author, committer) = text.trim_end().split_once('\n').unwrap();
        (author.to_string(), committer.to_string())
    });
    (ours, theirs)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[test]
fn date_variables_date_the_commit_as_in_git() {
    if !test_support::require_tool("git") {
        return;
    }
    // A zone with summer time that needs no zone database, so dates without an offset are
    // read in local time on every Unix runner. The git CLI below inherits it.
    #[cfg(unix)]
    std::env::set_var("TZ", "CET-1CEST,M3.5.0,M10.5.0/3");

    // The two variables apply each to its own role.
    let (ours, git) = both(&[
        ("GIT_AUTHOR_DATE", "1234567890 +0100"),
        ("GIT_COMMITTER_DATE", "@1300000000 -0530"),
    ]);
    assert_eq!(
        ours,
        Some((
            "1234567890 +0100".to_string(),
            "1300000000 -0530".to_string()
        ))
    );
    assert_eq!(ours, git);

    // Only one set: the other role is dated now.
    let (ours, _) = both(&[("GIT_AUTHOR_DATE", "Thu, 07 Apr 2005 22:13:13 +0200")]);
    let (author, committer) = ours.expect("commit with GIT_AUTHOR_DATE");
    assert_eq!(author, "1112904793 +0200");
    let committer_seconds: i64 = committer.split(' ').next().unwrap().parse().unwrap();
    assert!((now() - committer_seconds).abs() < 120, "{committer}");

    // An empty variable means now, as in git.
    let (ours, git) = both(&[("GIT_AUTHOR_DATE", ""), ("GIT_COMMITTER_DATE", "")]);
    let (author, _) = ours.expect("commit with empty date variables");
    let author_seconds: i64 = author.split(' ').next().unwrap().parse().unwrap();
    assert!((now() - author_seconds).abs() < 120, "{author}");
    assert!(git.is_some());

    // Each format git reads, and some it refuses: same date, or both refuse.
    for date in [
        "1234567890 +0100",
        "1234567890 -0000",
        "@1234567890 +0100",
        "@1234567890",
        "@0 +0000",
        "Thu, 07 Apr 2005 22:13:13 +0200",
        "Thu, 7 Apr 2005 22:13:13 -0700",
        "Thu Apr 7 22:13:13 2005 +0200",
        "Thu Apr 7 22:13:13 2005",
        "Apr 7 2005 10:13:13 PM EST",
        "7 April 2005 22:13 CEST",
        "2005-04-07T22:13:13",
        "2005-01-07T22:13:13",
        "2005-04-07 22:13:13",
        "2005-04-07T22:13:13Z",
        "2005-04-07T22:13:13+02:00",
        "2005-04-07T22:13:13.019-0130",
        "2005-04-07 22:13:13 +0200",
        "2005.04.07 22:13:13 +0000",
        "04/07/2005 22:13:13 +0000",
        "07.04.2005 22:13:13 +0000",
        "20050407T221313Z",
        "20050407 221313 +0100",
        "2005-04-07",
        "22:13:13",
        "not a date",
        "1234567890",
        "2105-04-07 22:13:13 +0000",
        "1969-12-31 23:59:59 +0000",
        // More than ten days ahead: refused only in the orders without the year first.
        "2027-06-01 12:00:00 +0000",
        "06/01/2027 12:00:00 +0000",
        // Zone names, numeric zones and the order between them.
        "Thu, 07 Apr 2005 22:13:13 GMT",
        "Thu, 07 Apr 2005 22:13:13 UTC",
        "Thu, 07 Apr 2005 22:13:13 PST",
        "Thu, 07 Apr 2005 22:13:13 PDT",
        "Thu, 07 Apr 2005 22:13:13 BST",
        "Thu, 07 Apr 2005 22:13:13 NZDT",
        "Thu, 07 Apr 2005 22:13:13 IDLW",
        "Thu, 07 Apr 2005 22:13:13 NT",
        "Thu, 07 Apr 2005 22:13:13 EST +0100",
        "Thu, 07 Apr 2005 22:13:13 +0100 EST",
        "2005-04-07 22:13:13 +05:45",
        "2005-04-07 22:13:13 -00:30",
        "2005-04-07 22:13:13 -1200",
        "2005-04-07 22:13:13 +1400",
        "2005-04-07 22:13:13 +2400",
        "2005-04-07 22:13:13 +12",
        "2005-04-07 22:13:13 +123",
        "2005-04-07 22:13:13 +05:7",
        "2005-04-07 22:13:13 0100",
        "2005-04-07 22:13:13 1900",
        "2005-07-07T22:13:13",
        // AM and PM, hour 24, a leap second, no seconds.
        "Apr 7 2005 12:30:00 AM +0000",
        "Apr 7 2005 12:30:00 PM +0000",
        "Apr 7 2005 1:30:00 PM +0000",
        "Apr 7 2005 1:30:00 am +0000",
        "2005-04-07 24:00:00 +0000",
        "2005-04-07 23:59:60 +0000",
        "2005-04-07 23:60:00 +0000",
        "2005-04-07T22:13",
        // Day, month and year orders, two-digit years.
        "07 Apr 05 22:13:13 +0000",
        "Apr 7 99 22:13:13 +0000",
        "Apr 7 69 22:13:13 +0000",
        "Apr 7 37 22:13:13 +0000",
        "7.4.05 22:13:13 +0000",
        "4/7/05 22:13:13 +0000",
        "13/7/2005 22:13:13 +0000",
        "7.13.2005 22:13:13 +0000",
        "2005/04/07 22:13:13 +0000",
        "2005-13-04 22:13:13 +0000",
        "2005-04-32 22:13:13 +0000",
        "2005-00-07 22:13:13 +0000",
        "Thursday, April 7, 2005 22:13:13 +0000",
        "Sept 7 2005 22:13:13 +0000",
        "Ju 7 2005 22:13:13 +0000",
        "xyz 2005-04-07 22:13:13 +0000",
        "Apr 7 22:13:13 2005 +0000",
        "Feb 29 2004 12:00:00 +0000",
        "Feb 29 2005 12:00:00 +0000",
        "Mar 1 2004 12:00:00 +0000",
        "Dec 31 2099 23:59:59 +0000",
        "Jan 1 2100 00:00:00 +0000",
        "Jan 1 1970 00:00:00 +0100",
        // Compact forms and seconds since the epoch.
        "20050407",
        "20050407 221313.123 +0000",
        "20050407T2213 +0000",
        "20050407T22 +0000",
        "20050407T1300 +0000",
        "20050407T2 +0000",
        "20050407T2213.5 +0000",
        "xT2213 Apr 7 2005 +0000",
        "Apr 7 2005 10:00:00 T22 +0000",
        "221313 20050407 +0000",
        "100000000 +0000",
        "99999999 +0000",
        "99999999999 +0000",
        "1112911993.5 +0000",
        "2005-04-07 1112911993 +0000",
        "@1112911993 +0200 extra",
        "@1112911993 +02000",
        "@1112911993 0200",
        "@-5 +0000",
        "@x",
        "12/20/2026 12:00:00 +0000",
        "2026-12-20 12:00:00 +0000",
        "20.12.2026 12:00:00 +0000",
    ] {
        let (ours, git) = both(&[("GIT_AUTHOR_DATE", date), ("GIT_COMMITTER_DATE", date)]);
        assert_eq!(ours, git, "GIT_AUTHOR_DATE/GIT_COMMITTER_DATE={date:?}");
    }
}
