//! Which fonts step in for characters that the chosen one lacks.
//!
//! The text engine asks the system for one font per script. Signs and most of
//! what emoticons are made of belong to no script, so nothing was ever looked
//! up for them and they became boxes, whatever fonts were installed.

use slint::fontique_012::fontique::{Collection, FallbackKey, FamilyId, Script, ScriptExt};

/// The first that has a character draws it.
const SPARE: [&str; 24] = [
    // Part of every Windows.
    "Segoe UI",
    "Segoe UI Symbol",
    "Yu Gothic UI",
    "Yu Gothic",
    "MS Gothic",
    "Segoe UI Historic",
    "Nirmala UI",
    "Leelawadee UI",
    "Gadugi",
    "Ebrima",
    "Microsoft YaHei",
    "Malgun Gothic",
    "Sylfaen",
    "Cambria Math",
    // Often added by the user, and usual elsewhere.
    "DejaVu Sans",
    "Noto Sans",
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "Noto Sans Symbols2",
    "Noto Sans JP",
    "Noto Sans CJK JP",
    "Noto Sans Math",
    "Symbola",
    "Unifont",
];

/// Let the spare fonts help out in every script, after the system's own choice:
/// a sign between letters is counted to the script of its neighbours.
pub fn complete() {
    add_to(&mut slint::fontique_012::shared_collection());
}

fn add_to(fonts: &mut Collection) {
    let spare: Vec<FamilyId> = SPARE.iter().filter_map(|name| fonts.family_id(name)).collect();
    let common = [*b"Zyyy", *b"Zinh", *b"Zzzz"].map(Script::from_bytes);
    let named = Script::all_samples().iter().map(|(script, _)| *script);
    for script in common.into_iter().chain(named) {
        let key = FallbackKey::new(script, None);
        let mut families: Vec<FamilyId> = fonts.fallback_families(key).collect();
        families.extend(spare.iter().filter(|id| !families.contains(id)).copied().collect::<Vec<_>>());
        fonts.set_fallbacks(key, families.into_iter());
    }
}

#[cfg(all(test, windows))]
mod tests {
    use slint::fontique_012::fontique::{QueryStatus, SourceCache};

    use super::*;

    fn missing(fonts: &mut Collection) -> String {
        let shown = "٩♡ε۶˘³≧▽≦｡•︿°ʖʕᴥʔﾉ◕ヮ･ﾟ✧ಠლ╹◡づ￣¯ツ⁄ωฅﻌᕙ⇀‸↼‶ᕗっ╭╮⌄⌃✎★☆✓✗▶↳⚠☑☐❤♪✿➜⇒∞≈≠√│└├─█░●○◆■▲";
        let mut cache = SourceCache::default();
        let lacks = |character: &char| {
            let mut query = fonts.query(&mut cache);
            query.set_fallbacks(FallbackKey::new(Script::from_bytes(*b"Zyyy"), None));
            let mut found = false;
            query.matches_with(|font| {
                found = font.charmap().is_some_and(|map| map.map(*character).is_some_and(|glyph| glyph != 0));
                if found { QueryStatus::Stop } else { QueryStatus::Continue }
            });
            !found
        };
        shown.chars().filter(lacks).collect()
    }

    /// Runs where the app does; other systems have other fonts.
    #[test]
    fn emoticons_and_signs_have_a_font() {
        let mut fonts = Collection::new(slint::fontique_012::fontique::CollectionOptions {
            shared: false,
            system_fonts: true,
        });
        let before = missing(&mut fonts);
        add_to(&mut fonts);
        let after = missing(&mut fonts);
        let _ = std::fs::create_dir_all("dist");
        let _ =
            std::fs::write("dist/fonts.txt", format!("without spare fonts: {before}\nwith them: {after}\n"));
        // Otherwise the boxes come from something else.
        assert!(before.contains('⌄') && before.contains('✎'), "before: {before}");
        assert!(!after.chars().any(|c| "⌄⌃✎★✓▶♡✧◕ω".contains(c)), "after: {after}");
        assert!(after.chars().count() < 8, "after: {after}");
    }
}
