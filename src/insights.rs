//! What an agent was used for: the report of `hermes insights`, as the push plugin
//! gives it, with the time that was really spent talking.

use std::rc::Rc;

use serde_json::Value;
use slint::{ComponentHandle, VecModel};

use crate::{
    app::Shared,
    client::{Command, encode},
    ui::{AppWindow, InsightLine, InsightStat},
};

/// Rows of a list; the rest is noise.
const TOP: usize = 8;

const HEADING: i32 = 0;
const BAR: i32 = 1;
const CHAT: i32 = 2;

fn compact(number: f64) -> String {
    match number {
        n if n >= 1e9 => format!("{:.1}B", n / 1e9),
        n if n >= 1e6 => format!("{:.1}M", n / 1e6),
        n if n >= 1e4 => format!("{:.1}K", n / 1e3),
        n => format!("{}", n.round()),
    }
}

fn hours(hours: f64) -> String {
    match hours {
        h if h <= 0.0 => "0 h".into(),
        h if h < 1.0 => format!("{} min", (h * 60.0).round()),
        h if h < 48.0 => format!("{h:.1} h"),
        h => format!("{:.1} days", h / 24.0),
    }
}

fn number(value: &Value, key: &str) -> f64 {
    value[key].as_f64().unwrap_or(0.0)
}

fn stats(report: &Value) -> Vec<InsightStat> {
    let all = &report["overview"];
    let stat = |label: &str, value: String, hint: String| InsightStat {
        label: label.into(),
        value: value.into(),
        hint: hint.into(),
    };
    let plain = |label: &str, key: &str| stat(label, compact(number(all, key)), String::new());
    let mut out = vec![
        plain("Chats", "total_sessions"),
        stat(
            "Messages",
            compact(number(all, "total_messages")),
            format!("{:.0} per chat", number(all, "avg_messages_per_session")),
        ),
        plain("Tool calls", "total_tool_calls"),
        stat("Time together", hours(number(all, "total_hours")), "while talking".into()),
        stat(
            "Tokens",
            compact(number(all, "total_tokens")),
            format!(
                "{} in, {} out",
                compact(number(all, "total_input_tokens")),
                compact(number(all, "total_output_tokens"))
            ),
        ),
        stat("Read from cache", compact(number(all, "total_cache_read_tokens")), "tokens".into()),
    ];
    let (paid, guess) = (number(all, "actual_cost"), number(all, "estimated_cost"));
    out.push(match (paid > 0.0, guess > 0.0) {
        (true, _) => stat("Cost", format!("${paid:.2}"), String::new()),
        (_, true) => stat("Cost", format!("${guess:.2}"), "estimated".into()),
        // Zero would claim it was free.
        _ => stat("Cost", "Unknown".into(), "no prices for these models".into()),
    });
    if let Some(first) = report["first_session_at"].as_f64()
        && let Some(at) = chrono::DateTime::from_timestamp(first as i64, 0)
    {
        let at = at.with_timezone(&chrono::Local);
        let days = (chrono::Local::now().date_naive() - at.date_naive()).num_days();
        out.push(stat("First chat", at.format("%-d %b %Y").to_string(), format!("{days} days ago")));
    }
    out
}

fn bars(out: &mut Vec<InsightLine>, title: &str, rows: &Value, name: &str, value: &str, unit: &str) {
    let mut rows: Vec<(&str, f64)> = rows
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some((row[name].as_str()?, number(row, value))))
        .filter(|(_, count)| *count > 0.0)
        .collect();
    if rows.is_empty() {
        return;
    }
    // Days keep their order.
    if name != "day" {
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        rows.truncate(TOP);
    }
    let most = rows.iter().map(|(_, count)| *count).fold(1.0, f64::max);
    out.push(InsightLine { kind: HEADING, label: title.into(), ..Default::default() });
    out.extend(rows.into_iter().map(|(label, count)| InsightLine {
        kind: BAR,
        label: label.into(),
        value: format!("{}{unit}", compact(count)).into(),
        share: (count / most) as f32,
        ..Default::default()
    }));
}

fn lines(report: &Value) -> Vec<InsightLine> {
    let mut out = Vec::new();
    bars(&mut out, "Models", &report["models"], "model", "total_tokens", " tokens");
    bars(&mut out, "Tools", &report["tools"], "tool", "count", "");
    bars(&mut out, "Skills", &report["skills"]["top_skills"], "skill", "total_count", "");
    bars(&mut out, "Where you talked", &report["platforms"], "platform", "messages", " messages");
    bars(&mut out, "Chats by weekday", &report["activity"]["by_day"], "day", "count", "");
    let notable: Vec<InsightLine> = report["top_sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(InsightLine {
                kind: CHAT,
                label: row["label"].as_str()?.into(),
                value: format!("{}, {}", row["value"].as_str()?, row["date"].as_str().unwrap_or("")).into(),
                ..Default::default()
            })
        })
        .collect();
    if !notable.is_empty() {
        out.push(InsightLine { kind: HEADING, label: "Records".into(), ..Default::default() });
        out.extend(notable);
    }
    out
}

