//! Colours, background, fonts and size of the window.

use std::{path::Path, rc::Rc};

use serde::{Deserialize, Serialize};
use slint::{Color, ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer, VecModel};

use crate::{
    app::{Shared, State},
    code,
    scene::{self, Scene},
    settings::Settings,
    ui::{AppWindow, Theme, ThemeItem},
};

/// How opaque a panel is.
#[derive(Clone, Copy)]
enum Surface {
    /// Filled, unless a picture was chosen.
    Solid,
    /// The scene shows between filled panels.
    Scene,
    /// See-through everywhere, by the glass setting.
    Liquid,
}

struct Preset {
    id: &'static str,
    label: &'static str,
    dark: bool,
    surface: Surface,
    scene: Option<Scene>,
    bg: u32,
    sidebar: u32,
    /// Cards and menus.
    card: u32,
    ink: u32,
    muted: u32,
    line: (u32, f32),
    accent: u32,
    accent_ink: u32,
    user: u32,
    danger: u32,
    ok: u32,
}

macro_rules! presets {
    ($($id:literal $label:literal $dark:literal $surface:ident $scene:expr, $bg:literal $sidebar:literal $card:literal $ink:literal $muted:literal ($line:literal $alpha:literal) $accent:literal $accent_ink:literal $user:literal $danger:literal $ok:literal;)*) => {
        const PRESETS: &[Preset] = &[$(Preset {
            id: $id, label: $label, dark: $dark, surface: Surface::$surface, scene: $scene,
            bg: $bg, sidebar: $sidebar, card: $card, ink: $ink, muted: $muted, line: ($line, $alpha),
            accent: $accent, accent_ink: $accent_ink, user: $user, danger: $danger, ok: $ok,
        }),*];
    };
}

