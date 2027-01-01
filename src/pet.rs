//! The pet: a small figure over the chat that shows what Hermes is doing.
//! The pictures are from petdex.dev. The gateway fetches and keeps them, and
//! remembers which one every agent has; Hermes desktop shows the same one.

use std::{
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use base64::Engine;
use image::imageops;
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, Rgba8Pixel, SharedPixelBuffer, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::{Shared, State},
    client::{Command, View, rows_of},
    gateway::Conn,
    transcript::{Message, todos_of},
    ui::{AppWindow, PetItem, PetPair},
};

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// One picture on a sheet of petdex, in pixels.
const CELL: (u32, u32) = (192, 208);
/// One round of a movement, as petdex plays it.
const ROUND: Duration = Duration::from_millis(1100);
/// The sizes that can be chosen; Hermes itself allows more than fits a window.
const SIZES: (f32, f32) = (0.2, 1.0);
/// The movements of a sheet from top to bottom, for a gateway that does not name them.
const ROWS: [&str; 9] =
    ["idle", "running-right", "running-left", "waving", "jumping", "failed", "waiting", "running", "review"];

/// The pet of an agent, no larger than it is shown.
#[derive(Clone, Debug)]
pub struct Sheet {
    pub slug: String,
    pub name: String,
    pub scale: f32,
    revision: String,
    /// How much the pictures were made smaller.
    factor: f32,
    /// The pictures of every movement; the colours are multiplied with their alpha.
    rows: HashMap<String, Vec<Pixels>>,
}

impl Sheet {
    fn row(&self, mood: &str) -> &[Pixels] {
        let old = match mood {
            "running" | "running-left" | "running-right" => "run",
            "waving" => "wave",
            "jumping" => "jump",
            other => other,
        };
        let near = if mood.starts_with("running-") { "running" } else { mood };
        let row = [mood, near, old, "idle"].iter().find_map(|name| self.rows.get(*name));
        row.map_or(&[], Vec::as_slice)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub slug: String,
    pub name: String,
    pub url: String,
    pub installed: bool,
    curated: bool,
}

/// The pets to choose from.
#[derive(Clone, Debug, Default)]
pub struct Pets {
    /// Only while they are shown.
    pub open: bool,
    pub loading: bool,
    pub error: String,
    /// The one that is being fetched or removed.
    pub busy: String,
    pub enabled: bool,
    pub active: String,
    pub list: Arc<Vec<Entry>>,
    /// None for one that has no picture.
    pub thumbs: HashMap<String, Option<Pixels>>,
}

pub fn list_from(body: &Value) -> Vec<Entry> {
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or("").trim().to_string();
    let entry = |row: &Value| Entry {
        slug: text(row, "slug"),
        name: text(row, "displayName"),
        url: text(row, "spritesheetUrl"),
        installed: row["installed"] == true,
        curated: row["curated"] == true,
    };
    rows_of(body, &["pets"]).iter().map(entry).filter(|entry| !entry.slug.is_empty()).collect()
}

fn shrink(picture: &image::RgbaImage, at: (u32, u32), size: (u32, u32)) -> Pixels {
    let mut cell = imageops::crop_imm(picture, at.0, at.1, CELL.0, CELL.1).to_image();
    // Otherwise the hidden colour of clear pixels shows as an edge.
    for pixel in cell.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        (0..3).for_each(|i| pixel[i] = (u16::from(pixel[i]) * alpha / 255) as u8);
    }
    let small = if size == CELL {
        cell
    } else {
        imageops::resize(&cell, size.0, size.1, imageops::FilterType::Triangle)
    };
    Pixels::clone_from_slice(small.as_raw(), size.0, size.1)
}

/// The movements of a sheet. A row ends at its first empty picture.
fn cut(sheet: &[u8], names: &[String], factor: f32) -> Result<HashMap<String, Vec<Pixels>>, String> {
    let explain = |error: image::ImageError| format!("Could not read the pet: {error}");
    let reader = || {
        let reader = image::ImageReader::new(std::io::Cursor::new(sheet)).with_guessed_format();
        reader.map_err(|error| error.to_string())
    };
    let (width, height) = reader()?.into_dimensions().map_err(explain)?;
    if width < CELL.0 || height < CELL.1 || width > 4096 || height > 4096 {
        return Err("The pet has a size that is not known.".into());
    }
    let picture = reader()?.decode().map_err(explain)?.into_rgba8();
    let part = |length: u32| ((length as f32 * factor).round() as u32).max(1);
    let size = (part(CELL.0), part(CELL.1));
    let row = |(index, name): (usize, &String)| {
        let top = index as u32 * CELL.1;
        if top + CELL.1 > height {
            return None;
        }
        let filled = |left: &u32| {
            let cell = imageops::crop_imm(&picture, *left, top, CELL.0, CELL.1);
            cell.to_image().pixels().any(|pixel| pixel[3] > 16)
        };
        let places = (0..width / CELL.0).map(|column| column * CELL.0).take_while(filled);
        let pictures: Vec<Pixels> = places.map(|left| shrink(&picture, (left, top), size)).collect();
        (!pictures.is_empty()).then(|| (name.clone(), pictures))
    };
    Ok(names.iter().enumerate().filter_map(row).collect())
}

