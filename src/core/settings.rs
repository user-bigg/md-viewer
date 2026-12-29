use std::{fmt, ops::Range};

use super::table;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Light, Self::Dark];

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    OpenFile,
    Save,
    GoToFile,
    SearchFiles,
    ToggleSidebar,
    Find,
    FindNext,
    FindPrevious,
    Bigger,
    Smaller,
    NormalSize,
    Settings,
}

const ACTIONS: [(Action, &str, &str); 12] = [
    (Action::OpenFile, "Open file", "⌘O"),
    (Action::Save, "Save", "⌘S"),
    (Action::GoToFile, "Go to file", "⌘P"),
    (Action::SearchFiles, "Search in all files", "⇧⌘F"),
    (Action::ToggleSidebar, "Toggle sidebar", "⌘B"),
    (Action::Find, "Find", "⌘F"),
    (Action::FindNext, "Find next", "⌘G"),
    (Action::FindPrevious, "Find previous", "⇧⌘G"),
    (Action::Bigger, "Bigger text", "⌘+"),
    (Action::Smaller, "Smaller text", "⌘-"),
    (Action::NormalSize, "Normal text", "⌘0"),
    (Action::Settings, "Settings", "⌘,"),
];

const FIXED: [(&str, &str); 8] = [
    ("Quit", "⌘Q"),
    ("Close", "⌘W"),
    ("Undo", "⌘Z"),
    ("Redo", "⇧⌘Z"),
    ("Cut", "⌘X"),
    ("Copy", "⌘C"),
    ("Paste", "⌘V"),
    ("Select All", "⌘A"),
];

const OFF: [&str; 5] = ["", "-", "—", "none", "off"];

const MODIFIERS: [(&str, Modifier); 12] = [
    ("command", Modifier::Command),
    ("cmd", Modifier::Command),
    ("⌘", Modifier::Command),
    ("control", Modifier::Control),
    ("ctrl", Modifier::Control),
    ("⌃", Modifier::Control),
    ("option", Modifier::Option),
    ("opt", Modifier::Option),
    ("alt", Modifier::Option),
    ("⌥", Modifier::Option),
    ("shift", Modifier::Shift),
    ("⇧", Modifier::Shift),
];

const KEYS: [(&str, char); 26] = [
    ("enter", '\r'),
    ("return", '\r'),
    ("↩", '\r'),
    ("tab", '\t'),
    ("⇥", '\t'),
    ("space", ' '),
    ("escape", '\u{1B}'),
    ("esc", '\u{1B}'),
    ("backspace", '\u{8}'),
    ("delete", '\u{8}'),
    ("home", '\u{F729}'),
    ("end", '\u{F72B}'),
    ("pageup", '\u{F72C}'),
    ("pagedown", '\u{F72D}'),
    ("⌫", '\u{8}'),
    ("up", '\u{F700}'),
    ("↑", '\u{F700}'),
    ("down", '\u{F701}'),
    ("↓", '\u{F701}'),
    ("left", '\u{F702}'),
    ("←", '\u{F702}'),
    ("right", '\u{F703}'),
    ("→", '\u{F703}'),
    ("plus", '+'),
    ("minus", '-'),
    ("comma", ','),
];

const FIRST_FUNCTION_KEY: u32 = 0xF704;
const FUNCTION_KEYS: u32 = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modifier {
    Command,
    Control,
    Option,
    Shift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub key: char,
    pub has_command: bool,
    pub has_control: bool,
    pub has_option: bool,
    pub has_shift: bool,
}

impl Shortcut {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text
            .replace('`', "")
            .replace("**", "")
            .replace("\\|", "|")
            .to_lowercase();
        let mut rest = text.trim();
        let mut shortcut = Self {
            key: ' ',
            has_command: false,
            has_control: false,
            has_option: false,
            has_shift: false,
        };
        while let Some((modifier, after)) = take_modifier(rest) {
            let flag = match modifier {
                Modifier::Command => &mut shortcut.has_command,
                Modifier::Control => &mut shortcut.has_control,
                Modifier::Option => &mut shortcut.has_option,
                Modifier::Shift => &mut shortcut.has_shift,
            };
            *flag = true;
            rest = after;
        }
        shortcut.key = key(rest)?;
        let is_function = is_function_key(shortcut.key);
        (shortcut.has_command || shortcut.has_control || is_function).then_some(shortcut)
    }
}

