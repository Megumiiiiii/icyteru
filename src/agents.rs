//! Work that goes on beside a turn: background commands and delegated subagents.

use serde_json::Value;

use crate::transcript::{Tool, is_delegate};

/// 0 waiting, 1 running, 2 done, 3 failed; also used by the todo card.
pub type State = i32;
pub const RUNNING: State = 1;
pub const DONE: State = 2;
pub const FAILED: State = 3;

fn text(value: &Value, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|key| value[*key].as_str())
        .map(str::trim)
        .find(|t| !t.is_empty())
        .unwrap_or("")
        .into()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

/// A background command of the open chat.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: String,
    pub command: String,
    pub state: State,
    pub note: String,
    /// Last line it printed.
    pub detail: String,
    /// The last few lines it printed.
    pub output: String,
    pub exit: Option<i64>,
    pub started: f64,
    /// 0 while running, and on gateways that do not say.
    pub ended: f64,
}

pub fn tasks_from(body: &Value) -> Vec<Task> {
    let rows = list(body, "processes").iter().filter_map(|row| {
        let id = text(row, &["session_id"]);
        let status = text(row, &["status"]).to_lowercase();
        let exit = row["exit_code"].as_i64();
        let any = |words: &[&str]| words.iter().any(|word| status.contains(word));
        let state = if status.is_empty() || any(&["running", "started", "queued", "pending"]) {
            RUNNING
        } else if exit.is_some_and(|code| code != 0)
            || any(&["fail", "error", "kill", "crash", "timeout", "abort"])
        {
            FAILED
        } else {
            DONE
        };
        let output = text(row, &["output_preview", "output_tail"]);
        let lines: Vec<&str> = output.lines().map(str::trim_end).filter(|line| !line.is_empty()).collect();
        let last = lines.last().map_or("", |line| line.trim());
        Some(Task {
            command: text(row, &["command"]),
            state,
            note: match (state, exit) {
                (RUNNING, _) => {
                    row["pid"].as_i64().map_or("Running".into(), |pid| format!("Running, PID {pid}"))
                }
                (FAILED, Some(code)) => format!("Failed, exit code {code}"),
                (FAILED, None) => "Failed".into(),
                _ => "Completed".into(),
            },
            detail: last.chars().take(220).collect(),
            output: lines[lines.len().saturating_sub(8)..].join("\n"),
            exit,
            ended: row["exited_at"].as_f64().unwrap_or(0.0),
            started: row["started_epoch"].as_f64().unwrap_or(0.0),
            id,
        })
        .filter(|task| !task.id.is_empty())
    });
    rows.collect()
}

/// A subagent the gateway reports as working right now.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveAgent {
    pub id: String,
    pub goal: String,
    pub child: String,
    pub model: String,
    pub last_tool: String,
    pub tools: i64,
    pub started: f64,
    pub running: bool,
}

pub fn live_from(body: &Value) -> Vec<LiveAgent> {
    let rows = list(body, "subagents").iter().map(|row| LiveAgent {
        id: text(row, &["subagent_id"]),
        goal: text(row, &["goal"]),
        child: text(row, &["child_session_id"]),
        model: text(row, &["model"]),
        last_tool: text(row, &["last_tool"]),
        tools: row["tool_count"].as_i64().unwrap_or(0),
        started: row["started_at"].as_f64().unwrap_or(0.0),
        running: !is_over(&text(row, &["status"])),
    });
    rows.filter(|agent| !agent.id.is_empty()).collect()
}

/// The stored chat of a subagent, which holds its whole work.
#[derive(Clone, Debug, PartialEq)]
pub struct Child {
    pub id: String,
    pub goal: String,
    pub started: f64,
}

pub fn children_from(body: &Value) -> Vec<Child> {
    let rows = list(body, "subagents").iter().map(|row| Child {
        id: text(row, &["id"]),
        goal: text(row, &["title"]),
        started: row["started_at"].as_f64().unwrap_or(0.0),
    });
    rows.filter(|child| !child.id.is_empty()).collect()
}

fn is_over(status: &str) -> bool {
    let words = [
        "completed",
        "failed",
        "timed_out",
        "timeout",
        "cancelled",
        "canceled",
        "error",
        "stopped",
        "interrupted",
    ];
    words.contains(&status.to_lowercase().as_str())
}

/// One subagent of a turn, put together from its call, the live list and the store.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agent {
    pub id: String,
    pub goal: String,
    pub state: State,
    /// What it is doing, or how it ended.
    pub note: String,
    pub child: String,
    pub model: String,
    pub tools: i64,
    pub summary: String,
    pub started: f64,
    pub seconds: f64,
}

/// Titles are cut off, so goals are compared by their beginning.
fn goal_key(goal: &str) -> String {
    let goal = goal.to_lowercase();
    let goal = goal.strip_prefix("subagent:").unwrap_or(&goal).trim_end_matches('…');
    goal.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect()
}

