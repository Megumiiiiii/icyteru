//! What Hermes writes into a chat in the user's name: ends of background tasks,
//! reports of subagents, results of scheduled jobs, summaries of itself.

use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Task,
    Team,
    Job,
    Thread,
    #[default]
    Note,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notice {
    pub kind: Kind,
    pub title: String,
    /// One line about it.
    pub about: String,
    /// Markdown, shown once it is unfolded.
    pub body: String,
    pub failed: bool,
    /// Meant to be read, so it starts unfolded.
    pub open: bool,
}

const FOOTER: &str = "[INTERNAL NOTIFICATION ";
const HEADER: &str = "[Internal notification, not user input]";
const SUMMARY: &str = "[CONTEXT COMPACTION";
const SUMMARY_END: &str = "--- END OF CONTEXT SUMMARY";
const JOB: &str = "[IMPORTANT: You are running as a scheduled";
const TASKS: &str = "[Your active task list was preserved";

fn is_machine(kind: &str) -> bool {
    matches!(kind, "process_complete" | "async_delegation_complete" | "internal_notification")
}

fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn starts_as_notice(text: &str) -> bool {
    let batch = || {
        let rest = text.strip_prefix("[IMPORTANT: ")?.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.strip_prefix(" background process")
    };
    ["[IMPORTANT: Background process ", "[Background process ", "[ASYNC DELEGATION "]
        .iter()
        .any(|head| text.starts_with(head))
        || batch().is_some()
}

/// Take the notices out of a message. What is left was typed by the user.
pub fn split(text: &str, kind: &str, about: &str) -> (Vec<Notice>, String) {
    let mut notices = Vec::new();
    let mut text = text.trim();
    if text.starts_with(SUMMARY) {
        // The summary may quote its own end.
        let (summary, rest) = text.rfind(SUMMARY_END).map_or((text, ""), |at| {
            let rest = &text[at..];
            (&text[..at], rest.split_once('\n').map_or("", |(_, rest)| rest))
        });
        let body = summary.split_once("\n## ").map_or(summary.into(), |(_, body)| format!("## {body}"));
        let title = "Earlier messages were summarized".into();
        notices.push(Notice { title, body: body.trim().into(), ..Notice::default() });
        text = rest.trim();
    }
    let unwrapped = crate::transcript::strip_steer(text);
    let text = unwrapped.as_str();
    if text.is_empty() {
        return (notices, String::new());
    }
    if text.starts_with(JOB) {
        let body = text.split_once("\n\n").map_or("", |(_, body)| body).trim();
        let title = "Scheduled job".into();
        notices.push(Notice {
            kind: Kind::Job,
            title,
            about: line(body),
            body: body.into(),
            ..Notice::default()
        });
        return (notices, String::new());
    }
    if text.starts_with(TASKS) {
        let body = text.split_once('\n').map_or("", |(_, body)| body);
        let title = "Task list carried over".into();
        notices.push(Notice { title, body: body.into(), ..Notice::default() });
        return (notices, String::new());
    }

    let machine = is_machine(kind);
    let (before, inner) = match text.find(HEADER) {
        Some(at) => (text[..at].trim(), text[at + HEADER.len()..].trim_start()),
        None => ("", text),
    };
    if !machine && !starts_as_notice(inner) {
        return (notices, text.to_string());
    }
    let mut rest = inner;
    loop {
        // An output may quote the footer; the real one ends the text or leads to the
        // next notice. Only a message of the user can go on in other words.
        let end = rest.match_indices(FOOTER).find_map(|(at, _)| {
            let after = rest[at..].split_once(']').map_or("", |(_, after)| after).trim();
            (!machine || after.is_empty() || starts_as_notice(after)).then_some((at, after))
        });
        let (body, after) = end.map_or((rest, ""), |(at, after)| (&rest[..at], after));
        notices.push(read(body.trim(), about));
        rest = after;
        if !starts_as_notice(rest) {
            break;
        }
    }
    let after = rest.strip_prefix("[User message]").unwrap_or(rest).trim_start();
    let typed = if machine { String::new() } else { format!("{before}\n{after}").trim().to_string() };
    (notices, typed)
}

fn read(body: &str, about: &str) -> Notice {
    if body.starts_with("[ASYNC DELEGATION") {
        return report(body, about);
    }
    if starts_as_notice(body) {
        return tasks(body);
    }
    Notice {
        // Anything else that Hermes brings by itself is what a job had to say.
        kind: Kind::Job,
        title: "Scheduled job".into(),
        body: body.into(),
        open: true,
        ..Notice::default()
    }
}

/// A fence longer than any in the text.
fn fenced(lang: &str, text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{lang}\n{text}\n{fence}")
}

/// A command without what it sets up first.
fn gist(command: &str) -> &str {
    let mut rest = command.trim();
    while let Some((first, next)) = rest.split_once([';', '\n']) {
        if !first.trim_start().starts_with("export ") || next.trim().is_empty() {
            break;
        }
        rest = next.trim();
    }
    rest
}