/// Chats begun in each hour of the day, next to the busiest one.
fn day(report: &Value) -> Vec<f32> {
    let mut hours = [0.0; 24];
    for row in report["activity"]["by_hour"].as_array().into_iter().flatten() {
        if let Some(hour) = row["hour"].as_u64().and_then(|hour| hours.get_mut(hour as usize)) {
            *hour = number(row, "count") as f32;
        }
    }
    let most = hours.iter().copied().fold(0.0, f32::max);
    if most > 0.0 { hours.iter().map(|count| count / most).collect() } else { vec![] }
}

fn show(window: &AppWindow, report: &Value) {
    let empty = report["empty"] == true;
    let model = |lines| Rc::new(VecModel::from(lines)).into();
    window.set_insight_note(if empty { "Nothing happened in this time." } else { "" }.into());
    window.set_insight_stats(Rc::new(VecModel::from(if empty { vec![] } else { stats(report) })).into());
    window.set_insight_lines(model(if empty { vec![] } else { lines(report) }));
    window.set_insight_hours(Rc::new(VecModel::from(if empty { vec![] } else { day(report) })).into());
}

pub fn wire(window: &AppWindow, state: &Shared) {
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_insight_load(move || {
        let window = weak.unwrap();
        show(&window, &Value::Null);
        window.set_insight_stats(Default::default());
        window.set_insight_note("Loading…".into());
        let (name, days) = (window.get_insight_name(), window.get_insight_days());
        let state = shared.borrow();
        let agent = state.view.profiles.iter().find(|p| p.name == name.as_str());
        window.set_insight_label(agent.map_or(name.as_str(), |agent| &agent.label).into());
        let path = format!("/api/plugins/icyteru-push/insights?days={days}&profile={}", encode(&name));
        let weak = weak.clone();
        let done = move |answer: Result<Value, String>| {
            let _ = weak.upgrade_in_event_loop(move |window| {
                // Closed, or another one was asked for since.
                if window.get_insight_name() != name || window.get_insight_days() != days {
                    return;
                }
                match answer {
                    Ok(report) => show(&window, &report),
                    Err(error) => {
                        window.set_insight_note(format!("Could not read the insights: {error}").into())
                    }
                }
            });
        };
        if let Some(commands) = &state.commands {
            let _ = commands.send(Command::Read(path, Box::new(done)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_report_is_put_in_words() {
        let report = json!({
            "overview": { "total_sessions": 36, "total_messages": 447, "avg_messages_per_session": 12.4,
                "total_tokens": 5039073, "total_hours": 0.5, "actual_cost": 0.0, "estimated_cost": 0.0 },
            "models": [{ "model": "a", "total_tokens": 10 }, { "model": "b", "total_tokens": 40 }, { "model": "c", "total_tokens": 0 }],
            "activity": { "by_day": [{ "day": "Mon", "count": 1 }, { "day": "Tue", "count": 4 }],
                "by_hour": [{ "hour": 3, "count": 2 }, { "hour": 23, "count": 4 }] },
            "top_sessions": [{ "label": "Most messages", "session_id": "x", "value": "57 msgs", "date": "Dec 08" }],
        });
        let seen = stats(&report);
        let of = |label: &str| seen.iter().find(|s| s.label == label).unwrap().value.to_string();
        assert_eq!(
            (of("Tokens"), of("Time together"), of("Cost")),
            ("5.0M".into(), "30 min".into(), "Unknown".into())
        );
        let lines = lines(&report);
        let seen: Vec<_> = lines.iter().map(|l| (l.kind, l.label.as_str(), l.share)).collect();
        assert_eq!(seen[..3], [(HEADING, "Models", 0.0), (BAR, "b", 1.0), (BAR, "a", 0.25)]);
        assert_eq!(seen[4..6], [(BAR, "Mon", 0.25), (BAR, "Tue", 1.0)]);
        assert_eq!(lines.last().unwrap().value, "57 msgs, Dec 08");
        let day = day(&report);
        assert_eq!((day.len(), day[3], day[23]), (24, 0.5, 1.0));
        assert!(super::day(&json!({})).is_empty());
    }
}
