//! Making an agent, the way the Hermes desktop app does: a name anyone can read, an
//! id made from it, and another agent to start from.

use serde_json::json;
use slint::{ComponentHandle, VecModel};
use std::rc::Rc;

use crate::{
    app::{Shared, State},
    client::Command,
    ui::{AgentSource, AppWindow},
};

/// Hermes keeps these for itself.
const RESERVED: [&str; 5] = ["hermes", "test", "tmp", "root", "sudo"];

/// The id of a name: small letters, digits and hyphens.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || (c == '_' && !out.is_empty()) {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(64);
    out.trim_end_matches(['-', '_']).to_string()
}

/// Why a name cannot be taken; empty when it can.
fn trouble(id: &str, name: &str, state: &State) -> String {
    match id {
        _ if name.trim().is_empty() => String::new(),
        "" => "The name needs at least one letter from a to z, or a digit.".into(),
        id if RESERVED.contains(&id) => format!("\"{id}\" is kept by Hermes. Pick another name."),
        id if state.view.profiles.iter().any(|agent| agent.name == id) => {
            format!("There is already an agent with the id \"{id}\".")
        }
        _ => String::new(),
    }
}

/// Who it is, when nothing else was written.
fn soul(id: &str, name: &str, about: &str) -> String {
    let mission = if about.is_empty() { String::new() } else { format!("\n**Mission:** {about}") };
    format!(
        "# {name}\n{mission}\n\nYou are {name}, a persistent named agent (profile `{id}`) on this machine.\nYou keep your own memory, skills, and conversation history across sessions."
    )
}

fn paint(window: &AppWindow, state: &State) {
    let name = window.get_make_name();
    let id = slug(&name);
    window.set_make_note(trouble(&id, &name, state).into());
    window.set_make_id(id.into());
}

pub fn wire(window: &AppWindow, state: &Shared) {
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_make_open(move || {
        let (window, state) = (weak.unwrap(), shared.borrow());
        let mut sources: Vec<AgentSource> = state
            .view
            .profiles
            .iter()
            .map(|agent| AgentSource {
                id: agent.name.as_str().into(),
                label: format!("A copy of {}", agent.label).into(),
            })
            .collect();
        sources.push(AgentSource { id: "".into(), label: "Nothing, a blank one".into() });
        window.set_make_sources(Rc::new(VecModel::from(sources)).into());
        window.set_make_from("default".into());
        for clear in [AppWindow::set_make_name, AppWindow::set_make_about, AppWindow::set_make_soul] {
            clear(&window, "".into());
        }
        window.set_make_skills(true);
        window.set_make_share(true);
        window.set_make_busy(false);
        window.set_make_shown(true);
        paint(&window, &state);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_make_edited(move || paint(&weak.unwrap(), &shared.borrow()));
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_make_go(move || {
        let (window, state) = (weak.unwrap(), shared.borrow());
        let name = window.get_make_name().trim().to_string();
        let id = slug(&name);
        if id.is_empty() || !trouble(&id, &name, &state).is_empty() || window.get_make_busy() {
            return;
        }
        let about = window.get_make_about().trim().to_string();
        let own = window.get_make_soul();
        let soul = if own.trim().is_empty() { soul(&id, &name, &about) } else { own.to_string() };
        let from = Some(window.get_make_from().to_string()).filter(|from| !from.is_empty());
        let params = json!({
            "name": id, "description": about, "clone_from": from, "soul": soul,
            "no_skills": !window.get_make_skills(), "share_auth": window.get_make_share(),
        });
        window.set_make_busy(true);
        window.set_make_note("".into());
        let weak = window.as_weak();
        let title = name.clone();
        let done = move |answer: Result<Vec<String>, String>| {
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.set_make_busy(false);
                match answer {
                    Ok(warnings) => {
                        window.set_make_shown(false);
                        window.set_page("".into());
                        window.invoke_select_profile(id.into());
                        // The new chat says enough when all went well.
                        if !warnings.is_empty() {
                            window.set_notice(format!("{name} was made. {}", warnings.join(" ")).into());
                        }
                    }
                    Err(error) => window.set_make_note(error.into()),
                }
            });
        };
        match &state.commands {
            Some(commands) => drop(commands.send(Command::MakeAgent { params, title, done: Box::new(done) })),
            None => window.set_make_busy(false),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_ids() {
        assert_eq!(slug("  Rin Kecil! "), "rin-kecil");
        assert_eq!(slug("ホタル 2"), "2");
        assert_eq!(slug("__a_b--c"), "a_b-c");
        assert_eq!((slug("リン"), slug(&"x".repeat(90)).len()), (String::new(), 64));
        let words = soul("rin", "Rin", "Riset");
        assert!(words.starts_with("# Rin\n\n**Mission:** Riset\n\nYou are Rin,"), "{words}");
    }
}
