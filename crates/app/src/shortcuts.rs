//! Keyboard commands in one table, which the user can change.
use crate::i18n::t;
use egui::{Event, Key, KeyboardShortcut, Modifiers};
use std::collections::BTreeMap;

/// Where a command is listed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Play,
    Edit,
    Timeline,
    File,
}
impl Group {
    /// In the order of the shortcuts sheet.
    pub const ALL: [Group; 4] = [Group::Play, Group::Edit, Group::Timeline, Group::File];
    /// Visible name.
    pub fn name(self) -> &'static str {
        t(match self {
            Group::Play => "keys.play",
            Group::Edit => "keys.edit",
            Group::Timeline => "keys.timeline",
            Group::File => "keys.file",
        })
    }
}

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };

macro_rules! commands {($($n:ident, $id:literal, $g:ident, $repeat:literal, [$(($m:expr, $k:ident)),*];)*) => {
    /// Something that can be done from the keyboard, a menu or a button.
    #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
    #[allow(missing_docs)]
    pub enum Command { $($n),* }
    impl Command {
        /// All of them, in the order of the shortcuts sheet.
        pub const ALL: &'static [Command] = &[$(Command::$n),*];
        /// Name in the settings file and, after `cmd.`, in the texts.
        pub const fn id(self) -> &'static str { match self { $(Command::$n => $id),* } }
        /// Where it is listed.
        pub const fn group(self) -> Group { match self { $(Command::$n => Group::$g),* } }
        /// Whether holding the key repeats it.
        pub const fn repeats(self) -> bool { match self { $(Command::$n => $repeat),* } }
        fn defaults(self) -> Vec<KeyboardShortcut> { match self { $(Command::$n => vec![$(KeyboardShortcut::new($m, Key::$k)),*]),* } }
    }
}}
commands! {
    PlayPause, "play", Play, false, [(NONE, Space)];
    PlayBack, "play_back", Play, false, [(NONE, J)];
    Pause, "pause", Play, false, [(NONE, K)];
    PlayForward, "play_forward", Play, false, [(NONE, L)];
    PrevFrame, "prev_frame", Play, true, [(NONE, ArrowLeft)];
    NextFrame, "next_frame", Play, true, [(NONE, ArrowRight)];
    Back10, "back_10", Play, true, [(SHIFT, ArrowLeft)];
    Forward10, "forward_10", Play, true, [(SHIFT, ArrowRight)];
    PrevCut, "prev_cut", Play, true, [(NONE, ArrowUp)];
    NextCut, "next_cut", Play, true, [(NONE, ArrowDown)];
    GoStart, "go_start", Play, false, [(NONE, Home)];
    GoEnd, "go_end", Play, false, [(NONE, End)];
    MarkIn, "mark_in", Play, false, [(NONE, I)];
    MarkOut, "mark_out", Play, false, [(NONE, O)];
    ClearRange, "clear_range", Play, false, [(Modifiers::ALT, X)];
    ToggleLoop, "loop", Play, false, [(SHIFT, L)];

    Undo, "undo", Edit, true, [(CMD, Z)];
    Redo, "redo", Edit, true, [(CMD_SHIFT, Z), (CMD, Y)];
    Cut, "cut", Edit, false, [(CMD, X)];
    Copy, "copy", Edit, false, [(CMD, C)];
    Paste, "paste", Edit, false, [(CMD, V)];
    PasteAttributes, "paste_attributes", Edit, false, [(CMD_SHIFT, V)];
    Duplicate, "duplicate", Edit, false, [(CMD, D)];
    SelectAll, "select_all", Edit, false, [(CMD, A)];
    Deselect, "deselect", Edit, false, [(NONE, Escape)];
    Delete, "delete", Edit, false, [(NONE, Delete), (NONE, Backspace)];
    RippleDelete, "ripple_delete", Edit, false, [(SHIFT, Delete), (SHIFT, Backspace)];

    SelectTool, "tool_select", Timeline, false, [(NONE, V)];
    BladeTool, "tool_blade", Timeline, false, [(NONE, C)];
    Split, "split", Timeline, false, [(NONE, S), (CMD, B)];
    AddMarker, "marker", Timeline, false, [(NONE, M)];
    ToggleSnap, "snap", Timeline, false, [(NONE, N)];
    Link, "link", Timeline, false, [(CMD, L)];
    Compound, "compound", Timeline, false, [(CMD, G)];
    Freeze, "freeze", Timeline, false, [(SHIFT, F)];
    Curves, "curves", Timeline, false, [(NONE, G)];
    ZoomIn, "zoom_in", Timeline, true, [(NONE, Plus), (NONE, Equals)];
    ZoomOut, "zoom_out", Timeline, true, [(NONE, Minus)];
    ZoomFit, "zoom_fit", Timeline, false, [(SHIFT, Z)];

    New, "new", File, false, [(CMD, N)];
    Open, "open", File, false, [(CMD, O)];
    Save, "save", File, false, [(CMD, S)];
    SaveAs, "save_as", File, false, [(CMD_SHIFT, S)];
    Import, "import", File, false, [(CMD, I)];
    Help, "help", File, false, [(NONE, Questionmark), (NONE, F1)];
}