fn take_modifier(text: &str) -> Option<(Modifier, &str)> {
    MODIFIERS.iter().find_map(|(name, modifier)| {
        let after = text.strip_prefix(name)?;
        let is_symbol = !name.is_ascii();
        let bare = after.trim_start();
        let separated = bare
            .strip_prefix(['+', '-'])
            .map(str::trim_start)
            .filter(|rest| !rest.is_empty());
        match separated {
            Some(rest) => Some((*modifier, rest)),
            None if is_symbol || bare.len() < after.len() => Some((*modifier, bare)),
            None => None,
        }
    })
}

fn key(text: &str) -> Option<char> {
    if let Some((_, key)) = KEYS.iter().find(|(name, _)| *name == text) {
        return Some(*key);
    }
    if let Some(number) = text
        .strip_prefix('f')
        .and_then(|number| number.parse::<u32>().ok())
    {
        return (1..=FUNCTION_KEYS)
            .contains(&number)
            .then(|| char::from_u32(FIRST_FUNCTION_KEY + number - 1))?;
    }
    let mut chars = text.chars();
    let key = chars.next().filter(|_| chars.next().is_none())?;
    let key = if key == '−' { '-' } else { key };
    (!key.is_whitespace() && !key.is_control()).then_some(key)
}

fn is_function_key(key: char) -> bool {
    (FIRST_FUNCTION_KEY..FIRST_FUNCTION_KEY + FUNCTION_KEYS).contains(&u32::from(key))
}

impl fmt::Display for Shortcut {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        let modifiers = [
            (self.has_control, "⌃"),
            (self.has_option, "⌥"),
            (self.has_shift, "⇧"),
            (self.has_command, "⌘"),
        ];
        for (_, sign) in modifiers.into_iter().filter(|(is_on, _)| *is_on) {
            out.write_str(sign)?;
        }
        if is_function_key(self.key) {
            return write!(out, "F{}", u32::from(self.key) - FIRST_FUNCTION_KEY + 1);
        }
        let named = KEYS
            .iter()
            .find(|(name, key)| *key == self.key && !name.is_ascii());
        match (named, self.key) {
            (Some((name, _)), _) => out.write_str(name),
            (None, ' ') => out.write_str("Space"),
            (None, '\u{1B}') => out.write_str("Esc"),
            (None, '\u{F729}') => out.write_str("Home"),
            (None, '\u{F72B}') => out.write_str("End"),
            (None, '\u{F72C}') => out.write_str("PageUp"),
            (None, '\u{F72D}') => out.write_str("PageDown"),
            (None, key) => write!(out, "{}", key.to_uppercase()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub theme: Theme,
    pub problems: Vec<String>,
    pub is_recognized: bool,
    shortcuts: Vec<(Action, Option<Shortcut>)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self::parse("")
    }
}

impl Settings {
    pub fn parse(source: &str) -> Self {
        let mut problems = Vec::new();
        let lines = lines(source);
        let has_themes = lines.iter().any(|(_, line)| theme_mark(line).is_some());
        let mut checked: Vec<Theme> = lines
            .iter()
            .filter_map(|(_, line)| theme_mark(line))
            .filter(|(_, _, is_checked)| *is_checked)
            .map(|(theme, ..)| theme)
            .collect();
        checked.sort_by_key(|theme| theme.name());
        checked.dedup();
        let theme = match checked[..] {
            [] => Theme::Auto,
            [theme] => theme,
            _ => {
                problems.push("Several themes are checked, so the theme is Auto.".to_owned());
                Theme::Auto
            }
        };
        let written = written_shortcuts(&lines, &mut problems);
        let shortcuts = resolve(&written, &mut problems);
        Self {
            theme,
            problems,
            is_recognized: has_themes || !written.is_empty(),
            shortcuts,
        }
    }

    pub fn shortcut(&self, action: Action) -> Option<Shortcut> {
        let mut known = self.shortcuts.iter();
        known.find(|(known, _)| *known == action)?.1
    }

