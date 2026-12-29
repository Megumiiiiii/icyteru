//! Colours for code, diffs and command output, as `StyledText`.

use std::cell::Cell;

use slint::StyledText;

thread_local!(static DARK: Cell<bool> = const { Cell::new(true) });

/// Which theme later calls colour for; the colours are part of the text.
pub fn set_dark(dark: bool) {
    DARK.with(|slot| slot.set(dark));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Plain,
    Comment,
    String,
    Keyword,
    Number,
    Type,
    Call,
    Key,
    Good,
    Bad,
}

impl Kind {
    fn color(self) -> Option<&'static str> {
        let (dark, light) = match self {
            Kind::Plain => return None,
            Kind::Comment => ("#8d80a6", "#7b7190"),
            Kind::String => ("#a5dba0", "#2f7a35"),
            Kind::Keyword => ("#d0a5ff", "#7a3fd0"),
            Kind::Number => ("#f3b97c", "#a65a12"),
            Kind::Type => ("#f0d58a", "#8a6a00"),
            Kind::Call => ("#8fc4ff", "#1f62b5"),
            Kind::Key => ("#8adbe0", "#12727a"),
            Kind::Good => ("#8fe0a8", "#1d7a3e"),
            Kind::Bad => ("#ff9aa8", "#b3243c"),
        };
        Some(if DARK.with(Cell::get) { dark } else { light })
    }
}

fn keywords(family: &str) -> &'static [&'static str] {
    match family {
        "js" => &[
            "async",
            "await",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "debugger",
            "default",
            "delete",
            "do",
            "else",
            "enum",
            "export",
            "extends",
            "false",
            "finally",
            "for",
            "from",
            "function",
            "if",
            "implements",
            "import",
            "in",
            "instanceof",
            "interface",
            "let",
            "new",
            "null",
            "of",
            "private",
            "protected",
            "public",
            "readonly",
            "return",
            "static",
            "super",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "type",
            "typeof",
            "undefined",
            "var",
            "void",
            "while",
            "yield",
            "as",
            "keyof",
            "satisfies",
        ],
        "py" => &[
            "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
            "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in",
            "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with",
            "yield", "match", "case",
        ],
        "sh" => &[
            "if",
            "then",
            "else",
            "elif",
            "fi",
            "for",
            "in",
            "do",
            "done",
            "while",
            "until",
            "case",
            "esac",
            "function",
            "return",
            "local",
            "export",
            "unset",
            "echo",
            "exit",
            "true",
            "false",
            "sudo",
            "cd",
            "git",
            "npm",
            "npx",
            "curl",
            "grep",
            "sed",
            "awk",
            "foreach",
            "param",
            "mkdir",
            "rm",
            "cp",
            "mv",
            "ls",
            "cat",
            "sleep",
            "timeout",
            "python3",
            "python",
            "cargo",
            "node",
            "kill",
            "pkill",
            "tail",
            "head",
            "cut",
            "xargs",
            "find",
            "chmod",
            "rg",
            "printf",
            "source",
            "set",
            "ssh",
            "systemctl",
            "gh",
            "jq",
            "tee",
            "sort",
            "uniq",
            "wc",
        ],
        "rust" => &[
            "as", "async", "await", "break", "const", "continue", "crate", "else", "enum", "extern", "false",
            "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
            "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use",
            "where", "while",
        ],
        "go" => &[
            "break",
            "case",
            "chan",
            "const",
            "continue",
            "default",
            "defer",
            "else",
            "fallthrough",
            "false",
            "for",
            "func",
            "go",
            "goto",
            "if",
            "import",
            "interface",
            "map",
            "nil",
            "package",
            "range",
            "return",
            "select",
            "struct",
            "switch",
            "true",
            "type",
            "var",
        ],
        "sql" => &[
            "SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE",
            "TABLE", "DROP", "ALTER", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "ON", "AS", "AND", "OR",
            "NOT", "NULL", "IS", "IN", "ORDER", "BY", "GROUP", "HAVING", "LIMIT", "OFFSET", "DISTINCT",
            "COUNT", "SUM", "AVG", "MIN", "MAX", "select", "from", "where", "insert", "into", "values",
            "update", "set", "delete", "create", "table", "join", "on", "as", "and", "or", "not", "null",
            "order", "by", "group", "limit",
        ],
        "json" => &["true", "false", "null"],
        _ => &[],
    }
}