// id, name, dark, surface, scene, bg, sidebar, card, ink, muted, line, accent, accent-ink, user, danger, ok
presets! {
    "icyteru-dark" "Icyteru Dark" true Solid None, 0x14101f 0x1b1529 0x1f1830 0xf4effc 0xb3a6c9 (0xffffff 0.12) 0xc79bff 0x1c1130 0x4a3372 0xff9aa8 0x8fe0a8;
    "icyteru-light" "Icyteru Light" false Solid None, 0xf7f5fb 0xefeaf7 0xffffff 0x241c33 0x6c6180 (0x2b1d47 0.14) 0x7a3fd0 0xffffff 0xe6d8fb 0xb3243c 0x1d7a3e;
    "light" "Paper" false Solid None, 0xf3f0e8 0xe7e1d6 0xfffdf8 0x1c1915 0x6f675c (0x3a2f1c 0.18) 0x1c1915 0xfffdf8 0xe2d1b8 0x8d3a2f 0x215c40;
    "sakura" "Sakura" false Scene Some(Scene::Sakura), 0xfbcfe8 0xf8c4df 0xfff7fb 0x831843 0x9d174d (0x9d174d 0.22) 0x6b21a8 0xfff7fb 0xf7c3dd 0xb4123c 0x215c40;
    "antartika" "Antartika" false Scene Some(Scene::Antartika), 0xf4faff 0xeaf5fc 0xffffff 0x223845 0x5a7484 (0x2b6a8a 0.2) 0x1687a8 0xffffff 0xbfe8f7 0x9d3b46 0x215c40;
    "kraft" "Kraft" false Scene Some(Scene::Kraft), 0xe6cfa8 0xddbe91 0xf1e0c0 0x3a2415 0x5e4328 (0x8b5e3c 0.4) 0x8b5e3c 0xfff8ea 0xd3ae7c 0x7a241f 0x3f5f35;
    "dark" "Stars" true Scene Some(Scene::Stars), 0x1c1233 0x2a1848 0x33205a 0xf6f0ff 0xcbbbe4 (0xd6c4f0 0.24) 0xf3e9ff 0x1c1233 0x62429f 0xffc1c7 0xc9f0d8;
    "abyss" "Abyss" true Scene Some(Scene::Abyss), 0x170406 0x21070b 0x300f15 0xf8e8e9 0xc59aa0 (0xe16e76 0.2) 0xec5a66 0x1b0306 0x6d1b24 0xffb4b4 0x9fd8a8;
    "github-light" "GitHub Light" false Solid None, 0xffffff 0xf6f8fa 0xffffff 0x1f2328 0x57606a (0x1f2328 0.16) 0x0969da 0xffffff 0xcce9ff 0xcf222e 0x1a7f37;
    "github-dark" "GitHub Dark" true Solid None, 0x0d1117 0x161b22 0x1c2128 0xe6edf3 0x8b949e (0xf0f6fc 0.14) 0x2f81f7 0xffffff 0x1b4f96 0xff7b72 0x3fb950;
    "liquid-light" "Liquid Light" false Liquid Some(Scene::LiquidLight), 0xdcebf7 0xffffff 0xffffff 0x0f172a 0x334155 (0x334155 0.16) 0x0284c7 0xffffff 0x38bdf8 0xdc2626 0x15803d;
    "liquid-dark" "Liquid Dark" true Liquid Some(Scene::LiquidDark), 0x080d18 0x161c2a 0x1e2638 0xf8fafc 0xcbd5e1 (0xffffff 0.18) 0x818cf8 0x0f172a 0x818cf8 0xfca5a5 0x86efac;
    "galaxy" "Galaxy" true Liquid Some(Scene::Galaxy), 0x040611 0x0c1024 0x181e3e 0xf8fafc 0xcbd5e1 (0xa5b4fc 0.2) 0x818cf8 0x0f172a 0x6366f1 0xfca5a5 0x86efac;
    "sea" "Sea" true Liquid Some(Scene::Sea), 0x030b16 0x081c2c 0x0e2e44 0xf0fdfa 0xbae6fd (0x67e8f9 0.2) 0x22d3ee 0x042f2e 0x0ea5e9 0xfca5a5 0x6ee7b7;
    "nous" "Nous" true Scene Some(Scene::Nous), 0x061858 0x05104e 0x0a2a8a 0xf8faff 0xc8daff (0xf8faff 0.24) 0xf8faff 0x0505e8 0x0505c8 0xff6b8b 0x8ef5c8;
}

const FONTS: [(&str, &str); 6] = [
    ("Default", ""),
    ("Create Your Lifestyle", "Create your Lifestyle"),
    ("Binghold", "Binghold"),
    ("Script Notes", "Script Notes"),
    ("Serif", if cfg!(windows) { "Georgia" } else { "serif" }),
    ("Monospace", if cfg!(windows) { "Consolas" } else { "monospace" }),
];

/// The user's own mix, on top of one of the plain themes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Custom {
    pub liquid: bool,
    pub dark: bool,
    /// Hue in degrees, saturation and brightness from 0 to 1.
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
}

impl Default for Custom {
    fn default() -> Self {
        let (hue, saturation, brightness) = to_hsv(0xeb3480);
        Self { liquid: true, dark: true, hue, saturation, brightness }
    }
}

fn parts(color: u32) -> [f32; 3] {
    [(color >> 16 & 255) as f32 / 255.0, (color >> 8 & 255) as f32 / 255.0, (color & 255) as f32 / 255.0]
}

fn join(parts: [f32; 3]) -> u32 {
    parts.iter().fold(0, |sum, part| sum << 8 | (part.clamp(0.0, 1.0) * 255.0).round() as u32)
}

fn to_hsv(color: u32) -> (f32, f32, f32) {
    let [r, g, b] = parts(color);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let range = most - least;
    let hue = if range == 0.0 {
        0.0
    } else if most == r {
        ((g - b) / range).rem_euclid(6.0)
    } else if most == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    (hue * 60.0, if most == 0.0 { 0.0 } else { range / most }, most)
}

