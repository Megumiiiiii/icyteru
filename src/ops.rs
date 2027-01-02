//! One-shot gateway operations on a chat. Each follows the contract of the
//! method of the same name in `shared/hermes.ts`; none of them touch client state.

use std::{sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use crate::{comment::Comment, gateway::Conn};

#[derive(Clone, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub bytes: Arc<Vec<u8>>,
}

impl Attachment {
    pub fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplyTo {
    pub from_user: bool,
    pub excerpt: String,
    pub row_id: Option<i64>,
}

/// Another chat mentioned in a message; Hermes can then read it.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionRef {
    pub id: String,
    pub title: String,
    pub profile: String,
}

/// What the composer holds. It goes back there whenever a send fails.
#[derive(Clone, Default, PartialEq)]
pub struct Draft {
    pub text: String,
    pub files: Vec<Attachment>,
    pub reply: Option<ReplyTo>,
    pub refs: Vec<SessionRef>,
    pub comments: Vec<Comment>,
}

impl From<&str> for Draft {
    fn from(text: &str) -> Self {
        Self { text: text.into(), ..Self::default() }
    }
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
            && self.files.is_empty()
            && self.refs.is_empty()
            && self.comments.is_empty()
    }

    /// Put the pictures of the comments with the files.
    pub fn attach_marks(&mut self) {
        for picture in self.comments.iter().filter_map(|comment| comment.picture.as_ref()) {
            if !self.files.contains(picture) {
                self.files.push(picture.clone());
            }
        }
    }

    /// The text as it goes out, mentioned chats and comments first.
    pub fn body(&self) -> String {
        let refs: Vec<String> =
            self.refs.iter().map(|r| format!("@session:{}/{}", r.profile, r.id)).collect();
        let comments = self.comments.iter().map(Comment::body);
        let parts = [refs.join(" ")].into_iter().chain(comments).chain([self.text.trim().to_string()]);
        parts.filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n")
    }
}

#[derive(Clone)]
pub struct Chat {
    pub conn: Arc<Conn>,
    pub live: String,
    pub stored: String,
    pub profile: String,
}

#[derive(Default)]
pub struct Submit<'a> {
    pub queued: bool,
    /// Admission id of the running turn this prompt should replace.
    pub interrupt: &'a str,
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or("").trim().to_string()
}