fn family(lang: &str) -> &'static str {
    match lang.trim().to_lowercase().as_str() {
        "js" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" | "mjs" | "cjs" | "java" | "c" | "h"
        | "cpp" | "csharp" | "cs" | "swift" | "kotlin" | "kt" | "slint" => "js",
        "py" | "python" | "rb" | "ruby" => "py",
        "sh" | "bash" | "zsh" | "shell" | "ps1" | "powershell" | "pwsh" | "bat" => "sh",
        "rs" | "rust" => "rust",
        "go" | "golang" => "go",
        "sql" | "postgres" | "postgresql" | "sqlite" | "mysql" => "sql",
        "json" | "jsonc" | "json5" => "json",
        "html" | "xml" | "svg" | "vue" | "svelte" => "html",
        "css" | "scss" | "less" => "css",
        "yaml" | "yml" | "toml" | "ini" => "yaml",
        "diff" | "patch" => "diff",
        "log" => "log",
        _ => "",
    }
}

/// Longer text stays plain; colouring it would take too long to lay out.
const LIMIT: usize = 40_000;

type Token<'a> = (Kind, &'a str);

fn tokens<'a>(source: &'a str, lang: &str) -> Vec<Token<'a>> {
    match family(lang) {
        _ if source.len() > LIMIT => vec![(Kind::Plain, source)],
        "" => vec![(Kind::Plain, source)],
        "diff" => source.split_inclusive('\n').map(|line| (diff_kind(line), line)).collect(),
        "log" => log_tokens(source),
        family => code_tokens(source, family),
    }
}

fn diff_kind(line: &str) -> Kind {
    match line.as_bytes().first() {
        _ if line.starts_with("+++") || line.starts_with("---") => Kind::Comment,
        Some(b'+') => Kind::Good,
        Some(b'-') => Kind::Bad,
        Some(b'@') => Kind::Call,
        _ => Kind::Plain,
    }
}

fn word_end(text: &str, extra: &str) -> usize {
    text.find(|c: char| !c.is_alphanumeric() && c != '_' && !extra.contains(c)).unwrap_or(text.len())
}

/// Command output: how it went, and the numbers in it.
fn log_tokens(source: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        let end = if c.is_alphanumeric() { word_end(rest, "") } else { c.len_utf8() };
        let word = &rest[..end];
        let kind = match word.to_lowercase().as_str() {
            "ok" | "passed" | "pass" | "success" | "succeeded" | "successful" | "true" | "done"
            | "finished" | "completed" => Kind::Good,
            "error" | "errors" | "failed" | "fail" | "failure" | "panicked" | "false" | "fatal"
            | "denied" | "traceback" | "exception" => Kind::Bad,
            "warning" | "warn" | "warnings" => Kind::Number,
            _ if c.is_ascii_digit() && word.bytes().all(|b| b.is_ascii_digit()) => Kind::Number,
            _ => Kind::Plain,
        };
        out.push((kind, word));
        rest = &rest[end..];
    }
    out
}