impl Command {
    /// Visible name.
    pub fn name(self) -> &'static str {
        t(&format!("cmd.{}", self.id()))
    }
}

/// Keys of each command, with the user's changes.
#[derive(Clone, Debug)]
pub struct Keymap {
    map: BTreeMap<Command, Vec<KeyboardShortcut>>,
}
impl Default for Keymap {
    fn default() -> Self {
        Self { map: Command::ALL.iter().map(|c| (*c, c.defaults())).collect() }
    }
}

/// Signs that need shift in some keyboards: what matters is the sign, not how it was typed.
fn is_sign(k: Key) -> bool {
    matches!(k, Key::Questionmark | Key::Plus | Key::Equals | Key::Minus)
}

fn same(a: &KeyboardShortcut, b: &KeyboardShortcut) -> bool {
    let (x, y) = (a.modifiers, b.modifiers);
    a.logical_key == b.logical_key
        && x.command == y.command
        && x.alt == y.alt
        && (x.shift == y.shift || is_sign(a.logical_key))
}

impl Keymap {
    /// Keys of a command.
    pub fn keys(&self, c: Command) -> &[KeyboardShortcut] {
        self.map.get(&c).map_or(&[], Vec::as_slice)
    }
    /// Command for a key combination.
    pub fn find(&self, k: &KeyboardShortcut) -> Option<Command> {
        self.map.iter().find(|(_, v)| v.iter().any(|x| same(x, k))).map(|(c, _)| *c)
    }
    /// Gives a combination to a command, taking it away from any other, which is returned.
    pub fn assign(&mut self, c: Command, k: KeyboardShortcut) -> Option<Command> {
        let other = self.find(&k).filter(|o| *o != c);
        for v in self.map.values_mut() {
            v.retain(|x| !same(x, &k));
        }
        self.map.insert(c, vec![k]);
        other
    }
    /// Back to the original keys of one command.
    pub fn reset(&mut self, c: Command) {
        let d = c.defaults();
        for (o, v) in &mut self.map {
            if *o != c {
                v.retain(|x| !d.iter().any(|k| same(x, k)));
            }
        }
        self.map.insert(c, d);
    }
    /// Whether the keys are not the original ones.
    pub fn is_custom(&self, c: Command) -> bool {
        self.keys(c) != c.defaults()
    }
    /// What changed, for the settings file.
    pub fn overrides(&self) -> BTreeMap<String, Vec<String>> {
        self.map
            .iter()
            .filter(|(c, v)| **v != c.defaults())
            .map(|(c, v)| (c.id().to_owned(), v.iter().map(encode).collect()))
            .collect()
    }
    /// Keymap with the changes of the settings file. Unknown commands and keys are ignored.
    pub fn with_overrides(o: &BTreeMap<String, Vec<String>>) -> Self {
        let mut k = Self::default();
        for c in Command::ALL {
            if let Some(v) = o.get(c.id()) {
                k.map.insert(*c, v.iter().filter_map(|s| decode(s)).collect());
            }
        }
        k
    }
    /// Keys as shown to the user: `Ctrl+Z`, or `⇧⌘Z` on a Mac.
    pub fn text(&self, c: Command) -> String {
        self.keys(c).iter().map(show).collect::<Vec<_>>().join(t("keys.or"))
    }
    /// First combination only, for menus.
    pub fn short(&self, c: Command) -> String {
        self.keys(c).first().map(show).unwrap_or_default()
    }
    /// Name and keys, for tooltips.
    pub fn tip(&self, c: Command) -> String {
        let k = self.text(c);
        if k.is_empty() { c.name().into() } else { format!("{}  ({k})", c.name()) }
    }

