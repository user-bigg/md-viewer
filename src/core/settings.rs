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
    NewFile,
    NewWindow,
    OpenFile,
    ReopenTab,
    Save,
    Rename,
    NextTab,
    PreviousTab,
    Back,
    Forward,
    OlderVersion,
    NewerVersion,
    GoToFile,
    SearchFiles,
    ToggleSidebar,
    Find,
    FindNext,
    FindPrevious,
    Bigger,
    Smaller,
    NormalSize,
    Reading,
    Settings,
}

impl Action {
    fn usual(self) -> Option<Shortcut> {
        let mut actions = ACTIONS.iter();
        Shortcut::parse(actions.find(|(action, ..)| *action == self)?.2)
    }

    pub fn title(self) -> &'static str {
        let mut actions = ACTIONS.iter();
        actions
            .find(|(action, ..)| *action == self)
            .map_or("", |(_, title, _)| title)
    }
}

const ACTIONS: [(Action, &str, &str); 23] = [
    (Action::NewFile, "New file", "⌘N"),
    (Action::NewWindow, "New window", "⇧⌘N"),
    (Action::OpenFile, "Open file", "⌘O"),
    (Action::Save, "Save", "⌘S"),
    (Action::Rename, "Rename", "⌘R"),
    (Action::ReopenTab, "Reopen closed tab", "⇧⌘T"),
    (Action::NextTab, "Next tab", "⌃Tab"),
    (Action::PreviousTab, "Previous tab", "⌃⇧Tab"),
    (Action::Back, "Back", "⌘["),
    (Action::Forward, "Forward", "⌘]"),
    (Action::OlderVersion, "Older version", "⇧⌘,"),
    (Action::NewerVersion, "Newer version", "⇧⌘."),
    (Action::GoToFile, "Go to file", "⌘P"),
    (Action::SearchFiles, "Search in all files", "⇧⌘F"),
    (Action::ToggleSidebar, "Toggle sidebar", "⌘B"),
    (Action::Find, "Find", "⌘F"),
    (Action::FindNext, "Find next", "⌘G"),
    (Action::FindPrevious, "Find previous", "⇧⌘G"),
    (Action::Bigger, "Bigger text", "⌘+"),
    (Action::Smaller, "Smaller text", "⌘-"),
    (Action::NormalSize, "Normal text", "⌘0"),
    (Action::Reading, "Reading mode", "⌘E"),
    (Action::Settings, "Settings", "⌘,"),
];

const FIXED: [(&str, &str); 19] = [
    ("Quit", "⌘Q"),
    ("Close Tab", "⌘W"),
    ("Close Window", "⇧⌘W"),
    ("Minimize", "⌘M"),
    ("Tab 1", "⌘1"),
    ("Tab 2", "⌘2"),
    ("Tab 3", "⌘3"),
    ("Tab 4", "⌘4"),
    ("Tab 5", "⌘5"),
    ("Tab 6", "⌘6"),
    ("Tab 7", "⌘7"),
    ("Tab 8", "⌘8"),
    ("Tab 9", "⌘9"),
    ("Undo", "⌘Z"),
    ("Redo", "⇧⌘Z"),
    ("Cut", "⌘X"),
    ("Copy", "⌘C"),
    ("Paste", "⌘V"),
    ("Select All", "⌘A"),
];

pub const MAKE_DEFAULT: &str = "mdv:make-default";

const LAST_TABS: &str = "Reopen last tabs";
const RECENT_FILES: &str = "Remember recent files";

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

