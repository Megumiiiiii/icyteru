//! The models of an agent: the main one, what steps in when it fails, and what
//! does its side jobs. Nothing is written before Save.

use std::{cell::RefCell, rc::Rc};

use serde_json::{Value, json};
use slint::{ComponentHandle, VecModel};

use crate::{
    app::{Shared, State},
    client::{Change, Command, encode},
    ops::{self, ModelChoice},
    ui::{AppWindow, ModelRow, TuneRow},
};

const AUTO: &str = "auto";
const EFFORTS: [(&str, &str); 8] = [
    ("none", "Off"),
    ("minimal", "Minimal"),
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "X-High"),
    ("max", "Max"),
    ("ultra", "Ultra"),
];

#[derive(Clone, Debug, Default, PartialEq)]
struct Route {
    provider: String,
    model: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Job {
    task: String,
    title: String,
    route: Route,
}

/// All that Save can change. A fallback keeps what else its entry says.
#[derive(Clone, Debug, Default, PartialEq)]
struct Setup {
    main: Route,
    fallbacks: Vec<Value>,
    jobs: Vec<Job>,
    /// How long it thinks, unless a chat says otherwise; empty for Hermes' own choice.
    effort: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Slot {
    Main,
    /// Its place in the list; one past the end adds one.
    Fallback(usize),
    Job(usize),
    Effort,
}

#[derive(Default)]
pub struct Tuner {
    profile: String,
    label: String,
    saved: Setup,
    now: Setup,
    choices: Vec<ModelChoice>,
    slot: Option<Slot>,
    /// Numbers what is open, so a late answer for another agent is dropped.
    turn: u64,
    /// Answers still to come: all of them are needed.
    waiting: u8,
}

thread_local!(static STATE: RefCell<Option<Shared>> = const { RefCell::new(None) });

fn with_state(window: &AppWindow, act: impl FnOnce(&AppWindow, &mut State)) {
    if let Some(state) = STATE.with(|slot| slot.borrow().clone()) {
        act(window, &mut state.borrow_mut());
    }
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or("").trim().to_string()
}

/// The list of the config; an older one may hold plain "provider/model" names.
fn fallbacks(config: &Value) -> Vec<Value> {
    let listed = |key: &str| match &config[key] {
        Value::Array(rows) if !rows.is_empty() => Some(rows.clone()),
        row @ Value::Object(_) => Some(vec![row.clone()]),
        _ => None,
    };
    let rows = listed("fallback_providers").or_else(|| listed("fallback_model")).unwrap_or_default();
    rows.into_iter()
        .filter_map(|row| match row {
            Value::String(name) => {
                let (provider, model) = name.split_once('/')?;
                Some(json!({ "provider": provider, "model": model }))
            }
            row => (!text(&row, "model").is_empty()).then_some(row),
        })
        .collect()
}

/// Another model for an entry. Its own address only fits the same provider.
fn replaced(entry: Option<&Value>, to: &Route) -> Value {
    let same = entry.filter(|entry| text(entry, "provider").eq_ignore_ascii_case(&to.provider));
    let mut next = same.cloned().unwrap_or_else(|| json!({}));
    next["provider"] = to.provider.as_str().into();
    next["model"] = to.model.as_str().into();
    next
}

fn job_title(row: &Value) -> String {
    let task = text(row, "task");
    let title = match task.as_str() {
        "vision" => "Looking at pictures",
        "compression" => "Compressing long chats",
        "approval" => "Approving commands",
        "mcp" => "MCP tools",
        "title_generation" => "Chat titles",
        "review" => "Reviews",
        "voice_chat" => "Voice chat",
        "triage_specifier" => "Kanban triage",
        "kanban_decomposer" => "Kanban planning",
        "profile_describer" => "Agent descriptions",
        "curator" => "Skill curator",
        _ => "",
    };
    match (title, text(row, "label")) {
        ("", label) if !label.is_empty() => label,
        ("", _) => task.replace('_', " "),
        (title, _) => title.into(),
    }
}

fn jobs(body: &Value) -> Vec<Job> {
    let rows = body["tasks"].as_array().into_iter().flatten();
    rows.map(|row| Job {
        task: text(row, "task"),
        title: job_title(row),
        route: Route { provider: text(row, "provider"), model: text(row, "model") },
    })
    .filter(|job| !job.task.is_empty())
    .collect()
}

/// The writes that make `saved` into `now`.
fn writes(profile: &str, saved: &Setup, now: &Setup, sure: bool) -> Vec<Change> {
    let set = |scope: &str, task: &str, route: &Route| {
        Change::Post(
            "/api/model/set".into(),
            json!({
                "scope": scope, "task": task, "provider": route.provider, "model": route.model,
                "profile": profile, "confirm_expensive_model": sure,
            }),
        )
    };
    let mut all = Vec::new();
    if now.main != saved.main {
        all.push(set("main", "", &now.main));
    }
    if now.fallbacks != saved.fallbacks {
        let config = json!({ "fallback_providers": now.fallbacks });
        all.push(Change::Put("/api/config".into(), json!({ "config": config, "profile": profile })));
    }
    if now.effort != saved.effort {
        let config = json!({ "agent": { "reasoning_effort": now.effort } });
        all.push(Change::Put("/api/config".into(), json!({ "config": config, "profile": profile })));
    }
    for (job, old) in now.jobs.iter().zip(&saved.jobs).filter(|(job, old)| job != old) {
        debug_assert_eq!(job.task, old.task);
        all.push(set("auxiliary", &job.task, &job.route));
    }
    all
}

fn route_of(entry: &Value) -> Route {
    Route { provider: text(entry, "provider"), model: text(entry, "model") }
}

fn row(tuner: &Tuner, title: &str, route: &Route) -> TuneRow {
    let known = tuner.choices.iter().find(|c| is(c, route));
    let auto = route.model.is_empty();
    // A model the list does not have may still come from a provider it has.
    let maker = tuner.choices.iter().find(|c| c.provider_id.eq_ignore_ascii_case(&route.provider));
    TuneRow {
        title: title.into(),
        model: if auto { "Automatic".into() } else { known.map_or(&route.model, |c| &c.label).into() },
        provider: if auto {
            Default::default()
        } else {
            known.or(maker).map_or(&route.provider, |c| &c.provider).into()
        },
    }
}

fn is(choice: &ModelChoice, route: &Route) -> bool {
    choice.id.eq_ignore_ascii_case(&route.model)
        && [&choice.provider_id, &choice.provider]
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&route.provider))
}