    pub fn uses(&self, shortcut: Shortcut) -> bool {
        self.shortcuts.iter().any(|(_, used)| *used == Some(shortcut))
    }
}

fn lines(source: &str) -> Vec<(usize, &str)> {
    let mut start = 0;
    let mut lines = Vec::new();
    for line in source.split_inclusive(['\n', '\r']) {
        lines.push((start, line));
        start += line.len();
    }
    for code in fenced(source).iter().filter(|code| code.is_closed) {
        lines.retain(|(start, _)| !code.range.contains(start));
    }
    lines
}

struct Fenced {
    range: Range<usize>,
    is_closed: bool,
}

fn fenced(source: &str) -> Vec<Fenced> {
    let mut found: Vec<Fenced> = Vec::new();
    let mut open: Option<(char, usize)> = None;
    let mut start = 0;
    for line in source.split_inclusive(['\n', '\r']) {
        let text = line.trim();
        let end = start + line.len();
        let mark = text.chars().next().filter(|mark| matches!(mark, '`' | '~'));
        let length = mark.map_or(0, |mark| text.chars().take_while(|ch| *ch == mark).count());
        let rest = &text[length..];
        match (open, mark) {
            (Some((opened, least)), Some(mark)) if mark == opened && length >= least && rest.is_empty() => {
                if let Some(code) = found.last_mut() {
                    code.range.end = end;
                    code.is_closed = true;
                }
                open = None;
            }
            (None, Some(mark)) if length >= 3 && !(mark == '`' && rest.contains('`')) => {
                open = Some((mark, length));
                found.push(Fenced {
                    range: start..source.len(),
                    is_closed: false,
                });
            }
            _ => {}
        }
        start = end;
    }
    found
}

fn plain(text: &str) -> String {
    text.replace(['*', '_', '`'], "").trim().to_lowercase()
}

fn theme_mark(line: &str) -> Option<(Theme, Range<usize>, bool)> {
    let item = line.trim_start();
    let item = item
        .strip_prefix(['-', '*', '+'])?
        .trim_start()
        .strip_prefix('[')?;
    let mark = item.chars().next()?;
    let name = plain(item[mark.len_utf8()..].strip_prefix(']')?);
    let name = name.strip_suffix(" theme").unwrap_or(&name);
    let theme = Theme::ALL
        .into_iter()
        .find(|theme| theme.name().to_lowercase() == name)?;
    let start = line.len() - item.len();
    let is_checked = matches!(mark, 'x' | 'X');
    (is_checked || mark == ' ').then_some((theme, start..start + mark.len_utf8(), is_checked))
}

enum Written {
    Off,
    Keys(Shortcut),
    Unclear,
}

fn action_named(cell: &str) -> Option<(Action, &'static str)> {
    let name = plain(cell);
    let mut actions = ACTIONS.iter();
    let (action, title, _) = actions.find(|(_, title, _)| title.to_lowercase() == name)?;
    Some((*action, *title))
}

fn written_shortcuts(lines: &[(usize, &str)], problems: &mut Vec<String>) -> Vec<(Action, Written)> {
    let mut written: Vec<(Action, Written)> = Vec::new();
    for (_, line) in lines {
        let line = line.trim();
        if !line.contains('|') {
            continue;
        }
        let cells: Vec<&str> = table::split_cells(line)
            .into_iter()
            .map(|cell| line[cell].trim())
            .collect();
        let place = cells.iter().position(|cell| action_named(cell).is_some());
        let near = |place: usize| {
            let before = place.checked_sub(1).and_then(|place| cells.get(place));
            cells.get(place + 1).or(before)
        };
        let Some((place, (action, title))) =
            place.and_then(|place| Some((place, action_named(cells[place])?)))
        else {
            if let [name, keys, ..] = cells[..]
                && Shortcut::parse(keys).is_some()
            {
                problems.push(format!("There is no action “{name}”."));
            }
            continue;
        };
        let others = cells.iter().enumerate().filter(|(index, _)| *index != place);
        let found = others.filter_map(|(_, cell)| Shortcut::parse(cell)).next();
        let Some(keys) = near(place) else {
            continue;
        };
        if written.iter().any(|(known, _)| *known == action) {
            problems.push(format!("“{title}” is listed twice, the first line counts."));
            continue;
        }
        let keys = match found {
            Some(shortcut) => Written::Keys(shortcut),
            None if OFF.contains(&plain(keys).as_str()) => Written::Off,
            None => {
                problems.push(format!(
                    "“{}” is not a shortcut for “{title}”. Use ⌘ or ⌃ with a key.",
                    keys.replace('`', "")
                ));
                Written::Unclear
            }
        };
        written.push((action, keys));
    }
    written
}

fn resolve(written: &[(Action, Written)], problems: &mut Vec<String>) -> Vec<(Action, Option<Shortcut>)> {
    let mut used: Vec<(Shortcut, &str)> = FIXED
        .iter()
        .filter_map(|(title, keys)| Some((Shortcut::parse(keys)?, *title)))
        .collect();
    let owner = |used: &[(Shortcut, &'static str)], shortcut: Shortcut| {
        used.iter()
            .find(|(known, _)| *known == shortcut)
            .map(|(_, title)| *title)
    };
    let mut resolved: Vec<Option<Option<Shortcut>>> = Vec::with_capacity(ACTIONS.len());
    for (action, title, _) in &ACTIONS {
        let own = written.iter().find(|(known, _)| known == action);
        resolved.push(match own.map(|(_, keys)| keys) {
            Some(Written::Off) => Some(None),
            Some(Written::Keys(shortcut)) => match owner(&used, *shortcut) {
                Some(other) => {
                    problems.push(format!("{shortcut} for “{title}” is taken by “{other}”."));
                    None
                }
                None => {
                    used.push((*shortcut, title));
                    Some(Some(*shortcut))
                }
            },
            Some(Written::Unclear) | None => None,
        });
    }
    let pairs = ACTIONS.iter().zip(resolved);
    pairs
        .map(|((action, title, keys), resolved)| {
            let shortcut = resolved.unwrap_or_else(|| {
                let usual = Shortcut::parse(keys)?;
                if let Some(other) = owner(&used, usual) {
                    problems.push(format!(
                        "“{title}” has no shortcut: {usual} is used by “{other}”."
                    ));
                    return None;
                }
                used.push((usual, title));
                Some(usual)
            });
            (*action, shortcut)
        })
        .collect()
}

pub fn with_theme(source: &str, theme: Theme) -> String {
    let mut result = source.to_owned();
    let mut is_found = false;
    for (start, line) in lines(source) {
        if let Some((known, mark, _)) = theme_mark(line) {
            is_found |= known == theme;
            let range = start + mark.start..start + mark.end;
            result.replace_range(range, if known == theme { "x" } else { " " });
        }
    }
    if is_found {
        return result;
    }
    let open_code = fenced(&result).into_iter().find(|code| !code.is_closed);
    let place = open_code.map_or(result.len(), |code| code.range.start);
    let gap = match &result[..place] {
        "" => "",
        before if before.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    let tail = if place < result.len() { "\n" } else { "" };
    result.insert_str(place, &format!("{gap}{}{tail}", theme_section(theme)));
    result
}

pub fn with_choice(list: &str, place: usize) -> Option<String> {
    let mut result = list.to_owned();
    let mut is_theme = false;
    let mut start = 0;
    for line in list.split_inclusive(['\n', '\r']) {
        let is_chosen = (start..start + line.len()).contains(&place);
        if let Some((_, mark, _)) = theme_mark(line) {
            is_theme |= is_chosen;
            let mark = start + mark.start..start + mark.end;
            result.replace_range(mark, if is_chosen { "x" } else { " " });
        }
        start += line.len();
    }
    is_theme.then_some(result)
}

fn theme_section(theme: Theme) -> String {
    let items = Theme::ALL.map(|known| {
        let mark = if known == theme { 'x' } else { ' ' };
        format!("- [{mark}] {}\n", known.name())
    });
    format!("## Theme\n\n{}", items.concat())
}

impl Settings {
    pub fn to_text(&self) -> String {
        let rows = ACTIONS.map(|(action, title, _)| {
            let keys = self.shortcut(action).map(|keys| format!("`{keys}`"));
            let keys = keys.unwrap_or_default().replace('|', "\\|");
            format!("| {title} | {keys} |\n")
        });
        format!(
            "# Settings\n\nChanges apply when you save this file with `⌘S`. Press `⌘,` again to go back.\n\n\
            {}\n## Shortcuts\n\n| Action | Shortcut |\n|---|---|\n{}\n\
            Write a shortcut as `⌘K`, `⇧⌘K` or `Cmd+Shift+K`. An empty cell turns it off.\n",
            theme_section(self.theme),
            rows.concat()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Option<String> {
        Shortcut::parse(text).map(|shortcut| shortcut.to_string())
    }

    fn table(rows: &str) -> Settings {
        Settings::parse(&format!("| Action | Shortcut |\n|---|---|\n{rows}"))
    }

    fn shown(settings: &Settings, action: Action) -> Option<String> {
        settings.shortcut(action).map(|shortcut| shortcut.to_string())
    }

    #[test]
    fn reads_shortcuts_as_people_write_them() {
        for text in [
            "⇧⌘K",
            "`⌘⇧k`",
            "Cmd+Shift+K",
            "shift-cmd-k",
            "Command Shift K",
            "⌘+⇧+K",
        ] {
            assert_eq!(keys(text).as_deref(), Some("⇧⌘K"), "{text}");
        }
        assert_eq!(keys("⌘+").as_deref(), Some("⌘+"));
        assert_eq!(keys("Cmd++").as_deref(), Some("⌘+"));
        assert_eq!(keys("⌘−").as_deref(), Some("⌘-"));
        assert_eq!(keys("Ctrl+Tab").as_deref(), Some("⌃⇥"));
        assert_eq!(keys("⌥⌘←").as_deref(), Some("⌥⌘←"));
        assert_eq!(keys("F5").as_deref(), Some("F5"));
        assert_eq!(keys("⌘\\|").as_deref(), Some("⌘|"));
        assert_eq!(keys("⌘Ы").as_deref(), Some("⌘Ы"));
        for text in ["", "K", "⌥K", "⇧K", "⌘", "Cmd", "⌘KK", "F99", "hello", "cmdk"] {
            assert_eq!(keys(text), None, "{text}");
        }
    }

    #[test]
    fn the_default_text_means_the_defaults() {
        let settings = Settings::parse(&Settings::default().to_text());
        assert!(settings.is_recognized && !Settings::default().is_recognized);
        assert_eq!(settings.shortcuts, Settings::default().shortcuts);
        assert!(settings.problems.is_empty());
        assert_eq!(shown(&settings, Action::SearchFiles).as_deref(), Some("⇧⌘F"));
    }

    #[test]
    fn changes_and_turns_off_shortcuts() {
        let settings = table("| **Go to file** | Cmd+K |\n| find |  |\n");
        assert_eq!(settings.problems, Vec::<String>::new());
        assert_eq!(shown(&settings, Action::GoToFile).as_deref(), Some("⌘K"));
        assert_eq!(shown(&settings, Action::Find), None);
        assert_eq!(shown(&settings, Action::Save).as_deref(), Some("⌘S"));
        let swapped = table("| Go to file | ⌘B |\n| Toggle sidebar | ⌘P |\n");
        assert!(swapped.problems.is_empty(), "two actions may swap keys");
    }

    #[test]
    fn forgives_other_ways_to_write() {
        for (row, keys) in [
            ("| Find | **Cmd+K** |", Some("⌘K")),
            ("| Find | Opt+Cmd+K |", Some("⌥⌘K")),
            ("| Find | Cmd+Delete |", Some("⌘⌫")),
            ("| Find | Cmd+PageUp |", Some("⌘PageUp")),
            ("| ⌘K | Find |", Some("⌘K")),
            ("| 1 | Find | ⌘K |", Some("⌘K")),
            ("Find | ⌘K", Some("⌘K")),
            ("| Find | - |", None),
            ("| Find | none |", None),
        ] {
            let settings = table(&format!("{row}\n"));
            assert_eq!(shown(&settings, Action::Find).as_deref(), keys, "{row}");
            assert!(settings.problems.is_empty(), "{row}: {:?}", settings.problems);
        }
    }

    #[test]
    fn code_is_skipped_only_when_it_is_closed() {
        let find = |text: &str| shown(&Settings::parse(text), Action::Find);
        let row = "| Find | ⌘K |\n";
        assert_eq!(find(&format!("```\n{row}```\n")).as_deref(), Some("⌘F"));
        assert_eq!(find(&format!("````\n```\n{row}````\n")).as_deref(), Some("⌘F"));
        assert_eq!(find(&format!("```x``` text\n{row}")).as_deref(), Some("⌘K"));
        let open = format!("{row}\n```\nnotes\n");
        assert_eq!(find(&open).as_deref(), Some("⌘K"));
        let dark = with_theme(&open, Theme::Dark);
        assert_eq!(Settings::parse(&dark).theme, Theme::Dark);
        assert!(dark.find("## Theme") < dark.find("```"));
        assert_eq!(
            with_theme(&dark, Theme::Dark),
            dark,
            "choosing again adds nothing"
        );
    }

    #[test]
    fn a_choice_touches_only_themes() {
        let list = "- [x] milk\n- [x] Auto\n- [ ] ask [x] мир\n- [ ] Dark\n";
        assert_eq!(with_choice(list, 2), None);
        let dark = list.find("Dark").unwrap();
        let chosen = "- [x] milk\n- [ ] Auto\n- [ ] ask [x] мир\n- [x] Dark\n";
        assert_eq!(with_choice(list, dark).as_deref(), Some(chosen));
        let light = with_theme("- [x] Dark\n", Theme::Light);
        assert_eq!(Settings::parse(&light).theme, Theme::Light);
        assert_eq!(
            Settings::parse(&with_theme(&light, Theme::Dark)).theme,
            Theme::Dark
        );
    }

    #[test]
    fn mistakes_keep_the_usual_shortcut() {
        let settings = table("| Go to file | hello |\n| Find | ⌘C |\n| Fly | ⌘J |\n");
        assert_eq!(settings.problems.len(), 3, "{:?}", settings.problems);
        assert_eq!(shown(&settings, Action::GoToFile).as_deref(), Some("⌘P"));
        assert_eq!(shown(&settings, Action::Find).as_deref(), Some("⌘F"));
        let twice = table("| Go to file | ⌘K |\n| Find | ⌘K |\n");
        assert_eq!(shown(&twice, Action::GoToFile).as_deref(), Some("⌘K"));
        assert_eq!(shown(&twice, Action::Find).as_deref(), Some("⌘F"));
        let taken = table("| Go to file | ⌘F |\n");
        assert_eq!(shown(&taken, Action::Find), None);
        assert_eq!(taken.problems.len(), 1);
    }

    #[test]
    fn a_damaged_file_gives_what_can_be_read() {
        let whole = "# Settings\n- [ ] Auto\n- [x] Dark\n\n| Go to file | ⌘K |\n| Find | ⌘| \u{fffd}\u{0}\n";
        let settings = Settings::parse(whole);
        assert_eq!(settings.theme, Theme::Dark);
        assert_eq!(shown(&settings, Action::GoToFile).as_deref(), Some("⌘K"));
        assert_eq!(shown(&settings, Action::Find).as_deref(), Some("⌘F"));
        let repaired = Settings::parse(&settings.to_text());
        assert_eq!(repaired.theme, Theme::Dark);
        assert_eq!(
            repaired.shortcuts, settings.shortcuts,
            "a repaired text means the same"
        );
        assert!(repaired.problems.is_empty());
        for text in [
            "",
            "\u{fffd}\u{fffd}",
            "{\"theme\": \"dark\"}",
            "# Notes\n\n| a | b |\n",
        ] {
            assert!(!Settings::parse(text).is_recognized, "{text:?}");
        }
        for (end, _) in whole.char_indices() {
            Settings::parse(&whole[..end]);
        }
    }

    #[test]
    fn reads_and_changes_the_theme() {
        let theme = |text: &str| Settings::parse(text).theme;
        assert_eq!(theme("- [ ] Auto\n- [x] Dark\n"), Theme::Dark);
        assert_eq!(theme("* [X] **light**\r\n"), Theme::Light);
        assert_eq!(theme("```\n- [x] Dark\n```\n"), Theme::Auto);
        assert_eq!(theme("- [x] Light\n- [x] Dark\n"), Theme::Auto);
        let text = Settings::default().to_text();
        let dark = with_theme(&text, Theme::Dark);
        assert_eq!(theme(&dark), Theme::Dark);
        assert_eq!(with_theme(&dark, Theme::Auto), text, "nothing else changes");
        assert_eq!(theme(&with_theme("# Mine", Theme::Light)), Theme::Light);
        assert!(with_theme("# Mine", Theme::Light).starts_with("# Mine\n\n## Theme"));
    }
}