fn from_hsv(hue: f32, saturation: f32, brightness: f32) -> u32 {
    let part = |shift: f32| {
        let k = (shift + hue / 60.0).rem_euclid(6.0);
        brightness - brightness * saturation * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    join([part(5.0), part(3.0), part(1.0)])
}

fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.is_ascii() {
        return None;
    }
    let long: String = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.into(),
        _ => return None,
    };
    u32::from_str_radix(&long, 16).ok()
}

fn luminance(color: u32) -> f32 {
    let [r, g, b] =
        parts(color).map(|c| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Black or white, whichever reads better on this colour.
fn ink_on(color: u32) -> u32 {
    if contrast(color, 0x0f172a) >= contrast(color, 0xffffff) { 0x0f172a } else { 0xffffff }
}

fn blend(a: u32, b: u32, share: f32) -> u32 {
    let (a, b) = (parts(a), parts(b));
    join(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * share))
}

fn color(value: u32, alpha: f32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    Color::from_argb_u8((alpha.clamp(0.0, 1.0) * 255.0).round() as u8, r, g, b)
}

fn preset(id: &str) -> &'static Preset {
    PRESETS.iter().find(|p| p.id == id).unwrap_or(&PRESETS[0])
}

/// Whether Windows itself is set to dark apps.
#[cfg(windows)]
fn system_dark() -> bool {
    use windows::{Win32::System::Registry, core::w};
    let (mut light, mut size) = (0u32, 4u32);
    let read = unsafe {
        Registry::RegGetValueW(
            Registry::HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            Registry::RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    read.is_err() || light == 0
}

#[cfg(not(windows))]
fn system_dark() -> bool {
    true
}

/// The preset to start from, and the accent that replaces its own.
fn resolve(settings: &Settings) -> (&'static Preset, Option<u32>) {
    match settings.theme.as_str() {
        // Settings from before there were themes.
        "" => (preset(if settings.dark { "icyteru-dark" } else { "icyteru-light" }), None),
        "system" => (preset(if system_dark() { "github-dark" } else { "github-light" }), None),
        "custom" => {
            let custom = &settings.custom;
            let base = match (custom.liquid, custom.dark) {
                (true, true) => "liquid-dark",
                (true, false) => "liquid-light",
                (false, true) => "github-dark",
                (false, false) => "github-light",
            };
            (preset(base), Some(from_hsv(custom.hue, custom.saturation, custom.brightness)))
        }
        id => (preset(id), None),
    }
}

/// Everything but the picture; cheap enough to follow the mouse.
fn paint_colors(window: &AppWindow, state: &mut State) {
    let settings = &state.settings;
    let (look, accent) = resolve(settings);
    let custom_accent = accent;
    let theme = window.global::<Theme>();
    let picture = !settings.background.is_empty();
    let tint = settings.tint;
    // How much of the sidebar, the chat, cards and the user's messages is filled.
    let (sidebar, panel, card, user) = match look.surface {
        Surface::Liquid => (0.18 + tint * 0.58, 0.04 + tint * 0.66, 0.30 + tint * 0.6, 0.30 + tint * 0.5),
        _ if picture => (1.0 - settings.glass * 0.7, 1.0 - settings.glass, 0.86, 1.0),
        Surface::Scene => (0.84, 0.25, 0.86, 1.0),
        Surface::Solid => (1.0, 1.0, 1.0, 1.0),
    };
    let bubble = match (accent, look.surface) {
        (Some(accent), Surface::Liquid) => accent,
        (Some(accent), _) => blend(look.card, accent, if look.dark { 0.38 } else { 0.24 }),
        _ => look.user,
    };
    let accent = accent.map(|accent| readable(look, accent));
    let accent_ink = accent.map_or(look.accent_ink, ink_on);
    let accent = accent.unwrap_or(look.accent);
    theme.set_dark(look.dark);
    theme.set_has_background(picture || look.scene.is_some());
    theme.set_picture(picture);
    theme.set_liquid(matches!(look.surface, Surface::Liquid));
    theme.set_bg(color(look.bg, 1.0));
    theme.set_ink(color(look.ink, 1.0));
    theme.set_muted(color(look.muted, 1.0));
    theme.set_line(color(look.line.0, look.line.1));
    theme.set_accent(color(accent, 1.0));
    theme.set_accent_ink(color(accent_ink, 1.0));
    theme.set_user(color(bubble, user));
    theme.set_code(color(blend(look.bg, if look.dark { 0x000000 } else { 0xffffff }, 0.4), 0.85));
    theme.set_added(color(look.ok, 1.0));
    theme.set_danger(color(look.danger, 1.0));
    theme.set_solid(color(look.card, 1.0));
    theme.set_card(color(look.card, card));
    theme.set_sidebar(color(look.sidebar, sidebar));
    theme.set_panel(color(
        if matches!(look.surface, Surface::Liquid) { look.sidebar } else { look.bg },
        panel,
    ));
    window.invoke_apply_scheme();
    paint_title_bar(window, title_color(look, custom_accent), look);
    if state.settings.dark != look.dark {
        state.settings.dark = look.dark;
        state.rows.recolor(look.dark);
    }
    code::set_dark(look.dark);
}

/// The user's accent, moved towards the text colour until it stands out from
/// everything it is drawn on.
fn readable(look: &Preset, accent: u32) -> u32 {
    let clear =
        |color: &u32| [look.bg, look.card, look.sidebar].iter().all(|on| contrast(*color, *on) >= 3.0);
    (0..=20).map(|step| blend(accent, look.ink, step as f32 / 20.0)).find(clear).unwrap_or(look.ink)
}

/// The title bar takes on the user's own accent, as far as its text stays readable.
fn title_color(look: &Preset, accent: Option<u32>) -> u32 {
    let Some(accent) = accent else { return look.sidebar };
    let shares = [0.6, 0.5, 0.4, 0.3, 0.2, 0.1];
    let mixed = shares.map(|share| blend(look.sidebar, accent, share));
    mixed.into_iter().find(|back| contrast(look.ink, *back) >= 5.5).unwrap_or(look.sidebar)
}

/// The title bar of Windows 11 in the colours of the theme. It keeps everything
/// the system does with it: snapping, moving, the window menu.
#[cfg(windows)]
fn paint_title_bar(window: &AppWindow, back: u32, look: &'static Preset) {
    use slint::winit_030::{
        WinitWindowAccessor,
        winit::platform::windows::{Color, WindowExtWindows},
    };
    let native = |value: u32| {
        let [_, r, g, b] = value.to_be_bytes();
        Color::from_rgb(r, g, b)
    };
    window.window().with_winit_window(|handle| {
        handle.set_title_background_color(Some(native(back)));
        handle.set_title_text_color(native(look.ink));
        handle.set_border_color(Some(native(blend(back, look.line.0, look.line.1))));
    });
}

#[cfg(not(windows))]
fn paint_title_bar(_window: &AppWindow, _back: u32, _look: &'static Preset) {}

/// What the picture is made from; it is only made again when this changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Backdrop {
    file: String,
    blur: u32,
    scene: Option<Scene>,
    turn: u64,
}

fn paint_picture(window: &AppWindow, state: &mut State) {
    let (look, _) = resolve(&state.settings);
    let file = state.settings.background.clone();
    let scene = look.scene.filter(|_| file.is_empty());
    let blur = if file.is_empty() { 0 } else { state.settings.blur.round() as u32 };
    let mut next = Backdrop { file, blur, scene, turn: state.backdrop.turn };
    if next == state.backdrop {
        return;
    }
    next.turn += 1;
    state.backdrop = next.clone();
    if next.file.is_empty() && next.scene.is_none() {
        return window.set_background_image(Image::default());
    }
    let weak = window.as_weak();
    window.set_backdrop_turn(next.turn as i32);
    std::thread::spawn(move || {
        let made = match next.scene {
            Some(scene) => Ok(scene::draw(scene)),
            None => read_picture(Path::new(&next.file), next.blur),
        };
        let _ = weak.upgrade_in_event_loop(move |window| {
            // A slower, older one must not replace what was chosen since.
            if window.get_backdrop_turn() != next.turn as i32 {
                return;
            }
            match made {
                Ok(pixels) => window.set_background_image(Image::from_rgb8(pixels)),
                Err(error) => window.set_notice(format!("Could not open that background: {error}").into()),
            }
        });
    });
}

/// Keeps only as many pixels as a window needs: a 4K wallpaper would otherwise
/// hold 33 MB on its own, and a blurred one needs even fewer.
fn read_picture(path: &Path, blur: u32) -> Result<SharedPixelBuffer<Rgb8Pixel>, String> {
    let image = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    let shrink = if blur >= 6 { 2 } else { 1 };
    let (width, height) = (1920 / shrink, 1200 / shrink);
    let image = if image.width() > width || image.height() > height {
        image.resize(width, height, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let mut image = image.into_rgb8();
    if blur > 0 {
        image = image::imageops::fast_blur(&image, blur as f32 / shrink as f32);
    }
    Ok(SharedPixelBuffer::clone_from_slice(image.as_raw(), image.width(), image.height()))
}

fn paint_choices(window: &AppWindow, state: &State) {
    let settings = &state.settings;
    let current = match settings.theme.as_str() {
        "" => resolve(settings).0.id,
        id => id,
    };
    let item = |id: &str, label: &str, look: &Preset, accent: u32| ThemeItem {
        id: id.into(),
        label: label.into(),
        bg: color(look.bg, 1.0),
        panel: color(look.card, 1.0),
        ink: color(look.ink, 1.0),
        accent: color(accent, 1.0),
        current: id == current,
    };
    let mut items: Vec<ThemeItem> = PRESETS.iter().map(|p| item(p.id, p.label, p, p.accent)).collect();
    let system = preset(if system_dark() { "github-dark" } else { "github-light" });
    items.push(item("system", "System", system, system.accent));
    window.set_themes(Rc::new(VecModel::from(items)).into());
    window.set_custom_current(current == "custom");

    let custom = &settings.custom;
    window.set_custom_liquid(custom.liquid);
    window.set_custom_dark(custom.dark);
    window.set_custom_hue(custom.hue);
    window.set_custom_saturation(custom.saturation);
    window.set_custom_brightness(custom.brightness);
    let accent = from_hsv(custom.hue, custom.saturation, custom.brightness);
    window.set_custom_accent(color(accent, 1.0));
    window.set_custom_hex(format!("#{accent:06x}").into());
}

pub fn paint(window: &AppWindow, state: &mut State) {
    paint_colors(window, state);
    paint_picture(window, state);
    paint_choices(window, state);
    let font = FONTS.iter().position(|(_, family)| *family == state.settings.font).unwrap_or(0);
    window.set_font_index(font as i32);
    window.global::<Theme>().set_font(FONTS[font].1.into());
}

/// Draw everything larger or smaller, on top of the scale of the screen.
pub fn zoom(window: &AppWindow, state: &State) {
    let factor = state.settings.zoom.clamp(0.75, 2.0);
    window.set_zoom((factor * 100.0).round() as i32);
    #[cfg(not(target_os = "android"))]
    {
        use slint::{platform::WindowEvent, winit_030::WinitWindowAccessor};
        let handle = window.window();
        let Some(native) = handle.with_winit_window(|native| native.scale_factor() as f32) else { return };
        let scale = native * factor;
        if (handle.scale_factor() - scale).abs() < 0.001 {
            return;
        }
        let size = handle.size();
        handle.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        handle.dispatch_event(WindowEvent::Resized { size: size.to_logical(scale) });
        handle.request_redraw();
    }
    #[cfg(target_os = "android")]
    {
        let _ = window;
    }
}

fn picked(window: &AppWindow, state: &mut State, path: &std::path::Path) {
    state.settings.background = path.to_string_lossy().into_owned();
    // The same file may have other contents by now.
    state.backdrop.file.clear();
    paint(window, state);
    let _ = state.settings.save();
}

/// A picture that Android handed over. It lies in the cache, which may be emptied any time.
#[cfg(target_os = "android")]
pub fn picked_copy(window: &AppWindow, state: &mut State, path: &std::path::Path) {
    let Some(own) = crate::settings::home().map(|home| home.join("background")) else { return };
    match std::fs::copy(path, &own) {
        Ok(_) => picked(window, state, &own),
        Err(error) => window.set_notice(format!("Could not keep that picture: {error}").into()),
    }
}

pub fn wire(window: &AppWindow, state: &Shared) {
    let names = FONTS.map(|(label, _)| slint::SharedString::from(label));
    window.set_fonts(Rc::new(VecModel::from(names.to_vec())).into());

    // Every choice changes the settings, then shows and keeps them.
    let change = |apply: fn(&AppWindow, &mut Settings)| {
        let (weak, shared) = (window.as_weak(), state.clone());
        move || {
            let window = weak.unwrap();
            let mut state = shared.borrow_mut();
            apply(&window, &mut state.settings);
            paint(&window, &mut state);
            if let Err(error) = state.settings.save() {
                window.set_notice(format!("Could not save settings: {error}").into());
            }
        }
    };

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_pick_theme(move |id| {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        state.settings.theme = id.into();
        paint(&window, &mut state);
        let _ = state.settings.save();
    });

    window.on_look_changed(change(|window, settings| {
        settings.glass = window.global::<Theme>().get_glass();
        settings.tint = window.global::<Theme>().get_tint();
        settings.dim = window.global::<Theme>().get_dim();
        settings.blur = window.get_blur();
    }));
    window.on_clear_background(change(|_, settings| settings.background.clear()));
    window.on_custom_reset(change(|_, settings| settings.custom = Custom::default()));
    window.on_custom_changed(change(|window, settings| {
        settings.theme = "custom".into();
        settings.custom = Custom {
            liquid: window.get_custom_liquid(),
            dark: window.get_custom_dark(),
            hue: window.get_custom_hue(),
            saturation: window.get_custom_saturation(),
            brightness: window.get_custom_brightness(),
        };
    }));

    // While something is dragged only the colours follow.
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_look_moving(move || {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        let state = &mut *state;
        state.settings.glass = window.global::<Theme>().get_glass();
        state.settings.tint = window.global::<Theme>().get_tint();
        let custom = &mut state.settings.custom;
        custom.hue = window.get_custom_hue();
        custom.saturation = window.get_custom_saturation();
        custom.brightness = window.get_custom_brightness();
        let accent = from_hsv(custom.hue, custom.saturation, custom.brightness);
        window.set_custom_accent(color(accent, 1.0));
        window.set_custom_hex(format!("#{accent:06x}").into());
        paint_colors(&window, state);
    });

    let weak = window.as_weak();
    window.on_custom_typed(move |text| {
        let window = weak.unwrap();
        let Some(value) = parse_hex(&text) else { return false };
        let (hue, saturation, brightness) = to_hsv(value);
        window.set_custom_hue(hue);
        window.set_custom_saturation(saturation);
        window.set_custom_brightness(brightness);
        window.invoke_custom_changed();
        true
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_pick_background(move || {
        #[cfg(target_os = "android")]
        {
            let _ = (&weak, &shared);
            crate::android::pick_image("background");
        }
        #[cfg(not(target_os = "android"))]
        {
            let chosen =
                rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp"]).pick_file();
            if let Some(path) = chosen {
                picked(&weak.unwrap(), &mut shared.borrow_mut(), &path);
            }
        }
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_pick_font(move |index| {
        let mut state = shared.borrow_mut();
        state.settings.font = FONTS.get(index as usize).map_or("", |f| f.1).into();
        paint(&weak.unwrap(), &mut state);
        let _ = state.settings.save();
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_pick_zoom(move |percent| {
        // Not while the click that asked for it is still being handled.
        let (weak, shared) = (weak.clone(), shared.clone());
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            let mut state = shared.borrow_mut();
            state.settings.zoom = percent as f32 / 100.0;
            let _ = state.settings.save();
            zoom(&weak.unwrap(), &state);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_can_be_read() {
        for look in PRESETS {
            // Glass bubbles are mostly what lies behind them.
            let user = match look.surface {
                Surface::Liquid => blend(look.bg, look.user, 0.375),
                _ => look.user,
            };
            for (what, on, least) in [
                (look.ink, look.bg, 6.9),
                (look.ink, look.card, 6.0),
                (look.ink, look.sidebar, 6.0),
                (look.ink, user, 3.2),
                (look.muted, look.bg, 4.4),
                (look.muted, look.card, 4.0),
                (look.accent, look.card, 3.0),
                (look.accent_ink, look.accent, 3.6),
                (look.danger, look.card, 3.0),
            ] {
                let found = contrast(what, on);
                assert!(found >= least, "{}: {what:06x} on {on:06x} is {found:.1}, not {least}", look.id);
            }
        }
    }

    #[test]
    fn colours_survive_the_picker() {
        for value in [0xeb3480, 0x000000, 0xffffff, 0x0969da, 0x22d3ee, 0x7f7f7f] {
            let (h, s, v) = to_hsv(value);
            assert_eq!(from_hsv(h, s, v), value, "{value:06x}");
        }
        assert_eq!(parse_hex(" #0AF "), Some(0x00aaff));
        assert_eq!((parse_hex("#12345"), parse_hex("ééé")), (None, None));
        assert_eq!((ink_on(0xffee88), ink_on(0x102080)), (0x0f172a, 0xffffff));
    }

    #[test]
    fn a_custom_accent_can_always_be_seen() {
        for base in ["liquid-dark", "liquid-light", "github-dark", "github-light"].map(preset) {
            for accent in [0x000000, 0xffffff, 0x1020ff, 0xffee00, 0x7f7f7f, 0x00ff00, 0xeb3480] {
                let shown = readable(base, accent);
                for on in [base.bg, base.card, base.sidebar] {
                    assert!(contrast(shown, on) >= 3.0, "{} {accent:06x} as {shown:06x}", base.id);
                }
                assert!(contrast(ink_on(shown), shown) >= 3.6);
            }
            assert_eq!(readable(base, 0xeb3480), 0xeb3480, "a clear colour stays as chosen: {}", base.id);
        }
    }

    #[test]
    fn the_title_bar_follows_a_custom_colour() {
        for base in ["liquid-dark", "liquid-light", "github-dark", "github-light"].map(preset) {
            assert_eq!(title_color(base, None), base.sidebar);
            for accent in [0xeb3480, 0x22d3ee, 0xffee00, 0x1020ff, 0x00ff00] {
                let back = title_color(base, Some(accent));
                assert_ne!(back, base.sidebar, "{} {accent:06x}", base.id);
                assert!(contrast(base.ink, back) >= 5.5);
            }
        }
    }

    #[test]
    fn old_settings_keep_their_look() {
        let old: Settings = serde_json::from_str(r#"{"dark": false, "glass": 0.5}"#).unwrap();
        assert_eq!(resolve(&old).0.id, "icyteru-light");
        let own = Settings { theme: "custom".into(), ..Settings::default() };
        assert_eq!((resolve(&own).0.id, resolve(&own).1), ("liquid-dark", Some(0xeb3480)));
    }
}