const KEYS: [(&str, char); 28] = [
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
    ("⌦", '\u{F728}'),
    ("backtick", '`'),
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
    pub fn is_usable(&self) -> bool {
        self.has_command || self.has_control || is_function_key(self.key)
    }

    pub fn normalized(self) -> Self {
        match (self.has_shift, self.key) {
            (true, '=' | '+') => Self {
                key: '+',
                has_shift: false,
                ..self
            },
            _ => self,
        }
    }

    pub fn is_readable(&self) -> bool {
        Self::parse(&self.in_cell()) == Some(*self)
    }

    fn in_cell(self) -> String {
        format!("`{self}`").replace('|', "\\|")
    }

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
        shortcut.is_usable().then(|| shortcut.normalized())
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
            (_, '\t') => out.write_str("Tab"),
            (Some((name, _)), _) => out.write_str(name),
            (None, ' ') => out.write_str("Space"),
            (None, '`') => out.write_str("Backtick"),
            (None, '\u{1B}') => out.write_str("Esc"),
            (None, '\u{F729}') => out.write_str("Home"),
            (None, '\u{F72B}') => out.write_str("End"),
            (None, '\u{F72C}') => out.write_str("PageUp"),
            (None, '\u{F72D}') => out.write_str("PageDown"),
            (None, key) if key.to_uppercase().count() == 1 => write!(out, "{}", key.to_uppercase()),
            (None, key) => write!(out, "{key}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub theme: Theme,
    pub opens_last_tabs: bool,
    pub keeps_recent: bool,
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
        let has_switches = [LAST_TABS, RECENT_FILES]
            .iter()
            .any(|name| lines.iter().any(|(_, line)| switch(line, name).is_some()));
        let is_on = |name| lines.iter().any(|(_, line)| switch(line, name) == Some(true));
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
            opens_last_tabs: is_on(LAST_TABS),
            keeps_recent: is_on(RECENT_FILES),
            problems,
            is_recognized: has_themes || has_switches || !written.is_empty(),
            shortcuts,
        }
    }

    pub fn shortcut(&self, action: Action) -> Option<Shortcut> {
        let mut known = self.shortcuts.iter();
        known.find(|(known, _)| *known == action)?.1
    }

    pub fn owner(&self, shortcut: Shortcut) -> Option<&'static str> {
        let fixed = FIXED
            .iter()
            .find(|(_, keys)| Shortcut::parse(keys) == Some(shortcut));
        let mut chosen = self.shortcuts.iter();
        let action = chosen.find(|(_, used)| *used == Some(shortcut));
        fixed
            .map(|(title, _)| *title)
            .or_else(|| action.map(|(action, _)| action.title()))
    }

    pub fn uses(&self, shortcut: Shortcut) -> bool {
        self.shortcuts.iter().any(|(_, used)| *used == Some(shortcut))
    }
}

fn split_lines(source: &str) -> impl Iterator<Item = &str> {
    let ending = if source.contains('\n') { '\n' } else { '\r' };
    source.split_inclusive(ending)
}