fn bytes(encoded: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|error| error.to_string())
}

/// The pet of an agent, or the one that is there already when nothing changed.
pub async fn load(
    conn: &Conn,
    profile: &str,
    density: f32,
    have: Option<Arc<Sheet>>,
) -> Result<Option<Arc<Sheet>>, String> {
    let meta = conn.rpc("pet.info.meta", json!({ "profile": profile })).await?;
    if meta["enabled"] != true {
        return Ok(None);
    }
    let revision = meta["spritesheetRevision"].as_str().unwrap_or("").to_string();
    let scale = (meta["scale"].as_f64().unwrap_or(0.33) as f32).clamp(SIZES.0, SIZES.1);
    let factor = (scale * density).min(1.0);
    let slug = meta["slug"].as_str().unwrap_or("").to_string();
    if let Some(have) = have.filter(|have| have.slug == slug && have.revision == revision) {
        if have.factor == factor {
            let same = have.scale == scale;
            return Ok(Some(if same { have } else { Arc::new(Sheet { scale, ..(*have).clone() }) }));
        }
    }
    let info = conn.rpc("pet.info", json!({ "profile": profile })).await?;
    let work = move || {
        let named: Vec<String> = info["stateRows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        let named = if named.is_empty() { ROWS.map(String::from).to_vec() } else { named };
        let sheet = bytes(info["spritesheetBase64"].as_str().unwrap_or(""))?;
        let rows = cut(&sheet, &named, factor)?;
        let name = info["displayName"].as_str().unwrap_or(&slug).to_string();
        Ok(Some(Arc::new(Sheet { slug, name, scale, revision, factor, rows })))
    };
    tokio::task::spawn_blocking(work).await.map_err(|error| error.to_string())?
}

pub async fn thumb(conn: &Conn, profile: &str, entry: &Entry) -> Option<Pixels> {
    let params = json!({ "profile": profile, "slug": entry.slug, "url": entry.url });
    let body = conn.rpc("pet.thumb", params).await.ok()?;
    let data = bytes(body["dataUri"].as_str()?.split_once(";base64,")?.1).ok()?;
    let picture = image::load_from_memory(&data).ok()?.thumbnail(96, 104).into_rgba8();
    Some(Pixels::clone_from_slice(picture.as_raw(), picture.width(), picture.height()))
}

/// Show the pet again that was put away.
pub async fn wake(conn: &Conn, profile: &str) -> Result<String, String> {
    let body = conn.rpc("pet.gallery", json!({ "profile": profile, "localOnly": true })).await?;
    let list = list_from(&body);
    let active = body["active"].as_str().unwrap_or("");
    let pet = list.iter().find(|pet| pet.slug == active).or(list.iter().find(|pet| pet.installed));
    let slug = pet.ok_or("Choose a pet first.")?.slug.clone();
    conn.rpc("pet.select", json!({ "profile": profile, "slug": slug })).await?;
    Ok(slug)
}

pub fn explain(error: &str) -> String {
    if error.contains("unknown method") { "This Hermes does not have pets yet.".into() } else { error.into() }
}

/// Where to walk to from `at`, as parts of `room` pixels, and where to after
/// that: at an end it turns around and walks the rest of the way back. None
/// where there is too little room to walk in.
fn stroll(at: f32, room: f32, dice: u32) -> Option<(f32, Option<f32>)> {
    if room < 120.0 {
        return None;
    }
    let far = (30.0 + (dice >> 1) as f32 % 80.0).min(room * 0.8) / room;
    let to = if dice & 1 == 0 { at + far } else { at - far };
    Some(match to {
        to if to < 0.0 => (0.0, Some(-to)),
        to if to > 1.0 => (1.0, Some(2.0 - to)),
        to => (to, None),
    })
}

fn dice() -> u32 {
    uuid::Uuid::new_v4().as_u128() as u32
}

/// What Hermes does right now, as a movement.
fn mood(view: &View) -> &'static str {
    if view.prompt.is_some() {
        return "waiting";
    }
    if !view.streaming {
        return "idle";
    }
    let Some(last) = view.messages.last().filter(|message| message.pending) else { return "review" };
    let thinks = last.text.is_empty() || last.thoughts.last().is_some_and(|t| t.at == last.text.len());
    match last.tools.iter().any(|tool| tool.running) {
        false if thinks => "review",
        _ => "running",
    }
}

