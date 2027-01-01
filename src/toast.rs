//! Notifications of the system itself.
//!
//! A click has to work after the toast moved to the notification centre and
//! even after the app was closed, so it opens a link that Windows hands to the
//! app as an argument (`instance::Request`).

use crate::{app::State, instance::Request, tray, ui::AppWindow};

#[cfg(windows)]
mod system {
    use windows::{
        Data::Xml::Dom::XmlDocument,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
        core::HSTRING,
    };

    pub fn show(title: &str, body: &str, link: &str, tag: &str) -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(super::layout(title, body, link, crate::sound::chimes())))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        // A newer one about the same chat takes the place of the older.
        toast.SetTag(&HSTRING::from(tag))?;
        let app = HSTRING::from(crate::registry::APP_ID);
        ToastNotificationManager::CreateToastNotifierWithId(&app)?.Show(&toast)
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn layout(title: &str, body: &str, link: &str, quiet: bool) -> String {
    let escape = |text: &str| {
        // Control characters make the whole document invalid.
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    };
    let body = if body.is_empty() { String::new() } else { format!("<text>{}</text>", escape(body)) };
    format!(
        r#"<toast launch="{}" activationType="protocol"><visual><binding template="ToastGeneric"><text>{}</text>{body}</binding></visual>{}</toast>"#,
        escape(link),
        escape(title),
        // The app plays its own.
        if quiet { r#"<audio silent="true"/>"# } else { "" }
    )
}

pub fn show(title: &str, body: &str, session: &str, profile: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let shorten = |text: &str, most: usize| text.chars().take(most).collect::<String>();
    let link = Request::link(session, profile);
    let about = if session.is_empty() { title } else { session };
    let tag: String = Sha256::digest(about).iter().take(8).map(|byte| format!("{byte:02x}")).collect();
    let (title, body) = (shorten(title, 120), shorten(body, 240));
    #[cfg(windows)]
    {
        let shown = system::show(&title, &body, &link, &tag).map_err(|error| error.message());
        // Automated runs read this.
        eprintln!("toast {tag}: {shown:?}");
        if let Err(error) = &shown {
            crate::report::note("notification", error);
        }
        shown
    }
    #[cfg(target_os = "android")]
    {
        let shown = crate::android::show_notification(&title, &body, session, profile, &tag);
        if let Err(error) = &shown {
            crate::report::note("notification", error);
        }
        shown
    }
    #[cfg(all(not(windows), not(target_os = "android")))]
    {
        // Automated runs read this.
        eprintln!("toast [{tag}] {title} | {body} | {link}");
        Ok(())
    }
}

/// Announce what is new, unless the user is looking at it.
pub fn update(window: &AppWindow, state: &mut State) {
    let news = state.view.news.clone();
    let seen = std::mem::replace(&mut state.news_seen, news.last().map_or(0, |last| last.number));
    let looking = tray::looking(window);
    for item in news.iter().filter(|item| item.number > seen) {
        let open = item.session == state.view.active && item.profile == state.view.profile;
        if state.settings.toasts && !(looking && open) {
            let _ = show(&item.title, &item.body, &item.session, &item.profile);
            crate::sound::chime();
            tray::call(window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_text_fits_the_layout() {
        let link = Request::link("a&b", "rin");
        let xml = layout("<b> \"x\" & y\u{7}", "", &link, false);
        assert!(xml.contains("<text>&lt;b&gt; &quot;x&quot; &amp; y</text></binding>"), "{xml}");
        assert!(xml.contains("session=a%26b&amp;profile=rin"), "{xml}");
    }
}