fn same_goal(a: &str, b: &str) -> bool {
    let (a, b) = (goal_key(a), goal_key(b));
    !a.is_empty() && !b.is_empty() && (a.starts_with(&b) || b.starts_with(&a))
}

pub fn of_turn(tools: &[&Tool], live: &[LiveAgent], children: &[Child]) -> Vec<Agent> {
    let mut agents: Vec<Agent> = Vec::new();
    for tool in tools.iter().filter(|tool| is_delegate(&tool.name)) {
        let args: Value = serde_json::from_str(&tool.args).unwrap_or(Value::Null);
        let result: Value = serde_json::from_str(&tool.result).unwrap_or(Value::Null);
        let results = list(&result, "results");
        // Steering or listing starts nobody, and neither does a refused call.
        let spawns = matches!(text(&args, &["action"]).as_str(), "" | "spawn");
        if !spawns || (results.is_empty() && !text(&result, &["error"]).is_empty()) {
            continue;
        }
        let tasks = list(&args, "tasks");
        let goals = list(&result, "goals");
        let count = tasks.len().max(results.len()).max(goals.len());
        let single = text(&args, &["goal", "task", "prompt"]);
        for index in 0..count.max(usize::from(!single.is_empty())) {
            let (task, own) =
                (tasks.get(index).unwrap_or(&Value::Null), results.get(index).unwrap_or(&result));
            let goal = [
                goals.get(index).and_then(Value::as_str).unwrap_or("").trim().to_string(),
                text(task, &["goal", "task", "prompt"]),
                text(own, &["goal"]),
                single.clone(),
            ];
            let goal =
                goal.into_iter().find(|goal| !goal.is_empty()).unwrap_or_else(|| "Delegated task".into());
            let known = list(&result, "subagent_ids").get(index).and_then(Value::as_str).unwrap_or("");
            let mut child = text(own, &["child_session_id"]);
            let status = text(own, &["status"]).to_lowercase();

            let now = live.iter().find(|a| a.id == known || (!child.is_empty() && a.child == child));
            let now = now.or_else(|| live.iter().find(|a| same_goal(&a.goal, &goal)));
            // A background dispatch ends out of sight: only the live list says it still works.
            let running = now.map_or(tool.running, |a| a.running);
            let failed = !running && is_over(&status) && status != "completed";
            if let Some(now) = now.filter(|a| !a.child.is_empty()) {
                child = now.child.clone();
            }
            if child.is_empty() {
                let free = |c: &&Child| !agents.iter().any(|a: &Agent| a.child == c.id);
                let soon = |c: &&Child| {
                    tool.started > 0.0 && (tool.started - 5.0..tool.started + 90.0).contains(&c.started)
                };
                let stored = children.iter().filter(free).find(|c| same_goal(&c.goal, &goal));
                let stored = stored.or_else(|| children.iter().filter(free).find(soon));
                child = stored.map(|c| c.id.clone()).unwrap_or_default();
            }
            let started = now.map(|a| a.started).filter(|at| *at > 0.0).unwrap_or(tool.started);
            agents.push(Agent {
                id: format!("{}:{index}", tool.id),
                state: if running {
                    RUNNING
                } else if failed {
                    FAILED
                } else {
                    DONE
                },
                note: match now.filter(|_| running) {
                    Some(now) if !now.last_tool.is_empty() => format!("Using {}", now.last_tool),
                    _ if running => "Working".into(),
                    _ if failed => status.replace('_', " "),
                    _ => "Completed".into(),
                },
                child,
                model: now
                    .map(|a| a.model.clone())
                    .filter(|m| !m.is_empty())
                    .unwrap_or_else(|| text(own, &["model"])),
                tools: own["tool_count"].as_i64().unwrap_or(0).max(now.map_or(0, |a| a.tools)),
                summary: text(own, &["summary", "result", "output", "error"]),
                started,
                seconds: own["duration_seconds"].as_f64().unwrap_or(0.0),
                goal,
            });
        }
    }
    agents
}