fn joined(parts: &[String]) -> String {
    parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join("\n")
}

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Chat {
    async fn rpc(&self, method: &str, mut params: Value) -> Result<Value, String> {
        params["profile"] = self.profile.as_str().into();
        self.conn.rpc(method, params).await
    }

    async fn resume(&self) -> Result<Value, String> {
        self.rpc("session.resume", json!({ "session_id": self.live, "omit_messages": true })).await
    }

    /// Upload one file; returns its prompt reference and, for images, its path.
    async fn stage(&self, file: &Attachment) -> Result<(String, Option<Value>), String> {
        let content = STANDARD.encode(file.bytes.as_slice());
        let (method, params) = if file.is_image() {
            let params = json!({ "session_id": self.live, "content_base64": content, "filename": file.name });
            ("image.attach_bytes", params)
        } else {
            let url = format!("data:{};base64,{content}", file.mime);
            ("file.attach", json!({ "session_id": self.live, "name": file.name, "data_url": url }))
        };
        let mut result = self.rpc(method, params.clone()).await;
        if result.as_ref().is_err_and(|e| e.contains("permission_denied")) {
            // A reconnect can drop the subscription an upload needs.
            let _ = self.resume().await;
            result = self.rpc(method, params).await;
        }
        let result = result?;
        let refused = || match text(&result, "message") {
            message if message.is_empty() => format!("Could not attach {}.", file.name),
            message => message,
        };
        if result["attached"] != true {
            return Err(refused());
        }
        if file.is_image() {
            let path = text(&result, "path");
            if path.is_empty() {
                return Err(refused());
            }
            return Ok((format!("@image:{path}"), Some(json!({ "path": path, "mime": file.mime }))));
        }
        match text(&result, "ref_text") {
            reference if reference.is_empty() => Err(refused()),
            reference => Ok((reference, None)),
        }
    }

    pub async fn submit(&self, draft: &Draft, input_id: &str, options: Submit<'_>) -> Result<Value, String> {
        let mut parts = Vec::new();
        let mut images = Vec::new();
        for file in &draft.files {
            let (reference, image) = self.stage(file).await?;
            parts.push(reference);
            images.extend(image);
        }
        let body = draft.body();
        if !body.is_empty() {
            parts.push(body);
        } else if !images.is_empty() {
            parts.push("What do you see in this image?".into());
        }
        let mut params = json!({ "session_id": self.live, "text": parts.join("\n\n"), "input_id": input_id });
        if !images.is_empty() {
            params["attachments"] = images.into();
        }
        if options.queued {
            params["queued"] = true.into();
        }
        if !options.interrupt.is_empty() {
            params["interrupt_admission_id"] = options.interrupt.into();
        }
        if let Some(reply) = &draft.reply {
            let author = if reply.from_user { "user" } else { "assistant" };
            params["reply_to"] = json!({ "author": author, "excerpt": reply.excerpt });
            match reply.row_id {
                Some(row) => params["reply_to"]["row_id"] = row.into(),
                None => params["reply_to"]["message_id"] = "quote".into(),
            }
        }
        let first = self.rpc("prompt.submit", params.clone()).await;
        let unsupported = |e: &String| {
            let e = e.to_lowercase();
            ["invalid", "unexpected", "unknown param"].iter().any(|word| e.contains(word))
        };
        if !first.as_ref().is_err_and(unsupported) {
            return first;
        }
        // Older gateways refuse the newer fields; drop the newest one present.
        let fields = params.as_object_mut().unwrap();
        for key in ["interrupt_admission_id", "reply_to", "input_id"] {
            if fields.remove(key).is_some() {
                break;
            }
        }
        self.rpc("prompt.submit", params).await
    }

    pub async fn interrupt(&self) -> Result<(), String> {
        self.rpc("session.interrupt", json!({ "session_id": self.live })).await.map(drop)
    }

    /// Generation of the running turn, or `None` when the chat is idle.
    async fn generation(&self) -> Option<i64> {
        let body = self.resume().await.ok()?;
        if body["running"] == false {
            return None;
        }
        body["execution_generation"].as_i64().filter(|g| *g > 0)
    }

    /// Correct the running turn. `false` means there is none to correct, and the
    /// caller must send the text normally instead of losing it.
    pub async fn steer(&self, body: &str, known: i64, redirect: bool) -> Result<bool, String> {
        let mut method = if redirect { "session.redirect" } else { "session.steer" };
        let mut generation = known;
        for _ in 0..3 {
            if generation == 0 {
                match self.generation().await {
                    Some(fresh) => generation = fresh,
                    None => return Ok(false),
                }
            }
            let params = json!({
                "session_id": self.live, "text": body.trim(), "execution_generation": generation
            });
            match self.rpc(method, params).await {
                Ok(result) if result["status"] == "rejected" => return Ok(false),
                Ok(_) => return Ok(true),
                Err(error) if error.contains("not support") || error.contains("ethod not found") => {
                    if method == "session.steer" {
                        return Ok(false);
                    }
                    method = "session.steer";
                }
                Err(error)
                    if ["stale", "invalid_params", "not_found"].iter().any(|word| error.contains(word)) =>
                {
                    generation = 0;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(false)
    }

    pub async fn fences(&self) -> Result<(i64, i64), String> {
        let body = self.resume().await?;
        Ok((body["revision"].as_i64().unwrap_or(0), body["execution_generation"].as_i64().unwrap_or(0)))
    }

    /// Compress the chat. `request` must stay the same across a reconnect: the
    /// gateway then returns its stored receipt instead of compressing twice.
    pub async fn compress(&self, request: &str) -> Result<(String, Option<String>), String> {
        let mut request = request.to_string();
        let mut attempts = 0;
        let result = loop {
            let (revision, generation) = self.fences().await?;
            let mut params = json!({
                "session_id": self.live, "request_id": request, "operation": "compress", "payload": {},
                "expected_revision": revision, "expected_generation": generation
            });
            params["profile"] = self.profile.as_str().into();
            let result = self.conn.rpc_within("session.mutate", params, Duration::from_secs(300)).await;
            if attempts == 0 && result.as_ref().is_err_and(|e| e.contains("stale_")) {
                attempts += 1;
                request = format!("compress:{}", id());
                continue;
            }
            break result?;
        };
        if result["status"] == "pending" {
            return Ok(("Compression is still running on Hermes.".into(), None));
        }
        let note = joined(&[
            text(&result["summary"], "headline"),
            text(&result["summary"], "token_line"),
            text(&result["host_ack"], "output"),
            text(&result, "message"),
        ]);
        let target = Some(text(&result, "target_session_id")).filter(|t| !t.is_empty());
        Ok((if note.is_empty() { "Context compressed.".into() } else { note }, target))
    }

    /// Run a gateway command; returns its notice and a prompt it wants sent.
    pub async fn slash(&self, command: &str) -> Result<(String, Option<String>), String> {
        let command = command.trim().trim_start_matches('/');
        let (name, arg) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
        let result = if name == "goal" {
            // The command worker refuses a chat it does not own; this route does not.
            let params = json!({ "session_id": self.live, "name": "goal", "arg": arg.trim() });
            self.rpc("command.dispatch", params).await?
        } else {
            // Validated against an exact set of parameters: no profile here.
            self.conn.rpc("slash.exec", json!({ "session_id": self.live, "command": command })).await?
        };
        let prompt = [text(&result, "message"), text(&result, "text")].into_iter().find(|t| !t.is_empty());
        if matches!(result["type"].as_str(), Some("send" | "skill")) && prompt.is_some() {
            return Ok((text(&result, "notice"), prompt));
        }
        let note = joined(&[text(&result, "output"), text(&result, "notice"), text(&result, "warning")]);
        Ok((if note.is_empty() { format!("/{name}: no output") } else { note }, None))
    }

    pub async fn set_model(&self, pick: &ModelPick) -> Result<ModelChange, String> {
        let (revision, generation) = self.fences().await?;
        let mut payload = json!({ "model": pick.model });
        if !pick.provider.is_empty() {
            payload["provider"] = pick.provider.as_str().into();
        }
        if !pick.confirm.is_empty() {
            payload["confirm"] = pick.confirm.as_str().into();
        }
        let params = json!({
            "session_id": self.live, "request_id": format!("model:{}", id()), "operation": "model",
            "payload": payload, "expected_revision": revision, "expected_generation": generation
        });
        let result = self.rpc("session.mutate", params).await?;
        match result["status"].as_str() {
            Some("confirmation_required") => {
                let confirm = text(&result, "confirm");
                if confirm.is_empty() {
                    return Err("Hermes asked for confirmation but sent no token.".into());
                }
                let message = match text(&result, "confirm_message") {
                    message if message.is_empty() => "This model needs confirmation on Hermes.".into(),
                    message => message,
                };
                Ok(ModelChange::Confirm(message, ModelPick { confirm, ..pick.clone() }))
            }
            Some("deferred") => {
                let model = match text(&result, "model") {
                    value if value.is_empty() => pick.model.clone(),
                    value => value,
                };
                Ok(ModelChange::Deferred { model })
            }
            Some("refused" | "failed") => {
                let detail = joined(&[text(&result, "detail"), text(&result, "message")]);
                Err(if detail.is_empty() { "Hermes did not change the model.".into() } else { detail })
            }
            _ => {
                let or = |key: &str, asked: &str| match text(&result, key) {
                    value if value.is_empty() => asked.to_string(),
                    value => value,
                };
                Ok(ModelChange::Done {
                    model: or("model", &pick.model),
                    provider: or("provider", &pick.provider),
                })
            }
        }
    }

    /// Go on in another folder; returns where the chat is now.
    pub async fn move_to(&self, folder: &str) -> Result<Value, String> {
        let (revision, generation) = self.fences().await?;
        let params = json!({
            "session_id": self.live, "request_id": format!("workspace:{}", id()), "operation": "workspace",
            "payload": { "cwd": folder }, "expected_revision": revision, "expected_generation": generation
        });
        self.rpc("session.mutate", params).await?;
        Ok(self.resume().await?["info"].take())
    }

    /// Copy the chat into a new one; returns its id.
    pub async fn branch(&self) -> Result<String, String> {
        let (revision, generation) = self.fences().await?;
        let params = json!({
            "session_id": self.live, "request_id": format!("branch:{}", id()), "operation": "branch",
            "payload": {}, "expected_revision": revision, "expected_generation": generation
        });
        let result = self.rpc("session.mutate", params).await?;
        let made = [&result, &result["result"]].into_iter().map(|r| text(r, "branched_session_id"));
        made.into_iter()
            .find(|made| !made.is_empty())
            .ok_or_else(|| "Hermes did not return the new chat.".into())
    }

    pub async fn set_reasoning(&self, level: &str) -> Result<String, String> {
        let params = json!({
            "session_id": self.live, "key": "reasoning", "value": level, "scope": "session"
        });
        let result = self.rpc("config.set", params).await?;
        if level == "reset" {
            return Ok(String::new());
        }
        Ok(result["value"].as_str().unwrap_or(level).to_string())
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct ModelPick {
    pub model: String,
    pub provider: String,
    pub confirm: String,
}

pub enum ModelChange {
    Done {
        model: String,
        provider: String,
    },
    /// A pick sent during a running turn: the gateway applies it at the next boundary (and may ask
    /// for confirmation then, as a session.updated event).
    Deferred {
        model: String,
    },
    Confirm(String, ModelPick),
}

/// The effort chosen for this chat (empty when inherited) and the profile default.
pub async fn reasoning(conn: &Conn, live: Option<&str>, profile: &str) -> (String, String) {
    let read = |params: Value| async move { conn.rpc("config.get", params).await.unwrap_or(Value::Null) };
    let global = read(json!({ "key": "reasoning", "profile": profile })).await;
    let session = match live {
        Some(live) => read(json!({ "session_id": live, "key": "reasoning", "profile": profile })).await,
        None => Value::Null,
    };
    let chosen = if session["explicit"] == false { String::new() } else { text(&session, "value") };
    let global = [text(&global, "global"), text(&global, "value")].into_iter().find(|v| !v.is_empty());
    (chosen, global.unwrap_or_default())
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelChoice {
    pub id: String,
    pub label: String,
    pub provider: String,
    pub provider_id: String,
}

#[derive(Clone, Default)]
pub struct Inventory {
    pub model: String,
    pub provider: String,
    pub choices: Vec<ModelChoice>,
}

/// The socket call knows the chat's own provider; REST only knows the default.
pub async fn inventory(conn: &Conn, live: Option<&str>, profile: &str) -> Result<Inventory, String> {
    if let Some(live) = live
        && let Ok(body) = conn.rpc("model.options", json!({ "session_id": live, "profile": profile })).await
    {
        let inventory = inventory_from(&body);
        if !inventory.choices.is_empty() {
            return Ok(inventory);
        }
    }
    let profile: String = url::form_urlencoded::byte_serialize(profile.as_bytes()).collect();
    let body = conn.get_json(&format!("/api/model/options?profile={profile}&explicit_only=1")).await?;
    Ok(inventory_from(&body))
}

pub fn inventory_from(body: &Value) -> Inventory {
    let first = |value: &Value, keys: &[&str]| {
        keys.iter().map(|key| text(value, key)).find(|v| !v.is_empty()).unwrap_or_default()
    };
    let mut choices = Vec::new();
    for provider in body["providers"].as_array().into_iter().flatten() {
        let name = first(provider, &["name", "slug", "id", "provider"]);
        let slug = first(provider, &["slug", "id", "provider", "name"]);
        let models = ["models", "available_models", "curated"].iter().find_map(|k| provider[*k].as_array());
        for model in models.into_iter().flatten() {
            let id =
                model.as_str().map(str::to_string).unwrap_or_else(|| first(model, &["id", "name", "model"]));
            if id.is_empty() {
                continue;
            }
            let label =
                Some(first(model, &["label", "name"])).filter(|l| !l.is_empty()).unwrap_or(id.clone());
            choices.push(ModelChoice { id, label, provider: name.clone(), provider_id: slug.clone() });
        }
    }
    Inventory { model: first(body, &["model", "default"]), provider: text(body, "provider"), choices }
}

/// What is left of a provider's tightest usage window.
#[derive(Clone, Debug, PartialEq)]
pub struct Quota {
    pub provider: String,
    pub remaining: u8,
    /// RFC 3339, or empty.
    pub resets: String,
}

/// The second value is true while the gateway still reads some provider's usage
/// in the background; asking again a moment later then returns it.
pub async fn quotas(conn: &Conn, profile: &str) -> (Vec<Quota>, bool) {
    let profile: String = url::form_urlencoded::byte_serialize(profile.as_bytes()).collect();
    let path = format!("/api/model/options?profile={profile}");
    let Ok(body) = conn.get_json(&format!("{path}&explicit_only=1")).await else { return (vec![], false) };
    let pending = body["providers"].as_array().into_iter().flatten().any(|p| p["usage_pending"] == true);
    let mut quotas = quotas_from(&body);
    let providers = body["providers"].as_array().into_iter().flatten();
    // Some providers are only asked for their usage when a picker wants it.
    if providers.into_iter().any(|p| p["usage"]["on_demand"] == true)
        && let Ok(extra) = conn.get_json(&format!("{path}&picker_usage=1")).await
    {
        let extra = quotas_from(&extra);
        quotas.retain(|q| !extra.iter().any(|e| e.provider == q.provider));
        quotas.extend(extra);
    }
    (quotas, pending)
}

fn quotas_from(body: &Value) -> Vec<Quota> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let mut quotas = Vec::new();
    for provider in list(&body["providers"]) {
        let slug = text(&provider, "slug").to_lowercase();
        let usage = &provider["usage"];
        let mut windows = list(&usage["windows"]);
        if windows.is_empty() {
            // The last good reading, sent when a newer one could not be had.
            windows = list(&usage["last_known"]["windows"]);
        }
        windows.extend(list(&usage["accounts"]).iter().flat_map(|account| list(&account["windows"])));
        let past = |at: &str| chrono::DateTime::parse_from_rfc3339(at).is_ok_and(|t| t < chrono::Utc::now());
        let used = windows.iter().filter_map(|w| {
            let resets = text(w, "resets_at");
            (!past(&resets)).then_some((100.0 - w["used_percent"].as_f64()?, resets))
        });
        let mut left: Vec<(f64, String)> = used.collect();
        if left.is_empty() {
            for gauge in list(&provider["plan_usage"]["gauges"]) {
                let at = gauge["resets_at_ms"].as_i64().and_then(chrono::DateTime::from_timestamp_millis);
                if let Some(fraction) = gauge["left_fraction"].as_f64() {
                    left.push((fraction * 100.0, at.map(|t| t.to_rfc3339()).unwrap_or_default()));
                }
            }
        }
        if let Some((remaining, resets)) = left.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))
            && !slug.is_empty()
        {
            let remaining = remaining.round().clamp(0.0, 100.0) as u8;
            quotas.push(Quota { provider: slug, remaining, resets });
        }
    }
    quotas
}

/// Ids match with or without their leading provider segment.
pub fn same_model(a: &str, b: &str) -> bool {
    let bare = |id: &str| id.split_once('/').map(|(_, rest)| rest.to_string()).unwrap_or(id.to_string());
    let (a, b) = (a.trim().to_lowercase(), b.trim().to_lowercase());
    !a.is_empty() && !b.is_empty() && (a == b || bare(&a) == b || a == bare(&b) || bare(&a) == bare(&b))
}

impl ModelChoice {
    pub fn is_current(&self, model: &str, provider: &str) -> bool {
        let (slug, name) = (self.provider_id.to_lowercase(), self.provider.to_lowercase());
        let provider = provider.to_lowercase();
        same_model(&self.id, model)
            && (provider.is_empty()
                || name == provider
                || slug.contains(&provider)
                || (!slug.is_empty() && provider.contains(&slug)))
    }
}

/// Shrink a large picture before upload, keeping the original when that does not help.
pub fn compress_image(file: Attachment) -> Attachment {
    const SIDE: u32 = 2048;
    const BYTES: usize = 900 * 1024;
    if !matches!(file.mime.as_str(), "image/png" | "image/jpeg" | "image/webp") {
        return file;
    }
    let Ok(picture) = image::load_from_memory(&file.bytes) else { return file };
    let large = picture.width() > SIDE || picture.height() > SIDE;
    if !large && file.bytes.len() <= BYTES {
        return file;
    }
    let picture =
        if large { picture.resize(SIDE, SIDE, image::imageops::FilterType::Triangle) } else { picture };
    let transparent = picture.color().has_alpha() && picture.to_rgba8().pixels().any(|p| p[3] < 255);
    let mut bytes = std::io::Cursor::new(Vec::new());
    let (mime, extension, written) = if transparent {
        ("image/png", "png", picture.write_to(&mut bytes, image::ImageFormat::Png))
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 86);
        ("image/jpeg", "jpg", picture.to_rgb8().write_with_encoder(encoder))
    };
    let bytes = bytes.into_inner();
    if written.is_err() || bytes.len() >= file.bytes.len() {
        return file;
    }
    let stem =
        file.name.rsplit_once('.').map(|(stem, _)| stem).filter(|s| !s.is_empty()).unwrap_or(&file.name);
    Attachment { name: format!("{stem}.{extension}"), mime: mime.into(), bytes: Arc::new(bytes) }
}

pub fn mime_of(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Read a picked or dropped file, within the same limits as the main app.
pub fn read_file(path: &std::path::Path) -> Result<Attachment, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mime = mime_of(&name);
    let limit = if mime.starts_with("image/") { 20 } else { 50 };
    let info = std::fs::metadata(path).map_err(|_| format!("Could not read {name}."))?;
    if !info.is_file() {
        return Err(format!("{name} is not a file."));
    }
    if info.len() > limit * 1024 * 1024 {
        return Err(format!("{name} is larger than {limit} MB."));
    }
    let bytes = std::fs::read(path).map_err(|_| format!("Could not read {name}."))?;
    Ok(compress_image(Attachment { name, mime: mime.into(), bytes: Arc::new(bytes) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(side: u32, alpha: u8) -> Attachment {
        let noise = |x: u32, y: u32| (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) as u8;
        let image = image::RgbaImage::from_fn(side, side, |x, y| {
            image::Rgba([noise(x, y), noise(y, x), noise(x + y, x), alpha])
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        Attachment {
            name: "foto.asli.png".into(),
            mime: "image/png".into(),
            bytes: Arc::new(bytes.into_inner()),
        }
    }

    #[test]
    fn only_large_pictures_are_shrunk() {
        let small = picture(64, 255);
        assert!(compress_image(small.clone()) == small);
        let large = compress_image(picture(2200, 255));
        assert_eq!((large.name.as_str(), large.mime.as_str()), ("foto.asli.jpg", "image/jpeg"));
        assert_eq!(image::load_from_memory(&large.bytes).unwrap().width(), 2048);
        let clear = compress_image(picture(2200, 90));
        assert_eq!(clear.mime, "image/png");
    }

    #[test]
    fn the_tightest_window_counts() {
        let body = json!({ "providers": [
            { "slug": "Anthropic", "usage": {
                "windows": [{ "used_percent": 20 }, { "used_percent": 99, "resets_at": "2020-01-01T00:00:00Z" }],
                "accounts": [{ "windows": [{ "used_percent": 63.4, "resets_at": "2999-01-01T00:00:00Z" }] }] } },
            { "slug": "lama", "usage": { "windows": [], "last_known": { "windows": [{ "used_percent": 10 }] } } },
            { "slug": "nous", "plan_usage": { "gauges": [{ "left_fraction": 0.5 }] } },
            { "slug": "kosong" },
        ]});
        let found: Vec<_> = quotas_from(&body).into_iter().map(|q| (q.provider, q.remaining)).collect();
        assert_eq!(found, [("anthropic".into(), 37), ("lama".into(), 90), ("nous".into(), 50)]);
    }

    #[test]
    fn mentioned_chats_lead_the_text() {
        let chat = SessionRef { id: "a1".into(), title: "Judul".into(), profile: "default".into() };
        let draft = Draft { text: " cek ini ".into(), refs: vec![chat], ..Draft::default() };
        assert_eq!(draft.body(), "@session:default/a1\n\ncek ini");
    }

    #[test]
    fn the_current_model_is_matched_by_provider_too() {
        let body = json!({ "model": "opencode-go/ds", "provider": "opencode-go", "providers": [
            { "name": "Nous", "slug": "nous", "models": ["ds"] },
            { "name": "OpenCode Go", "slug": "opencode-go", "models": [{ "id": "ds", "label": "DS" }, {}] },
        ]});
        let inventory = inventory_from(&body);
        let current: Vec<_> = inventory
            .choices
            .iter()
            .filter(|c| c.is_current(&inventory.model, &inventory.provider))
            .collect();
        assert_eq!(inventory.choices.len(), 2);
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].label, "DS");
    }
}
