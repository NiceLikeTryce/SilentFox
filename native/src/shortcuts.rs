use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Key {
    code: u16,
    modifiers: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Address,
    NewTab,
    CloseTab,
    ReopenTab,
    NextTab,
    PreviousTab,
    Bookmark,
    Bookmarks,
    BookmarksToolbar,
    History,
    Extensions,
    Back,
    Forward,
    Reload,
    Fullscreen,
    Logins,
    Find,
    FindNext,
    FindPrevious,
    Downloads,
    NewWindow,
    NewPrivateWindow,
    Print,
    ZoomReset,
    ClearData,
    SavePage,
    MuteTab,
    HardReload,
    Home,
    DevTools,
    Exit,
}

pub const ACTIONS: [(Action, &str, &[&str]); 31] = [
    (Action::Address, "Focus the address bar", &["Ctrl+L", "Alt+D", "F6"]),
    (Action::NewTab, "New tab", &["Ctrl+T"]),
    (Action::CloseTab, "Close tab", &["Ctrl+W"]),
    (Action::ReopenTab, "Reopen closed tab", &["Ctrl+Shift+T"]),
    (
        Action::NextTab,
        "Select next tab",
        &["Ctrl+Tab", "Ctrl+PageDown"],
    ),
    (
        Action::PreviousTab,
        "Select previous tab",
        &["Ctrl+Shift+Tab", "Ctrl+PageUp"],
    ),
    (Action::Bookmark, "Bookmark this page", &["Ctrl+D"]),
    (Action::Bookmarks, "Show all bookmarks", &["Ctrl+Shift+O"]),
    (
        Action::BookmarksToolbar,
        "Show or hide bookmarks toolbar",
        &["Ctrl+Shift+B"],
    ),
    (Action::History, "Show browsing history", &["Ctrl+H"]),
    (Action::Extensions, "Manage extensions", &["Ctrl+Shift+A"]),
    (Action::Back, "Go back", &["Alt+Left"]),
    (Action::Forward, "Go forward", &["Alt+Right"]),
    (Action::Reload, "Reload the page", &["Ctrl+R", "F5"]),
    (Action::Fullscreen, "Toggle full screen", &["F11"]),
    (Action::Logins, "Saved passwords", &[]),
    (Action::Find, "Find in page", &["Ctrl+F"]),
    (Action::FindNext, "Find next match", &["F3", "Ctrl+G"]),
    (Action::FindPrevious, "Find previous match", &["Shift+F3", "Ctrl+Shift+G"]),
    (Action::Downloads, "Downloads", &["Ctrl+J"]),
    (Action::NewWindow, "New window", &["Ctrl+N"]),
    (Action::NewPrivateWindow, "New private window", &["Ctrl+Shift+P"]),
    (Action::Print, "Print page", &["Ctrl+P"]),
    (Action::ZoomReset, "Actual size (reset zoom)", &["Ctrl+0"]),
    (Action::ClearData, "Clear browsing data", &["Ctrl+Shift+Delete"]),
    (Action::SavePage, "Save page as", &["Ctrl+S"]),
    (Action::MuteTab, "Mute or unmute tab", &["Ctrl+M"]),
    (
        Action::HardReload,
        "Reload page (override cache)",
        &["Ctrl+Shift+R", "Ctrl+F5"],
    ),
    (Action::Home, "Go to home page", &["Alt+Home"]),
    (Action::DevTools, "Web developer tools", &["F12", "Ctrl+Shift+I"]),
    (Action::Exit, "Exit SilentFox", &["Ctrl+Shift+Q"]),
];

const CTRL: u8 = 1;
const SHIFT: u8 = 2;
const ALT: u8 = 4;

impl Key {
    fn parse(value: &str) -> Result<Self, &'static str> {
        let mut terms = value
            .split('+')
            .map(|part| part.trim().to_ascii_uppercase())
            .collect::<Vec<_>>();
        let name = terms.pop().unwrap_or_default();
        let mut modifiers = 0;
        for term in terms {
            let modifier = match term.as_str() {
                "CTRL" | "CONTROL" => CTRL,
                "SHIFT" => SHIFT,
                "ALT" => ALT,
                _ => return Err("Use Ctrl, Shift, or Alt for modifiers."),
            };
            if modifiers & modifier != 0 {
                return Err("A modifier is listed twice.");
            }
            modifiers |= modifier;
        }
        let code = match name.as_str() {
            "TAB" => 9,
            "PAGEUP" => 0x21,
            "PAGEDOWN" => 0x22,
            "HOME" => 0x24,
            "LEFT" => 0x25,
            "UP" => 0x26,
            "RIGHT" => 0x27,
            "DOWN" => 0x28,
            "DELETE" | "DEL" => 0x2e,
            _ if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() => {
                u16::from(name.as_bytes()[0])
            }
            _ => {
                0x6f + name
                    .strip_prefix('F')
                    .and_then(|f| f.parse::<u16>().ok())
                    .filter(|f| (1..=24).contains(f))
                    .ok_or("Enter a letter, digit, function key, Tab, arrow or Page Up/Down key.")?
            }
        };
        if !(0x70..=0x87).contains(&code) && modifiers & (CTRL | ALT) == 0 {
            return Err("Use Ctrl or Alt with a key that normally types or navigates.");
        }
        if modifiers == CTRL && matches!(code, 0x41 | 0x43 | 0x56 | 0x58 | 0x59 | 0x5a)
            || modifiers == ALT && matches!(code, 9 | 0x73)
        {
            return Err("That shortcut is reserved for editing or Windows.");
        }
        Ok(Self { code, modifiers })
    }

    fn label(self) -> String {
        let mut result = String::new();
        for (bit, name) in [(CTRL, "Ctrl+"), (SHIFT, "Shift+"), (ALT, "Alt+")] {
            if self.modifiers & bit != 0 {
                result.push_str(name);
            }
        }
        let key = match self.code {
            9 => "Tab".into(),
            0x21 => "PageUp".into(),
            0x22 => "PageDown".into(),
            0x24 => "Home".into(),
            0x25 => "Left".into(),
            0x26 => "Up".into(),
            0x27 => "Right".into(),
            0x28 => "Down".into(),
            0x2e => "Delete".into(),
            0x70..=0x87 => format!("F{}", self.code - 0x6f),
            code => char::from_u32(u32::from(code)).unwrap_or('?').to_string(),
        };
        result.push_str(&key);
        result
    }
}