fn code_tokens<'a>(source: &'a str, family: &str) -> Vec<Token<'a>> {
    let hash = matches!(family, "py" | "sh" | "yaml");
    let slash = matches!(family, "js" | "rust" | "go" | "css" | "json");
    let words = keywords(family);
    let mut out: Vec<Token> = Vec::new();
    let mut at = 0;
    let until = |from: usize, end: &str, take: usize| {
        source[from..].find(end).map_or(source.len(), |found| from + found + take)
    };
    while let Some(c) = source[at..].chars().next() {
        let rest = &source[at..];
        let before = source[..at].chars().next_back();
        let fresh = before.is_none_or(char::is_whitespace);
        let (kind, end) = if family == "html" && rest.starts_with("<!--") {
            (Kind::Comment, until(at, "-->", 3))
        } else if slash && rest.starts_with("/*") {
            (Kind::Comment, until(at, "*/", 2))
        } else if (slash && rest.starts_with("//"))
            || (hash && c == '#' && fresh)
            || (family == "sql" && rest.starts_with("--"))
        {
            (Kind::Comment, until(at, "\n", 0))
        } else if family == "rust" && c == '\'' && !rest[1..].chars().nth(1).is_some_and(|c| c == '\'') {
            // A lifetime or an escaped character, not a string that runs on.
            (Kind::Plain, at + 1)
        } else if matches!(c, '"' | '\'' | '`') && !(family == "html" && c != '"') {
            let mut end = source.len();
            let mut chars = rest.char_indices().skip(1);
            while let Some((index, next)) = chars.next() {
                match next {
                    '\\' => drop(chars.next()),
                    '\n' if c != '`' && family != "sh" => {
                        end = at + index;
                        break;
                    }
                    next if next == c => {
                        end = at + index + 1;
                        break;
                    }
                    _ => {}
                }
            }
            let key = family == "json" && source[end..].trim_start().starts_with(':');
            (if key { Kind::Key } else { Kind::String }, end)
        } else if family == "html"
            && c == '<'
            && rest[1..].starts_with(|c: char| c == '/' || c.is_alphabetic())
        {
            let skip = if rest[1..].starts_with('/') { 2 } else { 1 };
            (Kind::Keyword, at + skip + word_end(&rest[skip..], "-:"))
        } else if c.is_ascii_digit() && !before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            let end = word_end(rest, ".");
            (Kind::Number, at + rest[..end].trim_end_matches('.').len())
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let end = c.len_utf8() + word_end(&rest[c.len_utf8()..], if family == "css" { "-" } else { "" });
            let (word, after) = (&rest[..end], &rest[end..]);
            let line_start = matches!(before, None | Some('\n'))
                || source[..at]
                    .rsplit('\n')
                    .next()
                    .is_some_and(|line| line.trim_start_matches([' ', '-']).is_empty());
            let kind = if family == "yaml" && line_start && after.starts_with([':', '=', ' ']) {
                let sep = after.trim_start().starts_with([':', '=']);
                if sep { Kind::Key } else { Kind::Plain }
            } else if family == "css" && after.starts_with(':') {
                Kind::Key
            } else if words.contains(&word)
                && (family != "sh" || !matches!(before, Some('/' | '-' | '.' | '_')))
            {
                Kind::Keyword
            } else if after.starts_with('(') || (family == "rust" && after.starts_with("!(")) {
                Kind::Call
            } else if c == '$' && family == "sh" {
                Kind::Key
            } else if c.is_uppercase() && matches!(family, "js" | "py" | "rust" | "go") {
                Kind::Type
            } else {
                Kind::Plain
            };
            (kind, at + end)
        } else {
            (Kind::Plain, at + c.len_utf8())
        };
        out.push((kind, &source[at..end]));
        at = end;
    }
    out
}

/// Kept from the reader: controls, and characters Slint uses as markers.
fn hidden(c: char) -> bool {
    c.is_control() || ('\u{E000}'..='\u{F8FF}').contains(&c)
}

/// Inline Markdown that shows `source` exactly, line by line. Spaces at the
/// start of a line would be dropped, so they do not break; `unspaced` undoes that.
fn markup(source: &str, lang: &str) -> String {
    marked(&tokens(source, lang))
}

fn marked(tokens: &[Token]) -> String {
    let mut out = String::new();
    let mut line_start = true;
    let mut open: Option<&str> = None;
    for (kind, text) in tokens {
        let color = kind.color();
        for c in text.chars() {
            if c == '\n' {
                if open.take().is_some() {
                    out.push_str("</font>");
                }
                out.push_str("\\\n");
                line_start = true;
                continue;
            }
            if c == ' ' || c == '\t' {
                let space = if line_start { '\u{a0}' } else { ' ' };
                (0..if c == '\t' { 4 } else { 1 }).for_each(|_| out.push(space));
                continue;
            }
            if hidden(c) {
                continue;
            }
            line_start = false;
            if open != color {
                if open.is_some() {
                    out.push_str("</font>");
                }
                if let Some(color) = color {
                    out.push_str(&format!("<font color=\"{color}\">"));
                }
                open = color;
            }
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(c);
        }
    }
    if open.is_some() {
        out.push_str("</font>");
    }
    out
}

/// How long a line up to there is as `marked` shows it.
pub fn shown(start: &str) -> usize {
    let mut leading = true;
    let of = |c: char| match c {
        ' ' | '\t' => {
            let space = if leading { '\u{a0}'.len_utf8() } else { 1 };
            space * if c == '\t' { 4 } else { 1 }
        }
        c if hidden(c) => 0,
        c => {
            leading = false;
            c.len_utf8()
        }
    };
    start.chars().map(of).sum()
}