/// How a turn ended.
fn ending(last: &Message) -> &'static str {
    let tools: Vec<_> = last.tools.iter().collect();
    match todos_of(&tools) {
        _ if !last.error.is_empty() => "failed",
        Some(steps) if !steps.is_empty() && steps.iter().all(|step| step.state >= crate::agents::DONE) => {
            "jumping"
        }
        _ => "waving",
    }
}

/// The pet on the screen, and the list to choose from.
#[derive(Default)]
pub struct Keeper {
    clock: slint::Timer,
    density: f32,
    /// What is shown, and which picture of it.
    mood: &'static str,
    at: usize,
    /// Shown for a moment, whatever else happens.
    passing: Option<(&'static str, Instant)>,
    carried: Option<&'static str>,
    /// Runs only while it walks.
    legs: slint::Timer,
    walk: Option<Walk>,
    /// When it walks again.
    rest: Option<Instant>,
    filter: String,
    pairs: Rc<VecModel<PetPair>>,
}

struct Walk {
    to: f32,
    back: Option<f32>,
    last: Instant,
}

impl Keeper {
    fn stand(&mut self) {
        self.legs.stop();
        (self.walk, self.rest) = (None, None);
    }

    /// Think about walking; which way it goes, once it does.
    fn wander(&mut self, window: &AppWindow) -> Option<&'static str> {
        let at = window.get_pet_at_x();
        if self.walk.is_none() {
            let pause = || Instant::now() + Duration::from_millis(u64::from(5_000 + dice() % 10_000));
            if Instant::now() < *self.rest.get_or_insert_with(pause) {
                return None;
            }
            self.rest = None;
            let (to, back) = stroll(at, window.get_pet_room(), dice())?;
            self.walk = Some(Walk { to, back, last: Instant::now() });
            self.legs.restart();
        }
        self.walk.as_ref().map(|walk| if walk.to < at { "running-left" } else { "running-right" })
    }
    fn pass(&mut self, mood: &'static str) {
        self.passing = Some((mood, Instant::now() + ROUND * 2));
    }
}

/// A bit further on the way.
fn walk(window: &AppWindow, pet: &mut Keeper) {
    let speed = 80.0 * window.get_pet_scale() / window.get_pet_room().max(1.0);
    let Some(walk) = pet.walk.as_mut().filter(|_| !window.get_pet_hovered()) else { return pet.stand() };
    // Not in one leap after the computer slept.
    let far = speed * walk.last.elapsed().as_secs_f32().min(0.1);
    walk.last = Instant::now();
    let left = walk.to - window.get_pet_at_x();
    if left.abs() <= far {
        window.set_pet_at_x(walk.to);
        let Some(back) = walk.back.take() else { return pet.stand() };
        walk.to = back;
        return;
    }
    window.set_pet_at_x(window.get_pet_at_x() + far.copysign(left));
}

/// The next picture.
fn step(window: &AppWindow, state: &mut State) {
    tell_density(window, state);
    let Some(sheet) = state.view.pet.clone() else {
        state.pet.stand();
        return state.pet.clock.stop();
    };
    #[cfg(not(target_os = "android"))]
    let gone = {
        use slint::winit_030::WinitWindowAccessor;
        window.window().with_winit_window(|native| native.is_minimized() == Some(true))
    };
    #[cfg(target_os = "android")]
    let gone = Some(!crate::android::is_foreground());
    if !window.window().is_visible() || gone == Some(true) || !window.get_pet_seen() {
        return state.pet.stand();
    }
    let pet = &mut state.pet;
    pet.passing = pet.passing.filter(|(_, until)| Instant::now() < *until);
    let mut now = pet.carried.or(pet.passing.map(|(mood, _)| mood)).unwrap_or_else(|| mood(&state.view));
    if now == "idle" && state.settings.pet_roams && !window.get_pet_hovered() {
        now = pet.wander(window).unwrap_or(now);
    } else {
        pet.stand();
    }
    pet.at = if now == pet.mood { pet.at + 1 } else { 0 };
    pet.mood = now;
    let pictures = sheet.row(now);
    if pictures.is_empty() {
        return;
    }
    window.set_pet_frame(slint::Image::from_rgba8_premultiplied(pictures[pet.at % pictures.len()].clone()));
    // Small slow steps: the feet of a run would slide over the ground.
    let round = if pet.walk.is_some() { ROUND * 8 / 5 } else { ROUND };
    let pause = round / pictures.len() as u32;
    if pet.clock.interval() != pause {
        pet.clock.set_interval(pause);
    }
}