fn paint(window: &AppWindow, state: &State) {
    let tuner = &state.tuner;
    let rows = |rows: Vec<TuneRow>| Rc::new(VecModel::from(rows)).into();
    window.set_tune_main(row(tuner, "", &tuner.now.main));
    let effort = EFFORTS.iter().find(|(id, _)| *id == tuner.now.effort).map(|(_, label)| *label);
    window.set_tune_effort(TuneRow {
        title: "Reasoning".into(),
        model: effort
            .unwrap_or(if tuner.now.effort.is_empty() { "Automatic" } else { &tuner.now.effort })
            .into(),
        provider: Default::default(),
    });
    let fallbacks = tuner.now.fallbacks.iter().map(|entry| row(tuner, "", &route_of(entry)));
    window.set_tune_fallbacks(rows(fallbacks.collect()));
    window.set_tune_jobs(rows(tuner.now.jobs.iter().map(|job| row(tuner, &job.title, &job.route)).collect()));
    window.set_tune_done(false);
    window.set_tune_changed(tuner.waiting == 0 && tuner.now != tuner.saved);
}

fn paint_choices(window: &AppWindow, state: &State) {
    let tuner = &state.tuner;
    if tuner.slot == Some(Slot::Effort) {
        let rows = EFFORTS.iter().enumerate().map(|(index, (id, label))| ModelRow {
            index: index as i32,
            label: (*label).into(),
            provider: Default::default(),
            current: *id == tuner.now.effort,
            favorite: false,
        });
        window.set_tune_choices(Rc::new(VecModel::from(rows.collect::<Vec<_>>())).into());
        return window.set_tune_auto(false);
    }
    let current = match tuner.slot {
        Some(Slot::Main) => tuner.now.main.clone(),
        Some(Slot::Fallback(at)) => tuner.now.fallbacks.get(at).map(route_of).unwrap_or_default(),
        Some(Slot::Job(at)) => tuner.now.jobs.get(at).map(|job| job.route.clone()).unwrap_or_default(),
        Some(Slot::Effort) | None => return,
    };
    let needle = window.get_tune_search().trim().to_lowercase();
    let shown = tuner.choices.iter().enumerate().filter(|(_, choice)| {
        format!("{} {} {}", choice.label, choice.provider, choice.id).to_lowercase().contains(&needle)
    });
    let rows = shown.map(|(index, choice)| ModelRow {
        index: index as i32,
        label: choice.label.as_str().into(),
        provider: choice.provider.as_str().into(),
        current: is(choice, &current),
        favorite: false,
    });
    window.set_tune_choices(Rc::new(VecModel::from(rows.collect::<Vec<_>>())).into());
    window.set_tune_auto(matches!(tuner.slot, Some(Slot::Job(_))));
    window.set_tune_auto_now(current.model.is_empty());
}