    /// Takes the commands typed in this frame out of the input. What is not `allowed` stays there for others.
    pub fn take(&self, ctx: &egui::Context, allowed: impl Fn(Command) -> bool) -> Vec<Command> {
        ctx.input_mut(|i| {
            let mut out = vec![];
            i.events.retain(|e| {
                let c = match e {
                    Event::Key { key, pressed: true, repeat, modifiers, .. } => {
                        self.find(&KeyboardShortcut::new(*modifiers, *key)).filter(|c| !repeat || c.repeats())
                    }
                    // The window system turns these three into their own events.
                    Event::Copy => self.find(&KeyboardShortcut::new(CMD, Key::C)),
                    Event::Cut => self.find(&KeyboardShortcut::new(CMD, Key::X)),
                    Event::Paste(_) => self.find(&KeyboardShortcut::new(
                        if i.modifiers.shift { CMD_SHIFT } else { CMD },
                        Key::V,
                    )),
                    _ => None,
                }
                .filter(|c| allowed(*c));
                out.extend(c);
                c.is_none()
            });
            out
        })
    }
}

fn encode(k: &KeyboardShortcut) -> String {
    let m = k.modifiers;
    [(m.command, "Cmd+"), (m.alt, "Alt+"), (m.shift, "Shift+")]
        .iter()
        .filter(|x| x.0)
        .map(|x| x.1)
        .collect::<String>()
        + k.logical_key.name()
}
fn decode(s: &str) -> Option<KeyboardShortcut> {
    let (mut m, mut rest) = (Modifiers::NONE, s);
    loop {
        if let Some(r) = rest.strip_prefix("Cmd+") {
            m |= Modifiers::COMMAND;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("Alt+") {
            m |= Modifiers::ALT;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("Shift+") {
            m |= Modifiers::SHIFT;
            rest = r;
        } else {
            break;
        }
    }
    Some(KeyboardShortcut::new(m, Key::from_name(rest)?))
}
/// Combination as shown to the user.
pub fn show(k: &KeyboardShortcut) -> String {
    let m = k.modifiers;
    let key = match k.logical_key {
        Key::Space => t("key.space").into(),
        Key::Delete => t("key.delete").into(),
        Key::Backspace => t("key.backspace").into(),
        Key::Home => t("key.home").into(),
        Key::End => t("key.end").into(),
        Key::Escape => "Esc".into(),
        Key::ArrowLeft => "←".into(),
        Key::ArrowRight => "→".into(),
        Key::ArrowUp => "↑".into(),
        Key::ArrowDown => "↓".into(),
        Key::Plus => "+".into(),
        Key::Minus => "-".into(),
        Key::Equals => "=".into(),
        Key::Questionmark => "?".into(),
        k => k.name().to_string(),
    };
    if cfg!(target_os = "macos") {
        return [(m.alt, "⌥"), (m.shift, "⇧"), (m.command, "⌘")]
            .iter()
            .filter(|x| x.0)
            .map(|x| x.1)
            .collect::<String>()
            + &key;
    }
    [(m.command, "Ctrl+"), (m.alt, "Alt+"), (m.shift, t("key.shift"))]
        .iter()
        .filter(|x| x.0)
        .map(|x| x.1)
        .collect::<String>()
        + &key
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_combination_is_used_twice() {
        let k = Keymap::default();
        for c in Command::ALL {
            for s in k.keys(*c) {
                assert_eq!(k.find(s), Some(*c), "{}", show(s));
            }
        }
    }
    #[test]
    fn changes_survive_the_settings_file() {
        let mut k = Keymap::default();
        let taken = k.assign(Command::Split, KeyboardShortcut::new(CMD_SHIFT, Key::K));
        assert_eq!(taken, None);
        assert_eq!(
            k.assign(Command::AddMarker, KeyboardShortcut::new(NONE, Key::C)),
            Some(Command::BladeTool)
        );
        let back = Keymap::with_overrides(&k.overrides());
        assert_eq!(back.find(&KeyboardShortcut::new(CMD_SHIFT, Key::K)), Some(Command::Split));
        assert_eq!(back.find(&KeyboardShortcut::new(NONE, Key::C)), Some(Command::AddMarker));
        assert!(back.keys(Command::BladeTool).is_empty());
        let mut back = back;
        back.reset(Command::BladeTool);
        assert_eq!(back.find(&KeyboardShortcut::new(NONE, Key::C)), Some(Command::BladeTool));
    }
    #[test]
    fn signs_do_not_care_about_shift() {
        let k = Keymap::default();
        assert_eq!(k.find(&KeyboardShortcut::new(SHIFT, Key::Questionmark)), Some(Command::Help));
        assert_eq!(k.find(&KeyboardShortcut::new(SHIFT, Key::Z)), Some(Command::ZoomFit));
    }
}
