//! Looking into the work of a chat's subagents.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::json;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use tokio::sync::mpsc;

use crate::{
    agents::{Agent, RUNNING},
    app::{Shared, State},
    client::{Command, FetchedRows},
    rows::{Rows, Source, agent_item, duration},
    transcript::{Message, Transcript, now},
    ui::{AppWindow, RowItem},
};

/// How often the work of a running subagent is read again.
const AGAIN: Duration = Duration::from_secs(4);

#[derive(Default)]
pub struct Inspector {
    /// The subagent looked at; empty while closed.
    selected: String,
    rows: Rows,
    list: Rc<VecModel<RowItem>>,
    asked: Option<Instant>,
    /// Whose work `rows` holds.
    shown: String,
}

impl Inspector {
    pub fn show_picture(&mut self, path: &str, picture: Option<slint::Image>) {
        self.rows.show_picture(path, picture);
    }
}

// Answers arrive on other threads; the state they update lives on this one.
thread_local!(static STATE: RefCell<Option<Shared>> = const { RefCell::new(None) });

fn detail(agent: &Agent) -> String {
    let seconds = match agent.state {
        RUNNING if agent.started > 0.0 => now() - agent.started,
        _ => agent.seconds,
    };
    let model = agent.model.rsplit('/').next().unwrap_or("");
    let tools = match agent.tools {
        0 => String::new(),
        1 => "1 tool".into(),
        count => format!("{count} tools"),
    };
    let time = if seconds >= 1.0 { duration(seconds) } else { String::new() };
    [agent.note.as_str(), &tools, &time, model]
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The task and the result, for a subagent whose chat is not stored.
fn sketch(agent: &Agent) -> Vec<Arc<Message>> {
    let mut rows =
        vec![json!({ "row_id": format!("{}-goal", agent.id), "role": "user", "content": agent.goal })];
    if !agent.summary.is_empty() {
        let id = format!("{}-result", agent.id);
        rows.push(json!({ "row_id": id, "role": "assistant", "content": agent.summary }));
    }
    Transcript::from_rows(&rows).messages
}

/// Keep an open inspector in step with the chat behind it.
pub fn paint(window: &AppWindow, state: &mut State, commands: &mpsc::UnboundedSender<Command>) {
    window.set_agent_count(state.rows.agents.len() as i32);
    window.set_agents_working(state.rows.agents.iter().filter(|a| a.state == RUNNING).count() as i32);
    if state.inspector.selected.is_empty() {
        return;
    }
    let agents = state.rows.agents.clone();
    let Some(agent) = agents.iter().find(|a| a.id == state.inspector.selected).or(agents.last()).cloned()
    else {
        return close(window, state);
    };
    let inspector = &mut state.inspector;
    inspector.selected = agent.id.clone();
    let items: Vec<RowItem> = agents.iter().rev().map(agent_item).collect();
    if !inspector.list.iter().eq(items.iter().cloned()) {
        inspector.list.set_vec(items);
    }
    window.set_agent_id(agent.id.as_str().into());
    window.set_agent_title(agent.goal.split_whitespace().collect::<Vec<_>>().join(" ").into());
    window.set_agent_detail(detail(&agent).into());

    let another = inspector.shown != agent.id;
    if another {
        inspector.shown = agent.id.clone();
        inspector.asked = None;
        inspector.rows.update(Source { messages: sketch(&agent), thoughts: true, ..Source::default() });
        window.set_agent_loading(!agent.child.is_empty());
        window.invoke_agent_top();
    }
    let due = match inspector.asked {
        None => true,
        Some(at) => agent.state == RUNNING && at.elapsed() >= AGAIN,
    };
    if agent.child.is_empty() || !due {
        return;
    }
    inspector.asked = Some(Instant::now());
    let (weak, id, running) = (window.as_weak(), agent.id.clone(), agent.state == RUNNING);
    let done: FetchedRows = Box::new(move |result| {
        let _ = weak.upgrade_in_event_loop(move |window| {
            let Some(state) = STATE.with(|slot| slot.borrow().clone()) else { return };
            let mut state = state.borrow_mut();
            if state.inspector.selected != id {
                return;
            }
            window.set_agent_loading(false);
            let Ok(rows) = result else { return };
            let messages = Transcript::from_rows(&rows).messages;
            if !messages.is_empty() {
                let source = Source { messages, streaming: running, thoughts: true, ..Source::default() };
                state.inspector.rows.update(source);
            }
        });
    });
    let _ = commands.send(Command::ReadChat(agent.child, done));
}

pub fn close(window: &AppWindow, state: &mut State) {
    window.set_agents_open(false);
    state.inspector.selected.clear();
    state.inspector.shown.clear();
    state.inspector.rows.update(Source::default());
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    STATE.with(|slot| *slot.borrow_mut() = Some(state.clone()));
    window.set_agents(ModelRc::from(state.borrow().inspector.list.clone()));
    window.set_agent_rows(ModelRc::from(state.borrow().inspector.rows.model.clone()));

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_inspect(move |id| {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        let newest = state.rows.agents.last().map(|agent| agent.id.clone());
        let Some(id) = Some(id.to_string()).filter(|id| !id.is_empty()).or(newest) else { return };
        state.inspector.selected = id;
        window.set_agents_open(true);
        paint(&window, &mut state, &tx);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_agents_close(move || {
        let window = weak.unwrap();
        close(&window, &mut shared.borrow_mut());
        window.invoke_focus_composer();
    });
    let shared = state.clone();
    window.on_agent_toggle(move |key, open| {
        shared.borrow_mut().inspector.rows.toggle(&key, open);
    });
}