fn tell_density(window: &AppWindow, state: &mut State) {
    let density = window.window().scale_factor();
    if (density - state.pet.density).abs() > 0.01
        && let Some(commands) = &state.commands
    {
        state.pet.density = density;
        let _ = commands.send(Command::PetDensity(density));
    }
}

fn paint_pet(window: &AppWindow, state: &mut State) {
    let sheet = state.view.pet.clone();
    window.set_pet_on(sheet.is_some());
    window.set_pet_name(sheet.as_ref().map_or("", |sheet| sheet.name.as_str()).into());
    match sheet {
        Some(sheet) => {
            window.set_pet_scale(sheet.scale);
            // Drawn at once: the clock would leave the old one, or nothing, for a moment.
            state.pet.mood = "";
            if !state.pet.clock.running() {
                state.pet.clock.restart();
            }
        }
        None => {
            window.set_pet_frame(Default::default());
            window.set_pet_hovered(false);
            state.pet.clock.stop();
        }
    }
}

fn picture(thumbs: &HashMap<String, Option<Pixels>>, slug: &str) -> Option<slint::Image> {
    Some(slint::Image::from_rgba8(thumbs.get(slug)?.clone()?))
}

fn item(pets: &Pets, entry: &Entry) -> PetItem {
    let picture = picture(&pets.thumbs, &entry.slug);
    PetItem {
        slug: entry.slug.as_str().into(),
        name: if entry.name.is_empty() { entry.slug.as_str() } else { entry.name.as_str() }.into(),
        installed: entry.installed,
        active: pets.enabled && pets.active == entry.slug,
        busy: pets.busy == entry.slug,
        has_picture: picture.is_some(),
        picture: picture.unwrap_or_default(),
    }
}

/// The pets that fit the words, the own ones first.
fn found<'a>(pets: &'a Pets, filter: &str) -> Vec<&'a Entry> {
    let wanted = filter.trim().to_lowercase();
    let mut found: Vec<(bool, &Entry)> = pets
        .list
        .iter()
        .filter_map(|entry| {
            let name = entry.name.to_lowercase();
            let fits = name.contains(&wanted) || entry.slug.contains(&wanted);
            fits.then(|| (name.starts_with(&wanted) || entry.slug.starts_with(&wanted), entry))
        })
        .collect();
    found.sort_by_key(|(starts, entry)| {
        (entry.slug != pets.active, !entry.installed, !starts, !entry.curated)
    });
    found.into_iter().map(|(_, entry)| entry).collect()
}

fn paint_list(window: &AppWindow, state: &State) {
    let pets = &state.view.pets;
    let found = found(pets, &state.pet.filter);
    let count = found.len();
    let pairs = found.chunks(2).map(|pair| PetPair {
        left: item(pets, pair[0]),
        right: pair.get(1).map(|entry| item(pets, entry)).unwrap_or_default(),
    });
    state.pet.pairs.set_vec(pairs.collect::<Vec<_>>());
    window.set_pets_note(match count {
        _ if !pets.error.is_empty() => explain(&pets.error).into(),
        _ if pets.loading => "Loading the pets…".into(),
        0 if !pets.list.is_empty() => "No pet has that name".into(),
        0 => "petdex.dev could not be reached".into(),
        1 => "1 pet from petdex.dev".into(),
        _ => format!("{count} pets from petdex.dev").into(),
    });
    window.set_pets_failed(!pets.error.is_empty());
}

/// Only pictures came or went.
fn paint_thumbs(state: &State) {
    let (pairs, thumbs) = (&state.pet.pairs, &state.view.pets.thumbs);
    for index in 0..pairs.row_count() {
        let Some(mut pair) = pairs.row_data(index) else { continue };
        let mut changed = false;
        for item in [&mut pair.left, &mut pair.right] {
            let has = thumbs.get(item.slug.as_str()).is_some_and(Option::is_some);
            if has != item.has_picture {
                item.picture = picture(thumbs, &item.slug).unwrap_or_default();
                (item.has_picture, changed) = (has, true);
            }
        }
        if changed {
            pairs.set_row_data(index, pair);
        }
    }
}