enum Part {
    Choices,
    Config,
    Jobs,
}

fn load(window: &AppWindow, state: &mut State) {
    state.tuner.turn += 1;
    state.tuner.waiting = 3;
    window.set_tune_busy(true);
    window.set_tune_ready(false);
    let (turn, profile) = (state.tuner.turn, encode(&state.tuner.profile));
    let ask = |path: String, part: Part| {
        let weak = window.as_weak();
        let done = move |answer: Result<Value, String>| {
            let _ = weak.upgrade_in_event_loop(move |window| {
                with_state(&window, |window, state| {
                    if state.tuner.turn == turn {
                        take(window, state, part, answer);
                    }
                });
            });
        };
        if let Some(commands) = &state.commands {
            let _ = commands.send(Command::Read(path, Box::new(done)));
        }
    };
    ask(format!("/api/model/options?profile={profile}&explicit_only=1"), Part::Choices);
    ask(format!("/api/config?profile={profile}"), Part::Config);
    ask(format!("/api/model/auxiliary?profile={profile}"), Part::Jobs);
}

fn take(window: &AppWindow, state: &mut State, part: Part, answer: Result<Value, String>) {
    let tuner = &mut state.tuner;
    let body = match answer {
        Ok(body) => body,
        Err(error) => {
            // Half of it would be saved over the rest.
            tuner.turn += 1;
            window.set_tune_busy(false);
            return window.set_tune_note(format!("Could not read the models: {error}").into());
        }
    };
    match part {
        Part::Choices => tuner.choices = ops::inventory_from(&body).choices,
        Part::Config => {
            tuner.saved.fallbacks = fallbacks(&body);
            tuner.saved.effort = text(&body["agent"], "reasoning_effort").to_lowercase();
        }
        Part::Jobs => {
            tuner.saved.jobs = jobs(&body);
            tuner.saved.main = route_of(&body["main"]);
        }
    }
    tuner.waiting -= 1;
    if tuner.waiting == 0 {
        tuner.now = tuner.saved.clone();
        window.set_tune_busy(false);
        window.set_tune_ready(true);
        paint(window, state);
    }
}

fn save(window: &AppWindow, state: &mut State, sure: bool) {
    let tuner = &mut state.tuner;
    let all = writes(&tuner.profile, &tuner.saved, &tuner.now, sure);
    let Some(commands) = state.commands.as_ref().filter(|_| tuner.waiting == 0 && !all.is_empty()) else {
        return;
    };
    tuner.turn += 1;
    let (turn, weak) = (tuner.turn, window.as_weak());
    window.set_tune_busy(true);
    window.set_tune_confirm("".into());
    window.set_tune_note("".into());
    let done = move |answer: Result<Vec<Value>, String>| {
        let _ = weak.upgrade_in_event_loop(move |window| {
            with_state(&window, |window, state| {
                if state.tuner.turn == turn {
                    saved(window, state, answer);
                }
            });
        });
    };
    let _ = commands.send(Command::Write(all, Box::new(done)));
}