/// Each line on its own, coloured as a part of the whole.
pub fn lines(source: &str, lang: &str) -> Vec<StyledText> {
    let mut lines: Vec<Vec<Token>> = vec![vec![]];
    for (kind, text) in tokens(source, lang) {
        for (index, part) in text.split('\n').enumerate() {
            if index > 0 {
                lines.push(vec![]);
            }
            if !part.is_empty() {
                lines.last_mut().unwrap().push((kind, part));
            }
        }
    }
    let plain =
        |line: &[Token]| StyledText::from_plain_text(&line.iter().map(|(_, text)| *text).collect::<String>());
    lines
        .iter()
        .map(|line| StyledText::from_markdown(&marked(line)).unwrap_or_else(|_| plain(line)))
        .collect()
}

pub fn styled(source: &str, lang: &str) -> StyledText {
    let source = source.trim_end();
    let plain = || StyledText::from_plain_text(source);
    if source.len() > LIMIT {
        plain()
    } else {
        StyledText::from_markdown(&markup(source, lang)).unwrap_or_else(|_| plain())
    }
}

/// Text copied out of a code block, with its ordinary spaces back.
pub fn unspaced(text: &str) -> String {
    text.replace('\u{a0}', " ")
}

/// The language a file is written in, by its ending.
pub fn lang_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().and_then(|name| name.rsplit_once('.')).map_or("", |(_, ending)| ending)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds<'a>(source: &'a str, lang: &str) -> Vec<Token<'a>> {
        tokens(source, lang).into_iter().filter(|(kind, _)| *kind != Kind::Plain).collect()
    }

    #[test]
    fn a_place_is_counted_as_shown() {
        assert_eq!((shown("  a b"), shown("\ta"), shown("é\tx")), (7, 9, 7));
    }

    #[test]
    fn code_is_told_apart() {
        use Kind::*;
        assert_eq!(
            kinds("fn main() { let x: Vec<&'a u8> = 0x1f; } // akhir", "rust"),
            [
                (Keyword, "fn"),
                (Call, "main"),
                (Keyword, "let"),
                (Type, "Vec"),
                (Number, "0x1f"),
                (Comment, "// akhir")
            ]
        );
        assert_eq!(
            kinds("cd ~/a-b && echo \"hai\n$X\" # catatan", "bash"),
            [(Keyword, "cd"), (Keyword, "echo"), (String, "\"hai\n$X\""), (Comment, "# catatan")]
        );
        assert_eq!(
            kinds("{\"a\": \"b\", \"c\": 1}", "json"),
            [(Key, "\"a\""), (String, "\"b\""), (Key, "\"c\""), (Number, "1")]
        );
        assert_eq!(kinds("+a\n-b\n@@ 1 @@\nc", "diff"), [(Good, "+a\n"), (Bad, "-b\n"), (Call, "@@ 1 @@\n")]);
        assert_eq!(
            kinds("4 passed; 1 FAILED", "log"),
            [(Number, "4"), (Good, "passed"), (Number, "1"), (Bad, "FAILED")]
        );
        assert_eq!(kinds("path: /a/b.rs\nn: 5", "yaml"), [(Key, "path"), (Key, "n"), (Number, "5")]);
    }

    /// Whatever is shown must read exactly like the source.
    #[test]
    fn nothing_is_lost_or_misread() {
        let sources = [
            "  indent\n\n\tdua  spasi   dalam\n# bukan judul\n- bukan daftar\n1. bukan nomor\n> x\n---\n===",
            "<b>&amp; <font color=\"zzz\"> `kode` **a** [x](y) \\ \\\\ ~~z~~ | a |",
            "'a' \"tak ditutup\nbaris 'dua\n`tiga",
            "é♡ (づ￣ ³￣)づ \u{E541} \u{1b}[31mmerah",
            "s='it'\\''s' ; r#\"x\"# 'static '\\n' 1..2 3.",
        ];
        for lang in ["", "rust", "sh", "json", "html", "css", "yaml", "diff", "log", "sql", "py", "js", "go"]
        {
            for source in sources {
                let markup = markup(source, lang);
                if let Err(error) = StyledText::from_markdown(&markup) {
                    panic!("{lang} {source:?}: {error}\n{markup}");
                }
                let shown = unspaced(&crate::markdown::shown(&markup));
                let wanted: std::string::String =
                    source.replace('\t', "    ").chars().filter(|c| *c == '\n' || !hidden(*c)).collect();
                assert_eq!(shown, wanted, "{lang}");
            }
        }
        assert_eq!(lang_of("/a/b.tar.rs"), "rs");
        assert_eq!(lang_of("/a.b/c"), "");
    }
}
