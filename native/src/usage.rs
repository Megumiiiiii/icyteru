//! How full a chat's context is, and what else there is to know about the chat.

use serde_json::Value;
use slint::ComponentHandle;
use tokio::sync::mpsc;

use crate::{
    app::Shared,
    client::{Command, View},
    ui::AppWindow,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub used: u64,
    pub limit: u64,
    /// `None` until Hermes knows both numbers.
    pub percent: Option<u8>,
    pub estimated: bool,
    /// When the provider forgets the prompt, in seconds; 0 when unknown.
    pub warm_until: f64,
    pub messages: u64,
}

impl Usage {
    /// Take over what an answer or event says; what it leaves out stays.
    pub fn take(&mut self, body: &Value) {
        let number = |key: &str| body[key].as_f64().filter(|n| *n > 0.0);
        if let Some(limit) = number("context_max") {
            self.limit = limit as u64;
        }
        if let Some(used) = number("context_used") {
            self.used = used as u64;
            self.estimated = body["context_estimated"] == true;
        }
        self.percent = (self.used > 0 && self.limit > 0)
            .then(|| (self.used as f64 / self.limit as f64 * 100.0).round().min(100.0) as u8);
        let cache = &body["prompt_cache"];
        let until = [&cache["guaranteed_until"], &cache["estimated_until"], &body["cache_warm_until"]];
        if let Some(until) = until.into_iter().find_map(Value::as_f64) {
            self.warm_until = until;
        }
    }
}

fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The filled part of a ring around (12, 12), from the top.
fn arc(percent: u8) -> String {
    let share = f64::from(percent.min(100)) / 100.0;
    if share <= 0.0 {
        return String::new();
    }
    // A full turn would start where it ends and draw nothing.
    let angle = share.min(0.9999) * std::f64::consts::TAU;
    let (x, y) = (12.0 + 8.5 * angle.sin(), 12.0 - 8.5 * angle.cos());
    format!("M12 3.5 A8.5 8.5 0 {} 1 {x:.3} {y:.3}", i32::from(share > 0.5))
}

fn tokens(usage: &Usage) -> String {
    let about = if usage.estimated { "about " } else { "" };
    match (usage.used, usage.limit) {
        (0, _) => "Known after the first reply".into(),
        (used, 0) => format!("{about}{} tokens", grouped(used)),
        (used, limit) => format!("{about}{} of {} tokens", grouped(used), grouped(limit)),
    }
}

fn cache(usage: &Usage, now: f64) -> String {
    match usage.warm_until - now {
        _ if usage.warm_until <= 0.0 => String::new(),
        left if left <= 0.0 => "Cold: the next message costs more".into(),
        left if left < 90.0 => "Warm for about a minute".into(),
        left if left < 5400.0 => format!("Warm for {} minutes", (left / 60.0).round()),
        left => format!("Warm for {} hours", (left / 3600.0).round()),
    }
}

pub fn paint(window: &AppWindow, view: &View) {
    let usage = &view.usage;
    window.set_usage_percent(usage.percent.map_or(-1, i32::from));
    window.set_usage_arc(arc(usage.percent.unwrap_or(0)).into());
    window.set_usage_tokens(tokens(usage).into());
    window.set_usage_cache(cache(usage, crate::transcript::now()).into());
    let messages = if usage.messages > 0 { grouped(usage.messages) } else { String::new() };
    window.set_usage_messages(messages.into());
    window.set_chat_id(view.active.as_str().into());
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_open_info(move || {
        // The time that is left has moved on.
        paint(&weak.unwrap(), &shared.borrow().view);
        let _ = tx.send(Command::LoadUsage);
    });
    let tx = commands.clone();
    window.on_compress(move || drop(tx.send(Command::Compress)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answer_and_an_event_say_the_same() {
        let mut usage = Usage::default();
        assert_eq!(tokens(&usage), "Known after the first reply");
        usage.take(&json!({"context_used": 86000, "context_max": 200000, "context_percent": 43, "context_estimated": true,
            "prompt_cache": {"guaranteed_until": null, "estimated_until": 1000.0}}));
        assert_eq!((usage.percent, usage.warm_until), (Some(43), 1000.0));
        assert_eq!(tokens(&usage), "about 86,000 of 200,000 tokens");
        // An event during a turn without the numbers changes nothing.
        usage.take(&json!({"model": "x", "context_used": 0}));
        assert_eq!(usage.percent, Some(43));
        usage.take(&json!({"context_used": 1000000, "context_max": 1000000}));
        assert_eq!((usage.percent, tokens(&usage).as_str()), (Some(100), "1,000,000 of 1,000,000 tokens"));
    }

    #[test]
    fn the_ring_and_the_cache_are_told_plainly() {
        assert_eq!(arc(0), "");
        assert_eq!(arc(25), "M12 3.5 A8.5 8.5 0 0 1 20.500 12.000");
        assert!(arc(75).starts_with("M12 3.5 A8.5 8.5 0 1 1 3.500 12.000"));
        assert!(!arc(100).ends_with("12.000 3.500"));
        let at = |warm_until| cache(&Usage { warm_until, ..Usage::default() }, 1000.0);
        assert_eq!(
            [at(0.0), at(999.0), at(1300.0)],
            ["", "Cold: the next message costs more", "Warm for 5 minutes"]
        );
    }
}