/// Stored subagents whose call is in a part of the chat that is not loaded.
/// How they ended is written there only.
pub fn earlier(known: &[Agent], live: &[LiveAgent], children: &[Child]) -> Vec<Agent> {
    let unknown = children.iter().filter(|child| !known.iter().any(|agent| agent.child == child.id));
    let mut agents: Vec<Agent> = unknown
        .map(|child| {
            let now = live.iter().find(|agent| agent.child == child.id && agent.running);
            let goal = child.goal.trim();
            let goal = goal.strip_prefix("Subagent:").unwrap_or(goal).trim();
            Agent {
                id: format!("stored:{}", child.id),
                goal: if goal.is_empty() { "Delegated task".into() } else { goal.into() },
                state: if now.is_some() { RUNNING } else { DONE },
                note: if now.is_some() {
                    "Working".into()
                } else {
                    crate::rows::time_label(child.started).into()
                },
                child: child.id.clone(),
                started: child.started,
                ..Agent::default()
            }
        })
        .collect();
    agents.sort_by(|a, b| a.started.total_cmp(&b.started));
    agents
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(id: &str, args: Value, result: Value, running: bool) -> Tool {
        Tool {
            id: id.into(),
            name: "delegate_task".into(),
            args: args.to_string(),
            result: if running { String::new() } else { result.to_string() },
            running,
            at: 0,
            started: 100.0,
            finished: 0.0,
        }
    }

    #[test]
    fn a_background_agent_works_until_the_gateway_stops_listing_it() {
        let call = tool(
            "a",
            json!({"tasks": [{"goal": "Cek  harga"}]}),
            json!({"status": "dispatched", "goals": ["Cek harga"], "subagent_ids": ["sa-1"]}),
            false,
        );
        let live = live_from(&json!({"subagents": [
            {"subagent_id": "sa-1", "goal": "Cek harga", "status": "running", "last_tool": "terminal", "tool_count": 3, "child_session_id": "c1"}
        ]}));
        let now = of_turn(&[&call], &live, &[]);
        assert_eq!(
            (now[0].state, now[0].note.as_str(), now[0].child.as_str(), now[0].tools),
            (RUNNING, "Using terminal", "c1", 3)
        );
        let stored = children_from(
            &json!({"subagents": [{"id": "c1", "title": "Subagent: Cek harga", "started_at": 101}]}),
        );
        let later = of_turn(&[&call], &[], &stored);
        assert_eq!((later[0].state, later[0].child.as_str()), (DONE, "c1"));
    }

    #[test]
    fn every_task_of_a_batch_finds_its_own_chat() {
        let results =
            json!({"results": [{"status": "completed", "summary": "beres"}, {"status": "timed_out"}]});
        let call = tool("b", json!({"tasks": [{"goal": "Satu"}, {"goal": "Dua"}]}), results, false);
        let stored = children_from(&json!({"subagents": [
            {"id": "x", "title": "Subagent: CONTEXT", "started_at": 5}, {"id": "y", "title": "Subagent: KONTEKS", "started_at": 102},
            {"id": "z", "title": "Subagent: Satu", "started_at": 101}
        ]}));
        let agents = of_turn(&[&call], &[], &stored);
        let seen: Vec<_> = agents.iter().map(|a| (a.goal.as_str(), a.state, a.child.as_str())).collect();
        assert_eq!(seen, [("Satu", DONE, "z"), ("Dua", FAILED, "y")]);
        assert_eq!((agents[0].summary.as_str(), agents[1].note.as_str()), ("beres", "timed out"));

        let running = tool("c", json!({"goal": "Tiga"}), Value::Null, true);
        assert_eq!(of_turn(&[&running], &[], &[])[0].state, RUNNING);
        let steer = tool("d", json!({"action": "steer", "message": "x"}), json!({"ok": true}), false);
        let refused = tool("e", json!({"goal": "Empat"}), json!({"error": "ditolak"}), false);
        assert!(of_turn(&[&steer, &refused], &[], &[]).is_empty());
    }

    #[test]
    fn stored_agents_are_listed_without_their_call() {
        let stored = children_from(&json!({"subagents": [
            {"id": "b", "title": "Subagent: Dua", "started_at": 20}, {"id": "a", "title": "", "started_at": 10},
            {"id": "c", "title": "Subagent: Tiga", "started_at": 30}
        ]}));
        let known = [Agent { child: "c".into(), ..Agent::default() }];
        let agents = earlier(&known, &[], &stored);
        let seen: Vec<_> = agents.iter().map(|a| (a.goal.as_str(), a.child.as_str(), a.state)).collect();
        assert_eq!(seen, [("Delegated task", "a", DONE), ("Dua", "b", DONE)]);
    }

    #[test]
    fn background_commands_say_how_they_went() {
        let tasks = tasks_from(&json!({"processes": [
            {"session_id": "p1", "command": "npm run build", "status": "running", "pid": 7, "output_preview": "satu\ndua\n\n", "started_epoch": 9.5},
            {"session_id": "p2", "command": "x", "status": "exited", "exit_code": 2},
            {"session_id": "p3", "command": "y", "status": "exited", "exit_code": 0},
            {"command": "tanpa id"}
        ]}));
        let seen: Vec<_> = tasks.iter().map(|t| (t.state, t.note.as_str())).collect();
        assert_eq!(seen, [(RUNNING, "Running, PID 7"), (FAILED, "Failed, exit code 2"), (DONE, "Completed")]);
        assert_eq!((tasks[0].detail.as_str(), tasks[0].started), ("dua", 9.5));
        assert_eq!((tasks[0].output.as_str(), tasks[1].exit), ("satu\ndua", Some(2)));
    }
}