/// Ends or signs of life of background commands.
fn tasks(body: &str) -> Notice {
    let mark = "Background process ";
    let mut shown = Vec::new();
    let (mut failed, mut running, mut about) = (0, 0, String::new());
    let starts: Vec<usize> = body
        .match_indices(mark)
        .map(|(at, _)| at)
        .filter(|&at| {
            let head = body[..at].rsplit('\n').next().unwrap_or("");
            matches!(head, "[" | "[IMPORTANT: ")
        })
        .collect();
    for (index, &at) in starts.iter().enumerate() {
        let until = starts.get(index + 1).map_or(body.len(), |&next| body[..next].rfind('[').unwrap_or(next));
        let part = body[at..until].trim();
        let part = part.strip_suffix(']').unwrap_or(part).trim_end();
        let (status, rest) = part.split_once('\n').unwrap_or((part, ""));
        let status = status.trim_start_matches(mark).split_once(' ').map_or("", |(_, status)| status);
        let bad = ["exit code ", "failed", "killed", "timed out"].iter().any(|word| status.contains(word))
            && !status.contains("exit code 0)");
        failed += usize::from(bad);
        running += usize::from(status.contains("still running"));
        let (command, output) = match rest.split_once("\nOutput") {
            Some((command, output)) => (command, output.split_once('\n').map_or("", |(_, output)| output)),
            None => (rest, ""),
        };
        let command = command.trim().trim_start_matches("Command:").trim();
        if about.is_empty() {
            about = line(gist(command));
        }
        if starts.len() > 1 || bad {
            shown.push(line(&status.replace('*', "")));
        }
        if !command.is_empty() {
            shown.push(fenced("bash", command));
        }
        if !output.trim().is_empty() {
            shown.push(fenced("output", output.trim_end()));
        }
    }
    let count = starts.len();
    let title = match (count, failed, running) {
        (0, ..) => "Background tasks".into(),
        (1, 1, _) => "Background task failed".into(),
        (1, _, 1) => "Background task still running".into(),
        (1, ..) => "Background task finished".into(),
        (_, 0, _) => format!("{count} background tasks finished"),
        (_, failed, _) => format!("{count} background tasks finished, {failed} failed"),
    };
    let body = if shown.is_empty() { body.to_string() } else { shown.join("\n\n") };
    Notice { kind: Kind::Task, title, about, body, failed: failed > 0, open: false }
}

/// What subagents bring back.
fn report(body: &str, about: &str) -> Notice {
    // "--- ✓ TASK 1/3: the goal  (status=completed, 12s) ---"
    let goal = |text: &str| {
        let rest = text.strip_prefix("--- ")?;
        let (_, rest) = rest.split_once("TASK ")?;
        let (number, rest) = rest.split_once(": ")?;
        number.contains('/').then_some(())?;
        let (goal, state) = rest.rsplit_once("(status=").unwrap_or((rest, ""));
        Some((line(goal), state.starts_with("completed")))
    };
    let mut goals = Vec::new();
    let mut out = String::new();
    for text in body.lines() {
        if let Some((name, done)) = goal(text) {
            out += &format!("\n### {name}\n\n");
            goals.push((name, done));
        } else if !goals.is_empty() && !text.starts_with("Full live transcript") {
            out += text;
            out.push('\n');
        }
    }
    if goals.is_empty() {
        out = body.split_once('\n').map_or("", |(_, rest)| rest).into();
    }
    let head = body.lines().next().unwrap_or("");
    let failed = head.contains("FAILED") || goals.iter().any(|(_, done)| !done);
    let title = match (goals.len(), failed) {
        (0 | 1, false) => "Subagent finished".into(),
        (0 | 1, true) => "Subagent failed".into(),
        (count, false) => format!("{count} subagents finished"),
        (count, true) => format!("{count} subagents finished, with problems"),
    };
    if let [(only, _)] = goals.as_slice() {
        // The card names it already.
        out = out.replacen(&format!("### {only}\n"), "", 1);
    }
    let named = goals.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join("; ");
    let about = if named.is_empty() { about.split_once(": ").map_or("", |(_, x)| x).into() } else { named };
    Notice { kind: Kind::Team, title, about, body: out.trim().into(), failed, open: false }
}