pub fn update(window: &AppWindow, state: &mut State, previous: &View) {
    tell_density(window, state);
    let view = &state.view;
    if previous.streaming && !view.streaming && previous.active == view.active {
        // Not after a chat that was only being read again.
        if let Some(last) = view.messages.last().filter(|m| m.role == crate::transcript::Role::Assistant) {
            state.pet.pass(ending(last));
        }
    }
    let same = match (&state.view.pet, &previous.pet) {
        (Some(new), Some(old)) => Arc::ptr_eq(new, old),
        (new, old) => new.is_none() && old.is_none(),
    };
    if !same {
        paint_pet(window, state);
    }
    if !same || state.view.notice != previous.notice || state.view.pets.error != previous.pets.error {
        window.set_pet_wished(state.view.pet.is_some());
    }
    let (new, old) = (&state.view.pets, &previous.pets);
    if Arc::ptr_eq(new, old) {
        return;
    }
    let listed = Arc::ptr_eq(&new.list, &old.list)
        && (&new.active, new.enabled, &new.busy, &new.error, new.loading)
            == (&old.active, old.enabled, &old.busy, &old.error, old.loading);
    if listed { paint_thumbs(state) } else { paint_list(window, state) }
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    {
        let mut state = state.borrow_mut();
        window.set_pets(state.pet.pairs.clone().into());
        window.set_pet_at_x(state.settings.pet_at.0);
        window.set_pet_at_y(state.settings.pet_at.1);
        window.set_pet_roams(state.settings.pet_roams);
        state.pet.mood = "";
    }
    let (weak, shared) = (window.as_weak(), state.clone());
    state.borrow().pet.clock.start(slint::TimerMode::Repeated, ROUND / 6, move || {
        if let Some(window) = weak.upgrade() {
            step(&window, &mut shared.borrow_mut());
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    let legs = &state.borrow().pet.legs;
    legs.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
        if let Some(window) = weak.upgrade() {
            walk(&window, &mut shared.borrow_mut().pet);
        }
    });
    legs.stop();
    let shared = state.clone();
    window.on_pet_roam(move |on| {
        let mut state = shared.borrow_mut();
        state.settings.pet_roams = on;
        let _ = state.settings.save();
    });
    let shared = state.clone();
    window.on_pet_carried(move |way| {
        shared.borrow_mut().pet.carried = Some(if way < 0 { "running-left" } else { "running-right" });
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_pet_dropped(move |moved| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        state.pet.carried = None;
        if moved {
            state.settings.pet_at = (window.get_pet_at_x(), window.get_pet_at_y());
            let _ = state.settings.save();
        } else {
            state.pet.pass("waving");
        }
    });
    let tx = commands.clone();
    window.on_pet_turn(move |on| drop(tx.send(Command::ShowPet(on))));
    let (weak, tx) = (window.as_weak(), commands.clone());
    window.on_pet_size(move |part, done| {
        let scale = SIZES.0 + part * (SIZES.1 - SIZES.0);
        weak.unwrap().set_pet_scale(scale);
        if done {
            let _ = tx.send(Command::PetScale(scale));
        }
    });
    let (shared, tx) = (state.clone(), commands.clone());
    window.on_pets_visible(move |open| {
        shared.borrow_mut().pet.filter.clear();
        let _ = tx.send(Command::ShowPets(open));
    });
    let tx = commands.clone();
    window.on_pet_wanted(move |slug| drop(tx.send(Command::PetThumb(slug.into()))));
    let tx = commands.clone();
    window.on_pet_use(move |slug| drop(tx.send(Command::UsePet(slug.into()))));
    let tx = commands.clone();
    window.on_pet_remove(move |slug| drop(tx.send(Command::RemovePet(slug.into()))));
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_pets_search(move |text| {
        let mut state = shared.borrow_mut();
        state.pet.filter = text.into();
        paint_list(&weak.unwrap(), &state);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet with `rows` rows of three pictures, encoded.
    fn sheet(rows: u32) -> Vec<u8> {
        let picture = image::RgbaImage::from_fn(CELL.0 * 8, CELL.1 * rows, |x, _| {
            image::Rgba(if x < CELL.0 * 3 { [200, 100, 0, 128] } else { [255, 255, 255, 0] })
        });
        let mut bytes = std::io::Cursor::new(vec![]);
        picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    fn pet(rows: HashMap<String, Vec<Pixels>>) -> Sheet {
        Sheet { slug: "a".into(), name: "A".into(), scale: 0.33, revision: "1".into(), factor: 0.5, rows }
    }

    #[test]
    fn a_sheet_is_cut_into_small_pictures() {
        let names = ROWS.map(String::from);
        let rows = cut(&sheet(9), &names, 0.5).unwrap();
        assert_eq!((rows.len(), rows["idle"].len()), (9, 3));
        let first = &rows["review"][0];
        assert_eq!((first.width(), first.height()), (96, 104));
        let pixel = first.as_slice()[50];
        assert_eq!((pixel.r, pixel.g, pixel.b, pixel.a), (100, 50, 0, 128));
        // Fewer rows than names, and no picture at all.
        assert_eq!(cut(&sheet(2), &names, 1.0).unwrap().len(), 2);
        assert!(cut(b"nothing", &names, 1.0).is_err());
    }

    #[test]
    fn a_missing_movement_is_replaced() {
        let one = |count: usize| vec![Pixels::new(1, 1); count];
        let mut rows = HashMap::from([("idle".to_string(), one(1)), ("run".to_string(), one(2))]);
        let old = pet(rows.clone());
        let length = |mood: &str| old.row(mood).len();
        assert_eq!((length("running"), length("running-left"), length("waiting")), (2, 2, 1));
        rows.insert("running-left".into(), one(3));
        assert_eq!(pet(rows).row("running-left").len(), 3);
    }

    #[test]
    fn own_pets_come_first() {
        let list = list_from(&json!({"pets": [
            {"slug": "cat", "displayName": "Boba Cat"}, {"slug": "boba", "displayName": "Boba"},
            {"slug": "dog", "displayName": "Dog", "installed": true}, {"slug": "linnea-2", "displayName": "Linnea", "installed": true},
            {"slug": "", "displayName": "x"}
        ]}));
        let pets = Pets { active: "linnea-2".into(), list: Arc::new(list), ..Pets::default() };
        let slugs = |filter: &str| found(&pets, filter).iter().map(|p| p.slug.clone()).collect::<Vec<_>>();
        assert_eq!(slugs(""), ["linnea-2", "dog", "cat", "boba"]);
        assert_eq!(slugs(" BOBA"), ["cat", "boba"]);
        assert_eq!(slugs("cat"), ["cat"]);
        assert!(slugs("zzz").is_empty());
    }

    #[test]
    fn it_walks_within_its_room() {
        for dice in 0..2000 {
            for at in [0.0, 0.03, 0.5, 0.97, 1.0] {
                for room in [120.0, 400.0, 1500.0] {
                    let (to, back) = stroll(at, room, dice).unwrap();
                    let inside = |place: f32| (0.0..=1.0).contains(&place);
                    assert!(inside(to) && back.is_none_or(inside), "{at} {room} {dice} {to} {back:?}");
                    let far = (to - at).abs() + back.map_or(0.0, |back| (back - to).abs());
                    assert!(
                        (29.0..111.0).contains(&(far * room)) && back.is_none_or(|_| to == 0.0 || to == 1.0)
                    );
                }
            }
        }
        assert_eq!(stroll(0.5, 60.0, 1), None);
    }

    #[test]
    fn it_does_what_hermes_does() {
        let mut view = View::default();
        assert_eq!(mood(&view), "idle");
        view.streaming = true;
        assert_eq!(mood(&view), "review");
        let mut t = crate::transcript::Transcript::default();
        t.apply("message.start", &json!({}));
        t.apply("message.delta", &json!({"text": "Halo"}));
        view.messages = t.messages.clone();
        assert_eq!(mood(&view), "running");
        t.apply("tool.start", &json!({"tool_id": "a", "name": "todo_list", "args": {"todos": [{"id": "1", "content": "x", "status": "completed"}]}}));
        view.messages = t.messages.clone();
        assert_eq!(mood(&view), "running");
        assert_eq!(ending(view.messages.last().unwrap()), "jumping");
        let mut failed = (**view.messages.last().unwrap()).clone();
        failed.error = "x".into();
        assert_eq!(ending(&failed), "failed");
        failed.error.clear();
        failed.tools.clear();
        assert_eq!(ending(&failed), "waving");
    }
}