fn lines(source: &str) -> Vec<(usize, &str)> {
    let mut start = 0;
    let mut lines = Vec::new();
    for line in split_lines(source) {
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
    for line in split_lines(source) {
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

fn switch(line: &str, wanted: &str) -> Option<bool> {
    let (_, name, is_checked) = checkbox(line)?;
    (name == wanted.to_lowercase()).then_some(is_checked)
}

fn checkbox(line: &str) -> Option<(Range<usize>, String, bool)> {
    let item = line.trim_start();
    let item = item
        .strip_prefix(['-', '*', '+'])?
        .trim_start()
        .strip_prefix('[')?;
    let mark = item.chars().next()?;
    let name = plain(item[mark.len_utf8()..].strip_prefix(']')?);
    let start = line.len() - item.len();
    let is_checked = matches!(mark, 'x' | 'X');
    (is_checked || mark == ' ').then_some((start..start + mark.len_utf8(), name, is_checked))
}

fn theme_mark(line: &str) -> Option<(Theme, Range<usize>, bool)> {
    let (mark, name, is_checked) = checkbox(line)?;
    let name = name.strip_suffix(" theme").unwrap_or(&name);
    let mut themes = Theme::ALL.into_iter();
    let theme = themes.find(|theme| theme.name().to_lowercase() == name)?;
    Some((theme, mark, is_checked))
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

struct Row {
    action: Action,
    title: &'static str,
    keys: Range<usize>,
    shortcut: Option<Shortcut>,
}

fn cells_of(line: &str) -> Vec<Range<usize>> {
    let text = line.trim_end();
    let is_blank = |cell: &Range<usize>| text[cell.clone()].trim().is_empty();
    let trimmed = |cell: Range<usize>| {
        let inner = &text[cell.clone()];
        let start = cell.start + inner.len() - inner.trim_start().len();
        start..start + inner.trim().len()
    };
    let cells = table::split_cells(text).into_iter();
    cells
        .map(|cell| if is_blank(&cell) { cell } else { trimmed(cell) })
        .collect()
}

fn row_of(line: &str) -> Option<Row> {
    if !line.contains('|') {
        return None;
    }
    let cells = cells_of(line);
    let place = cells
        .iter()
        .position(|cell| action_named(&line[cell.clone()]).is_some())?;
    let (action, title) = action_named(&line[cells[place].clone()])?;
    let others = cells.iter().enumerate().filter(|(index, _)| *index != place);
    let mut found = others.filter_map(|(_, cell)| Some((cell, Shortcut::parse(&line[cell.clone()])?)));
    let (keys, shortcut) = match found.next() {
        Some((cell, shortcut)) => (cell, Some(shortcut)),
        None => {
            let empty = cells.iter().find(|cell| line[(*cell).clone()].trim().is_empty());
            let before = place.checked_sub(1).and_then(|place| cells.get(place));
            (empty.or(cells.get(place + 1)).or(before)?, None)
        }
    };
    Some(Row {
        action,
        title,
        keys: keys.clone(),
        shortcut,
    })
}

pub fn usual_shortcut(line: &str) -> Option<(Action, Shortcut)> {
    let row = row_of(line)?;
    let usual = row.action.usual()?;
    (row.shortcut != Some(usual)).then_some((row.action, usual))
}

pub fn shortcut_cell(line: &str) -> Option<(Action, Range<usize>)> {
    row_of(line).map(|row| (row.action, row.keys))
}

fn written_shortcuts(lines: &[(usize, &str)], problems: &mut Vec<String>) -> Vec<(Action, Written)> {
    let mut written: Vec<(Action, Written)> = Vec::new();
    for (_, line) in lines {
        let Some(row) = row_of(line) else {
            let cells = cells_of(line);
            if line.contains('|')
                && let [name, keys, ..] = &cells[..]
                && Shortcut::parse(&line[keys.clone()]).is_some()
            {
                problems.push(format!("There is no action “{}”.", &line[name.clone()]));
            }
            continue;
        };
        let title = row.title;
        if written.iter().any(|(known, _)| *known == row.action) {
            problems.push(format!("“{title}” is listed twice, the first line counts."));
            continue;
        }
        let keys = &line[row.keys.clone()];
        let keys = match row.shortcut {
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
        written.push((row.action, keys));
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
    let section = format!("{gap}{}{tail}", theme_section(theme));
    let section = match source.contains("\r\n") {
        true => section.replace('\n', "\r\n"),
        false => section,
    };
    result.insert_str(place, &section);
    result
}

pub fn with_choice(list: &str, place: usize) -> Option<String> {
    let mut result = list.to_owned();
    let mut is_theme = false;
    let mut start = 0;
    for line in split_lines(list) {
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

pub fn with_shortcut(source: &str, action: Action, shortcut: Option<Shortcut>) -> String {
    let source = completed(source);
    let mut result = source.clone();
    for (start, line) in lines(&source) {
        let Some((_, keys)) = shortcut_cell(line).filter(|(known, _)| *known == action) else {
            continue;
        };
        let text = match shortcut {
            Some(shortcut) if line[keys.clone()].trim().is_empty() => format!(" {} ", shortcut.in_cell()),
            Some(shortcut) => shortcut.in_cell(),
            None if line[keys.end..].contains('|') => String::new(),
            None => "off".to_owned(),
        };
        result.replace_range(start + keys.start..start + keys.end, &text);
        break;
    }
    result
}

fn offer() -> String {
    format!("[Open Markdown files in MD Viewer]({MAKE_DEFAULT})")
}

pub fn with_offer(source: &str) -> String {
    let mut result = source.to_owned();
    let lines = lines(source);
    let section = lines.iter().find(|(_, line)| line.starts_with("## "));
    if let Some((start, _)) = section {
        let ending = if source.contains("\r\n") { "\r\n" } else { "\n" };
        result.insert_str(*start, &format!("{}{ending}{ending}", offer()));
    }
    result
}

pub fn without_offer(source: &str) -> String {
    let offer = offer();
    let mut result = source.to_owned();
    for (start, line) in lines(source).into_iter().rev() {
        if line.trim() == offer {
            let end = start + line.len();
            let blank = split_lines(&source[end..])
                .next()
                .filter(|next| next.trim().is_empty());
            result.replace_range(start..end + blank.map_or(0, str::len), "");
        }
    }
    result
}

pub fn completed(source: &str) -> String {
    let settings = Settings::parse(source);
    let themes = with_all_themes(source, settings.theme);
    let tabs = with_switch(&themes, LAST_TABS, &start_section(false));
    let mut result = with_switch(&tabs, RECENT_FILES, &quit_section(false));
    let is_rule = |line: &str| {
        line.contains("--")
            && line.contains('|')
            && line
                .trim_matches([' ', '\t', '\r', '\n', '|', ':', '-'])
                .is_empty()
    };
    if !lines(&result).iter().any(|(_, line)| is_rule(line)) {
        let rows: Vec<Range<usize>> = lines(&result)
            .iter()
            .filter(|(_, line)| row_of(line).is_some() && cells_of(line).len() <= 2)
            .map(|(start, line)| *start..start + line.len())
            .collect();
        for row in rows.into_iter().rev() {
            result.replace_range(row, "");
        }
    }
    let known: Vec<(usize, Action)> = lines(&result)
        .iter()
        .filter_map(|(start, line)| Some((start + line.len(), row_of(line)?.action)))
        .collect();
    let newline = if result.contains("\r\n") { "\r\n" } else { "\n" };
    let missing = ACTIONS
        .iter()
        .filter(|(action, ..)| known.iter().all(|(_, other)| other != action));
    let rows: Vec<String> = missing
        .map(|(action, title, _)| {
            let keys = settings.shortcut(*action).map(Shortcut::in_cell);
            format!("| {title} | {} |{newline}", keys.unwrap_or_default())
        })
        .collect();
    if rows.is_empty() {
        return result;
    }
    let ends_line = |text: &str| text.is_empty() || text.ends_with(['\n', '\r']);
    match known.last() {
        Some((end, _)) => {
            let gap = if ends_line(&result[..*end]) { "" } else { newline };
            result.insert_str(*end, &format!("{gap}{}", rows.concat()));
        }
        None => {
            let gap = if ends_line(&result) {
                newline.to_owned()
            } else {
                newline.repeat(2)
            };
            let head = ["## Shortcuts", "", "| Action | Shortcut |", "|---|---|", ""].join(newline);
            result.push_str(&format!("{gap}{head}{}", rows.concat()));
        }
    }
    result
}

fn with_all_themes(source: &str, current: Theme) -> String {
    let known: Vec<(usize, Theme, &str)> = lines(source)
        .into_iter()
        .filter_map(|(start, line)| Some((start + line.len(), theme_mark(line)?.0, line)))
        .collect();
    let Some((end, _, line)) = known.last() else {
        return with_theme(source, current);
    };
    let missing = Theme::ALL
        .iter()
        .filter(|theme| known.iter().all(|(_, other, _)| other != *theme));
    let ending = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
    let lead = &line[..line.len() - line.trim_start().len()];
    let added: String = missing
        .map(|theme| format!("{lead}- [ ] {}{ending}", theme.name()))
        .collect();
    let gap = if line.ends_with(['\n', '\r']) || added.is_empty() {
        ""
    } else {
        ending
    };
    let mut result = source.to_owned();
    result.insert_str(*end, &format!("{gap}{added}"));
    result
}

fn with_switch(source: &str, name: &str, section: &str) -> String {
    let lines = lines(source);
    if lines.iter().any(|(_, line)| switch(line, name).is_some()) {
        return source.to_owned();
    }
    let is_choice = |line: &str| theme_mark(line).is_some() || switch(line, LAST_TABS).is_some();
    let mut marks = lines.iter().filter(|(_, line)| is_choice(line));
    let Some((start, line)) = marks.next_back() else {
        return source.to_owned();
    };
    let ending = if source.contains("\r\n") { "\r\n" } else { "\n" };
    let gap = if line.ends_with(['\n', '\r']) { "" } else { "\n" };
    let rest = &source[start + line.len()..];
    let tail = if rest.is_empty() || rest.starts_with(['\n', '\r']) {
        ""
    } else {
        "\n"
    };
    let section = format!("{gap}\n{section}{tail}").replace('\n', ending);
    let mut result = source.to_owned();
    result.insert_str(start + line.len(), &section);
    result
}

fn start_section(opens_last_tabs: bool) -> String {
    let mark = if opens_last_tabs { 'x' } else { ' ' };
    format!("## On launch\n\n- [{mark}] {LAST_TABS}\n")
}

fn quit_section(keeps_recent: bool) -> String {
    let mark = if keeps_recent { 'x' } else { ' ' };
    format!("## On quit\n\n- [{mark}] {RECENT_FILES}\n")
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
            let keys = self.shortcut(action).map(Shortcut::in_cell).unwrap_or_default();
            format!("| {title} | {keys} |\n")
        });
        format!(
            "# Settings\n\nClick a setting to change it. Changes apply at once.\n\n\
            {}\n{}\n{}\n## Shortcuts\n\n| Action | Shortcut |\n|---|---|\n{}\n\
            This page is a file, `~/.config/md-viewer/settings.md`, so your agent can change it too.\n",
            theme_section(self.theme),
            start_section(self.opens_last_tabs),
            quit_section(self.keeps_recent),
            rows.concat()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_last_tabs() {
        let only = Settings::parse("- [x] Reopen last tabs\n");
        assert!(only.is_recognized && only.opens_last_tabs);
        assert!(!Settings::default().opens_last_tabs);
        let whole = completed("- [x] Auto\r\n- [ ] Light\r\n- [ ] Dark\r\nmy note\r\n");
        assert!(
            whole.contains("- [ ] Reopen last tabs\r\n\r\n## On quit\r\n")
                && whole.contains("- [ ] Remember recent files\r\n\r\nmy note"),
            "{whole:?}"
        );
        assert_eq!(whole.matches('\n').count(), whole.matches("\r\n").count());
        assert_eq!(completed(&whole), whole);
    }

    #[test]
    fn forgets_recent_files_unless_asked() {
        assert!(!Settings::default().keeps_recent);
        let only = Settings::parse("* [X] **Remember recent files**\n");
        assert!(only.is_recognized && only.keeps_recent && !only.opens_last_tabs);
        assert!(Settings::parse(&only.to_text()).keeps_recent);
        let old = "- [x] Dark\n\n## On launch\n\n- [x] Reopen last tabs\n\n## Shortcuts\n";
        let whole = completed(old);
        assert!(whole.contains("- [x] Reopen last tabs\n\n## On quit\n\n- [ ] Remember recent files\n"));
        assert_eq!(completed(&whole), whole);
    }

    #[test]
    fn offers_to_open_files() {
        let page = Settings::default().to_text();
        let offered = with_offer(&page);
        assert!(
            offered.contains("at once.\n\n[Open Markdown files in MD Viewer](mdv:make-default)\n\n## Theme"),
            "{offered}"
        );
        assert_eq!(Settings::parse(&offered), Settings::parse(&page));
        let windows = page.replace('\n', "\r\n");
        for text in [
            &page,
            &windows,
            "## Theme",
            "text\n## Theme\n",
            "- [x] Dark\n",
            "",
        ] {
            assert_eq!(without_offer(&with_offer(text)), *text);
            assert_eq!(without_offer(text), *text);
        }
        assert_eq!(with_offer("- [x] Dark\n"), "- [x] Dark\n", "no place for it");
        let example = format!("```\n{}\n```\n", offer());
        assert_eq!(without_offer(&example), example);
    }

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
        assert_eq!(keys("Ctrl+Tab").as_deref(), Some("⌃Tab"));
        assert_eq!(keys("⌃⇧⇥").as_deref(), Some("⌃⇧Tab"));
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
    fn changes_one_shortcut_and_nothing_else() {
        let text = Settings::default().to_text();
        let keys = |text: &str| Shortcut::parse(text);
        let changed = with_shortcut(&text, Action::GoToFile, keys("⌘K"));
        assert_eq!(changed, text.replace("`⌘P`", "`⌘K`"));
        let off = with_shortcut(&changed, Action::GoToFile, None);
        assert_eq!(off, text.replace("`⌘P`", ""));
        assert_eq!(shown(&Settings::parse(&off), Action::GoToFile), None);
        assert_eq!(with_shortcut(&off, Action::GoToFile, keys("⌘P")), text);
        let pipe = with_shortcut(&text, Action::Find, keys("⌘\\|"));
        assert_eq!(
            shown(&Settings::parse(&pipe), Action::Find).as_deref(),
            Some("⌘|")
        );
    }

    #[test]
    fn every_accepted_key_can_be_read_back() {
        for (key, shown) in [
            ('`', "⌘Backtick"),
            ('ß', "⌘ß"),
            ('\u{F702}', "⌘←"),
            ('\u{F708}', "⌘F5"),
            ('|', "⌘|"),
        ] {
            let shortcut = Shortcut {
                key,
                has_command: true,
                has_control: false,
                has_option: false,
                has_shift: false,
            };
            assert_eq!(shortcut.to_string(), shown);
            assert!(shortcut.is_readable(), "{shown}");
            assert!(
                !Shortcut {
                    key: '\u{10}',
                    ..shortcut
                }
                .is_readable()
            );
        }
        assert_eq!(keys("⇧⌘=").as_deref(), Some("⌘+"));
        let bare = "Action | Keys\n---|---\nFind | `⌘K`\n";
        let off = with_shortcut(bare, Action::Find, None);
        assert_eq!(shown(&Settings::parse(&off), Action::Find), None);
        assert_eq!(
            with_shortcut(&off, Action::Find, Shortcut::parse("⌘J"))
                .matches("Find |")
                .count(),
            1
        );
        let note = "| Action | Note | Keys |\n|---|---|---|\n| Find | my note | ⌘K |\n";
        let off = with_shortcut(note, Action::Find, None);
        assert!(off.contains("my note"));
        assert!(with_shortcut(&off, Action::Find, Shortcut::parse("⌘J")).contains("my note"));
    }

    #[test]
    fn offers_the_usual_shortcut_only_when_it_differs() {
        let usual = |line: &str| usual_shortcut(line).map(|(_, keys)| keys.to_string());
        assert_eq!(usual("| Go to file | `⌘K` |").as_deref(), Some("⌘P"));
        assert_eq!(usual("| Go to file |  |").as_deref(), Some("⌘P"));
        assert_eq!(usual("| Go to file | `⌘P` |"), None);
        assert_eq!(usual("| Action | Shortcut |"), None);
    }

    #[test]
    fn a_short_file_becomes_a_whole_page() {
        for source in [
            "- [x] Dark",
            "# Mine\r\n\r\n| Find | ⌘K |\r\n\r\nnotes\r\n",
            "| Find | |",
        ] {
            let whole = completed(source);
            let (before, after) = (Settings::parse(source), Settings::parse(&whole));
            assert_eq!(
                (before.theme, before.shortcuts),
                (after.theme, after.shortcuts),
                "{source:?}"
            );
            assert!(after.problems.is_empty(), "{:?}", after.problems);
            assert_eq!(completed(&whole), whole, "{source:?}");
            assert_eq!(whole.matches("Go to file").count(), 1);
            for part in ["] Auto", "] Light", "] Dark", "|---|", "| Find |"] {
                assert_eq!(whole.matches(part).count(), 1, "{part} in {whole:?}");
            }
            assert!(
                !source.contains('\r') || !whole.replace("\r\n", "").contains(['\r', '\n']),
                "{whole:?}"
            );
        }
        let text = Settings::default().to_text();
        assert_eq!(completed(&text), text);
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
        assert_eq!(
            find(&format!("```\nnotes\n\n{row}")).as_deref(),
            Some("⌘K"),
            "an open fence"
        );
        let twice = Settings::parse(&format!("{row}| Find | hello |\n"));
        assert_eq!(twice.problems.len(), 1, "{:?}", twice.problems);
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