fn saved(window: &AppWindow, state: &mut State, answer: Result<Vec<Value>, String>) {
    window.set_tune_busy(false);
    match answer {
        Err(error) => window.set_tune_note(format!("Not everything was saved: {error}").into()),
        Ok(answers) => {
            if let Some(ask) = answers.iter().find(|answer| answer["confirm_required"] == true) {
                return window.set_tune_confirm(text(ask, "confirm_message").into());
            }
            state.tuner.saved = state.tuner.now.clone();
            paint(window, state);
            window.set_tune_done(true);
            if let Some(commands) = &state.commands {
                let (name, model) = (state.tuner.profile.clone(), state.tuner.now.main.model.clone());
                let _ = commands.send(Command::ProfileModel(name, model));
            }
            if state.tuner.profile == state.view.profile
                && let Some(commands) = &state.commands
            {
                let _ = commands.send(Command::LoadModels);
            }
        }
    }
}

fn choose(window: &AppWindow, state: &mut State, route: Route) {
    let now = &mut state.tuner.now;
    match state.tuner.slot.take() {
        Some(Slot::Main) => now.main = route,
        Some(Slot::Fallback(at)) => {
            let next = replaced(now.fallbacks.get(at), &route);
            match now.fallbacks.get_mut(at) {
                Some(entry) => *entry = next,
                None => now.fallbacks.push(next),
            }
        }
        Some(Slot::Job(at)) => {
            if let Some(job) = now.jobs.get_mut(at) {
                job.route = route;
            }
        }
        Some(Slot::Effort) | None => {}
    }
    window.set_tune_picking(false);
    paint(window, state);
}