fn defaults() -> &'static BTreeMap<Action, Vec<Key>> {
    static DEFAULTS: std::sync::OnceLock<BTreeMap<Action, Vec<Key>>> = std::sync::OnceLock::new();
    DEFAULTS.get_or_init(|| {
        ACTIONS
            .into_iter()
            .map(|(action, _, keys)| {
                (
                    action,
                    keys.iter().map(|key| Key::parse(key).unwrap()).collect(),
                )
            })
            .collect()
    })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bindings(BTreeMap<Action, Vec<Key>>);

impl Bindings {
    fn keys(&self, action: Action) -> &[Key] {
        self.0
            .get(&action)
            .map_or_else(|| defaults()[&action].as_slice(), Vec::as_slice)
    }

    pub fn action(&self, code: u16, modifiers: u8) -> Option<Action> {
        let pressed = Key { code, modifiers };
        ACTIONS
            .iter()
            .map(|(action, _, _)| *action)
            .find(|&action| self.keys(action).contains(&pressed))
    }

    pub fn owns_default(code: u16, modifiers: u8) -> bool {
        defaults()
            .values()
            .any(|keys| keys.contains(&Key { code, modifiers }))
    }

    pub fn label(&self, action: Action) -> String {
        self.keys(action)
            .iter()
            .map(|key| key.label())
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn edit(&mut self, action: Action, input: &str) -> Result<(), &'static str> {
        let keys = if input.trim().is_empty() {
            Vec::new()
        } else {
            input
                .split(',')
                .map(Key::parse)
                .collect::<Result<Vec<_>, _>>()?
        };
        if keys.len() > 3 {
            return Err("Use up to three shortcuts per action.");
        }
        for key in &keys {
            if ACTIONS
                .iter()
                .any(|(other, _, _)| *other != action && self.keys(*other).contains(key))
            {
                return Err("That shortcut is assigned to another action.");
            }
        }
        self.0.insert(action, keys);
        Ok(())
    }
}

pub fn modifiers() -> u8 {
    unsafe {
        u8::from(GetKeyState(0x11) < 0) * CTRL
            + u8::from(GetKeyState(0x10) < 0) * SHIFT
            + u8::from(GetKeyState(0x12) < 0) * ALT
    }
}

pub fn capture(code: u16) -> Option<String> {
    let key = Key { code, modifiers: modifiers() };
    let label = key.label();
    (Key::parse(&label).ok() == Some(key)).then_some(label)
}

pub(super) fn settings(app: &crate::Browser) {
    use crate::dialogs::{self, ShortcutCommand};
    loop {
        let current = app.prefs.borrow().keyboard.clone();
        let rows: Vec<_> = ACTIONS
            .iter()
            .map(|(action, label, _)| ((*label).to_owned(), current.label(*action)))
            .collect();
        let Ok(Some(choice)) = dialogs::keyboard_shortcuts(&app.window, rows) else {
            return;
        };
        let index = match choice {
            ShortcutCommand::Reset => {
                if dialogs::confirm(
                    &app.window,
                    "Restore defaults",
                    "Reset all keyboard shortcuts to defaults?",
                ) {
                    app.edit_pref(|prefs| prefs.keyboard = Bindings::default());
                }
                continue;
            }
            ShortcutCommand::Edit(index) => index,
        };
        let (action, label, _) = ACTIONS[index];
        let value = current.label(action);
        if let Ok(Some(updated)) = dialogs::shortcut_entry(
            &app.window,
            label,
            "Ctrl+K, F8, or leave blank to clear",
            &value,
            "Save",
            move |input| {
                let mut updated = current.clone();
                updated.edit(action, input)?;
                Ok(updated)
            },
        ) {
            app.edit_pref(|prefs| prefs.keyboard = updated);
        }
    }
}

#[test]
fn reassignment_frees_the_old_chord_and_checks_conflicts() {
    let mut bindings = Bindings::default();
    assert_eq!(bindings.action(0x54, CTRL), Some(Action::NewTab));
    assert!(bindings.edit(Action::NewTab, "Ctrl+W").is_err());
    assert!(bindings.edit(Action::NewTab, "Ctrl+A").is_err());
    bindings.edit(Action::NewTab, "Ctrl+K").unwrap();
    assert_eq!(bindings.action(0x54, CTRL), None);
    assert_eq!(bindings.action(0x4b, CTRL), Some(Action::NewTab));
    let restored: Bindings =
        serde_json::from_str(&serde_json::to_string(&bindings).unwrap()).unwrap();
    assert_eq!(restored.action(0x4b, CTRL), Some(Action::NewTab));
}