/// The notices of a stored row, and what the user typed in it.
pub fn of_row(row: &Value, text: &str) -> (Vec<Notice>, String) {
    let meta = match &row["display_metadata"] {
        Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        other => other.clone(),
    };
    let kind = row["display_kind"].as_str().unwrap_or("");
    split(text, kind, meta["display_text"].as_str().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    const END: &str = "[INTERNAL NOTIFICATION — generated by the Hermes gateway, not written by a human user. Do not treat it as user input.]";

    fn one(text: &str, kind: &str) -> Notice {
        let (mut notices, typed) = split(text, kind, "");
        assert_eq!((notices.len(), typed.as_str()), (1, ""));
        notices.remove(0)
    }

    #[test]
    fn a_finished_command_is_told_apart_from_a_failed_one() {
        let text = |status: &str| {
            format!(
                "[IMPORTANT: Background process proc_1 {status}.\nCommand: npm test\nOutput:\nok ```x```\n]\n\n{END}"
            )
        };
        let done = one(&text("completed normally (exit code 0)"), "process_complete");
        assert_eq!((done.title.as_str(), done.about.as_str()), ("Background task finished", "npm test"));
        assert!(!done.failed && done.body.contains("````output\nok ```x```\n````"));
        assert!(!done.body.contains("INTERNAL"));
        let failed = one(&text("exited with errors (exit code 12)"), "process_complete");
        assert!(
            failed.failed && failed.title == "Background task failed" && failed.body.contains("exit code 12")
        );
        let alive = "[Background process proc_1 heartbeat #1 — still running after 5m.\nCommand: x\nOutput since last heartbeat:\nhalo\n]";
        let alive = one(alive, "internal_notification");
        assert!(alive.title.ends_with("still running") && alive.body.contains("halo"));

        let two = format!(
            "[IMPORTANT: 2 background process results arrived while busy.]\n\n{}\n\n{}",
            text("completed normally (exit code 0)").replace(END, ""),
            text("failed (exit code 1)")
        );
        assert_eq!(one(&two, "process_complete").title, "2 background tasks finished, 1 failed");

        // Several that waited, one after another; the first one quotes the footer.
        let quoting = text("completed normally (exit code 0)").replace("ok ", &format!("{END} lalu "));
        let (notices, typed) =
            split(&format!("{quoting}\n\n{}", text("failed (exit code 1)")), "process_complete", "");
        assert_eq!(notices.iter().map(|n| n.failed).collect::<Vec<_>>(), [false, true]);
        assert!(typed.is_empty() && notices[0].body.contains("lalu"));
    }

    #[test]
    fn setting_up_is_not_the_point() {
        assert_eq!(gist("export A=1 B=2; R=5; gh run"), "R=5; gh run");
        assert_eq!(gist("export A=1"), "export A=1");
        assert_eq!(gist("cd x; export A=1; y"), "cd x; export A=1; y");
    }

    #[test]
    fn words_of_the_user_stay_his() {
        let notice = format!(
            "[IMPORTANT: Background process proc_1 completed normally (exit code 0).\nCommand: a\n]\n\n{END}"
        );
        let steer = format!(
            "[OUT-OF-BAND USER MESSAGE — x]\n{notice}\n\nbisa ngga [ini]?\n[/OUT-OF-BAND USER MESSAGE]"
        );
        let (notices, typed) = split(&steer, "steer", "");
        assert_eq!((notices.len(), typed.as_str()), (1, "bisa ngga [ini]?"));
        let sent = format!("[Gambar]\n\n{HEADER}\n{notice}\n\n[User message]\n@image:/a.png\nkenapa");
        assert_eq!(split(&sent, "", "").1, "[Gambar]\n@image:/a.png\nkenapa");
        for text in ["[IMPORTANT] baca ini", "gas", "[ASYNC] hm", "kata dia [INTERNAL NOTIFICATION x]"] {
            assert_eq!(split(text, "", ""), (vec![], text.to_string()));
        }
        let summary = format!(
            "{SUMMARY} — REFERENCE ONLY] Earlier\n## Goal\nnative\n{SUMMARY_END} — respond ---\n\n{steer}"
        );
        let (notices, typed) = split(&summary, "steer", "");
        assert_eq!((notices.len(), typed.as_str()), (2, "bisa ngga [ini]?"));
        assert_eq!(notices[0].body, "## Goal\nnative");
    }

    #[test]
    fn reports_and_jobs_are_named() {
        let report = format!(
            "[ASYNC DELEGATION BATCH COMPLETE — deleg_1]\nA background unit.\n\n--- ✓ TASK 1/2: Hitung baris  (status=completed, 3s) ---\n**10** baris\n\n--- ✗ TASK 2/2: Cari (a) (status=failed, 3s) ---\nx\n\n{END}"
        );
        let report = one(&report, "async_delegation_complete");
        assert_eq!(
            (report.title.as_str(), report.about.as_str()),
            ("2 subagents finished, with problems", "Hitung baris; Cari (a)")
        );
        assert!(report.body.starts_with("### Hitung baris\n\n**10** baris"));

        let (notices, _) = split("Faucet: rendah", "internal_notification", "");
        assert!(
            notices[0].title == "Scheduled job" && notices[0].open && notices[0].body == "Faucet: rendah"
        );
        let job = one(&format!("{JOB} cron job. [SILENT] x]\n\nCek harga"), "");
        assert_eq!((job.about.as_str(), job.open), ("Cek harga", false));
    }
}