pub fn wire(window: &AppWindow, state: &Shared) {
    STATE.with(|slot| *slot.borrow_mut() = Some(state.clone()));
    let weak = window.as_weak();
    window.on_tune_open(move |name| {
        with_state(&weak.unwrap(), |window, state| {
            let Some(agent) = state.view.profiles.iter().find(|p| p.name == name.as_str()) else { return };
            let turn = state.tuner.turn;
            state.tuner =
                Tuner { profile: agent.name.clone(), label: agent.label.clone(), turn, ..Tuner::default() };
            window.set_tune_label(state.tuner.label.as_str().into());
            window.set_tune_note("".into());
            window.set_tune_confirm("".into());
            window.set_tune_picking(false);
            window.set_tune_name(name.clone());
            paint(window, state);
            load(window, state);
        });
    });
    let weak = window.as_weak();
    window.on_tune_closed(move || {
        with_state(&weak.unwrap(), |_, state| {
            state.tuner = Tuner { turn: state.tuner.turn + 1, ..Tuner::default() };
        });
    });
    let weak = window.as_weak();
    window.on_tune_pick(move |kind, index| {
        with_state(&weak.unwrap(), |window, state| {
            let index = index.max(0) as usize;
            state.tuner.slot = Some(match kind {
                0 => Slot::Main,
                1 => Slot::Fallback(index),
                3 => Slot::Effort,
                _ => Slot::Job(index),
            });
            window.set_tune_search("".into());
            paint_choices(window, state);
            window.set_tune_picking(true);
        });
    });
    let weak = window.as_weak();
    window.on_tune_searched(move || with_state(&weak.unwrap(), |window, state| paint_choices(window, state)));
    let weak = window.as_weak();
    window.on_tune_choose(move |index| {
        with_state(&weak.unwrap(), |window, state| {
            if state.tuner.slot == Some(Slot::Effort) {
                if let Some((id, _)) = EFFORTS.get(index.max(0) as usize) {
                    state.tuner.now.effort = (*id).into();
                }
                state.tuner.slot = None;
                window.set_tune_picking(false);
                return paint(window, state);
            }
            let picked = state.tuner.choices.get(index.max(0) as usize).filter(|_| index >= 0);
            let route = picked.map_or(Route { provider: AUTO.into(), model: String::new() }, |choice| {
                Route { provider: choice.provider_id.clone(), model: choice.id.clone() }
            });
            choose(window, state, route);
        });
    });
    let weak = window.as_weak();
    window.on_tune_move(move |index, by| {
        with_state(&weak.unwrap(), |window, state| {
            let list = &mut state.tuner.now.fallbacks;
            let (from, to) = (index as usize, index + by);
            if from < list.len() && (0..list.len() as i32).contains(&to) {
                list.swap(from, to as usize);
                paint(window, state);
            }
        });
    });
    let weak = window.as_weak();
    window.on_tune_remove(move |index| {
        with_state(&weak.unwrap(), |window, state| {
            if (index as usize) < state.tuner.now.fallbacks.len() {
                state.tuner.now.fallbacks.remove(index as usize);
                paint(window, state);
            }
        });
    });
    let weak = window.as_weak();
    window.on_tune_save(move |sure| with_state(&weak.unwrap(), |window, state| save(window, state, sure)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(provider: &str, model: &str) -> Route {
        Route { provider: provider.into(), model: model.into() }
    }

    #[test]
    fn only_what_changed_is_written() {
        let own = json!({ "provider": "custom", "model": "a", "base_url": "http://x", "api_mode": "chat" });
        let job = |task: &str, model: &str| Job {
            task: task.into(),
            title: String::new(),
            route: route("p", model),
        };
        let saved = Setup {
            main: route("p", "m"),
            fallbacks: vec![own.clone()],
            jobs: vec![job("vision", "v"), job("mcp", "v")],
            effort: "high".into(),
        };
        assert!(writes("rin", &saved, &saved, false).is_empty());

        let mut now = saved.clone();
        now.jobs[1].route = route(AUTO, "");
        now.fallbacks.push(replaced(None, &route("q", "b")));
        let all = writes("rin", &saved, &now, false);
        let [Change::Put(path, config), Change::Post(_, job)] = &all[..] else { panic!("{all:?}") };
        assert_eq!((path.as_str(), &config["profile"]), ("/api/config", &json!("rin")));
        assert_eq!(
            config["config"],
            json!({ "fallback_providers": [own, { "provider": "q", "model": "b" }] })
        );
        assert_eq!(
            (&job["task"], &job["provider"], &job["model"]),
            (&json!("mcp"), &json!("auto"), &json!(""))
        );
    }

    #[test]
    fn the_effort_is_written_alone() {
        let saved = Setup { effort: "high".into(), ..Setup::default() };
        let all = writes("rin", &saved, &Setup { effort: "low".into(), ..saved.clone() }, false);
        let body = json!({ "config": { "agent": { "reasoning_effort": "low" } }, "profile": "rin" });
        assert_eq!(all, [Change::Put("/api/config".into(), body)]);
    }

    #[test]
    fn an_address_stays_with_its_provider() {
        let own = json!({ "provider": "custom", "model": "a", "base_url": "http://x" });
        assert_eq!(replaced(Some(&own), &route("custom", "b"))["base_url"], "http://x");
        assert_eq!(replaced(Some(&own), &route("q", "b")), json!({ "provider": "q", "model": "b" }));
    }

    #[test]
    fn older_fallbacks_are_read_too() {
        assert_eq!(
            fallbacks(&json!({ "fallback_providers": ["q/b/c"] }))[0],
            json!({ "provider": "q", "model": "b/c" })
        );
        let one = json!({ "fallback_providers": [], "fallback_model": { "provider": "q", "model": "b" } });
        assert_eq!(fallbacks(&one).len(), 1);
        assert!(fallbacks(&json!({})).is_empty());
    }
}
