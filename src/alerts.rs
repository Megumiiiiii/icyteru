//! Small cards in the corner for what the system says, kept in the Inbox as well.

use std::{rc::Rc, time::Instant};

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::{
    app::{Shared, State},
    client::{Alert, INFO},
    inbox,
    settings::Notice,
    toast,
    transcript::now,
    tray,
    ui::{AppWindow, Toast},
};

const KEPT: usize = 50;
/// More would cover the chat; the Inbox has the rest.
const SHOWN: usize = 4;

#[derive(Default)]
pub struct Alerts {
    /// Number of the last alert that was taken over.
    last: u64,
    toasts: Rc<VecModel<Toast>>,
    /// When each shown card leaves by itself, by id.
    leave: Vec<(String, Instant)>,
}

impl Alerts {
    fn drop_card(&mut self, id: &str) {
        self.leave.retain(|(other, _)| other != id);
        if let Some(index) = self.toasts.iter().position(|t| t.id == id) {
            self.toasts.remove(index);
        }
    }

    fn show(&mut self, notice: &Notice, open: bool) {
        self.drop_card(&notice.id);
        while self.toasts.row_count() >= SHOWN {
            let oldest = self.toasts.row_data(self.toasts.row_count() - 1).unwrap().id;
            self.drop_card(&oldest);
        }
        self.toasts.insert(
            0,
            Toast {
                id: notice.id.as_str().into(),
                text: notice.text.as_str().into(),
                detail: notice.detail.as_str().into(),
                level: notice.level,
                open,
            },
        );
    }
}

fn id_of(alert: &Alert, started: f64) -> String {
    format!("system-{started}-{}", alert.number)
}

/// Take over what is new, and take away what Hermes withdrew.
pub fn update(window: &AppWindow, state: &mut State) {
    let alerts = state.view.alerts.clone();
    let started = state.started;
    for alert in alerts.iter() {
        let id = id_of(alert, started);
        if alert.gone {
            state.alerts.drop_card(&id);
        }
        if alert.number <= state.alerts.last {
            continue;
        }
        state.alerts.last = alert.number;
        let (text, detail) = (alert.text.clone(), alert.detail.clone());
        let notice = Notice { id: id.clone(), text, detail, level: alert.level, at: alert.at, read: false };
        if !alert.gone {
            state.alerts.show(&notice, false);
            if state.settings.toasts && !tray::looking(window) {
                let _ = toast::show(&notice.text, &notice.detail, "", "");
                tray::call(window);
            }
            if let Some(stay) = alert.stay {
                state.alerts.leave.push((id, Instant::now() + stay));
            }
        }
        state.settings.notices.insert(0, notice);
        state.settings.notices.truncate(KEPT);
        let _ = state.settings.save();
    }
}

/// Called every second.
pub fn tick(state: &mut State) {
    let due: Vec<String> =
        state.alerts.leave.iter().filter(|(_, at)| *at <= Instant::now()).map(|(id, _)| id.clone()).collect();
    due.iter().for_each(|id| state.alerts.drop_card(id));
}

pub fn mark(state: &mut State, id: &str, read: bool) -> bool {
    let Some(notice) = state.settings.notices.iter_mut().find(|n| n.id == id) else { return false };
    notice.read = read;
    let _ = state.settings.save();
    true
}

pub fn wire(window: &AppWindow, state: &Shared) {
    window.set_toasts(ModelRc::from(state.borrow().alerts.toasts.clone()));

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_toast_close(move |id| {
        let mut state = shared.borrow_mut();
        state.alerts.drop_card(&id);
        mark(&mut state, &id, true);
        inbox::paint(&weak.unwrap(), &mut state);
    });

    let shared = state.clone();
    window.on_toast_toggle(move |id| {
        let mut state = shared.borrow_mut();
        // Whoever reads the details decides when it goes.
        state.alerts.leave.retain(|(other, _)| *other != id.as_str());
        let toasts = &state.alerts.toasts;
        let Some(index) = toasts.iter().position(|t| t.id == id) else { return };
        let toast = toasts.row_data(index).unwrap();
        toasts.set_row_data(index, Toast { open: !toast.open, ..toast });
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_open_notice(move |id| {
        let mut state = shared.borrow_mut();
        let Some(notice) = state.settings.notices.iter().find(|n| n.id == id.as_str()).cloned() else {
            return;
        };
        state.alerts.show(&notice, true);
        mark(&mut state, &id, true);
        inbox::paint(&weak.unwrap(), &mut state);
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_test_notice(move || {
        let mut state = shared.borrow_mut();
        let notice = Notice {
            id: format!("test-{}", now()),
            text: "This is a test notification".into(),
            detail: "Low disk space, gateway restarts and other system news look like this.".into(),
            level: INFO,
            at: now(),
            read: false,
        };
        state.alerts.show(&notice, false);
        state.settings.notices.insert(0, notice);
        state.settings.notices.truncate(KEPT);
        let window = weak.unwrap();
        inbox::paint(&window, &mut state);
        // Shown even though the window is in front: that is what was asked for.
        if let Err(error) =
            toast::show("This is a test notification", "A click brings Icyteru Native back.", "", "")
        {
            window.set_notice(format!("Windows did not show the notification: {error}").into());
        }
    });
}
