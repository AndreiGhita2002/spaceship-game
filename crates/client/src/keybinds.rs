//! What players can do, and which keys and mouse buttons do it. Everything that handles keys or shows
//! them on screen reads the `Keybinds` in the `Settings`, so changing one changes both.
//!
//! To add an action, add a line to `actions!`. Then use `Input::holds` or `Input::take` in `Game`, and
//! `Keybinds::prompt` or `Keybinds::name` wherever it is mentioned.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sim::INVENTORY_SLOTS;
use winit::{event::MouseButton, keyboard::KeyCode};

/// A key or something on the mouse. Keys are places on the keyboard, whatever is printed on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Trigger {
    Key(KeyCode),
    LeftClick,
    RightClick,
    MiddleClick,
    /// The buttons at the side of some mice.
    MouseBack,
    MouseForward,
    WheelUp,
    WheelDown,
}

use Trigger::{Key, LeftClick, MiddleClick, RightClick, WheelDown, WheelUp};

impl Trigger {
    pub fn of_button(button: MouseButton) -> Option<Self> {
        Some(match button {
            MouseButton::Left => LeftClick,
            MouseButton::Right => RightClick,
            MouseButton::Middle => MiddleClick,
            MouseButton::Back => Self::MouseBack,
            MouseButton::Forward => Self::MouseForward,
            MouseButton::Other(_) => return None,
        })
    }

    /// For people to read.
    pub fn name(self) -> String {
        let key = match self {
            Key(key) => key,
            LeftClick => return "Click".into(),
            RightClick => return "Right click".into(),
            MiddleClick => return "Middle click".into(),
            Self::MouseBack => return "Mouse back".into(),
            Self::MouseForward => return "Mouse forward".into(),
            WheelUp => return "Wheel up".into(),
            WheelDown => return "Wheel down".into(),
        };
        let name = match key {
            KeyCode::ControlLeft | KeyCode::ControlRight => "Ctrl",
            KeyCode::ShiftLeft | KeyCode::ShiftRight => "Shift",
            KeyCode::AltLeft | KeyCode::AltRight => "Alt",
            KeyCode::ArrowUp => "Up",
            KeyCode::ArrowDown => "Down",
            KeyCode::ArrowLeft => "Left",
            KeyCode::ArrowRight => "Right",
            KeyCode::Minus => "-",
            KeyCode::Equal => "=",
            KeyCode::Comma => ",",
            KeyCode::Period => ".",
            KeyCode::Slash => "/",
            KeyCode::Backslash => "\\",
            KeyCode::Semicolon => ";",
            KeyCode::Quote => "'",
            KeyCode::Backquote => "`",
            KeyCode::BracketLeft => "[",
            KeyCode::BracketRight => "]",
            // Like KeyW, Digit1, Space and F5.
            other => {
                let name = format!("{other:?}");
                let short = name.strip_prefix("Key").or(name.strip_prefix("Digit"));
                return short.unwrap_or(&name).into();
            }
        };
        name.into()
    }
}

/// When an action does something, and how to group them in a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Also at stations.
    General,
    /// Climbing uses the same ones, so that nobody has to change them twice.
    OnFoot,
    Piloting,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::General, Self::OnFoot, Self::Piloting];

    pub fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::OnFoot => "On foot",
            Self::Piloting => "Piloting",
        }
    }

    /// Can actions of both do something at the same time?
    fn overlaps(self, other: Self) -> bool {
        self == other || self == Self::General || other == Self::General
    }
}

macro_rules! actions {
    ($($action:ident, $saved:literal, $group:ident, $name:literal, $default:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Action {
            $(#[serde(rename = $saved)] $action,)*
        }

        impl Action {
            /// In the order to list them.
            pub const ALL: &[Self] = &[$(Self::$action),*];

            pub fn name(self) -> &'static str {
                match self { $(Self::$action => $name),* }
            }

            pub fn group(self) -> Group {
                match self { $(Self::$action => Group::$group),* }
            }

            /// The first one is what is shown on screen.
            fn default_triggers(self) -> &'static [Trigger] {
                match self { $(Self::$action => $default),* }
            }
        }
    };
}

// The action, its name when saved (never change those), when it works, its name on screen, and what does
// it by default.
actions! {
    Interact, "interact", General, "Interact", &[Key(KeyCode::KeyF)];
    Shoot, "shoot", General, "Shoot or repair", &[LeftClick];
    Look, "look", General, "Look closer", &[RightClick];
    TurnCamera, "turn-camera", General, "Drag to turn the camera", &[MiddleClick];
    ZoomIn, "zoom-in", General, "Zoom in", &[WheelUp];
    ZoomOut, "zoom-out", General, "Zoom out", &[WheelDown];
    Slot1, "slot-1", General, "Empty hands, or first mode", &[Key(KeyCode::Digit1)];
    Slot2, "slot-2", General, "Second item or mode", &[Key(KeyCode::Digit2)];
    Slot3, "slot-3", General, "Third item or mode", &[Key(KeyCode::Digit3)];
    Slot4, "slot-4", General, "Fourth item or mode", &[Key(KeyCode::Digit4)];
    Slot5, "slot-5", General, "Fifth item or mode", &[Key(KeyCode::Digit5)];
    WalkUp, "walk-up", OnFoot, "Walk up", &[Key(KeyCode::KeyW), Key(KeyCode::ArrowUp)];
    WalkLeft, "walk-left", OnFoot, "Walk left", &[Key(KeyCode::KeyA), Key(KeyCode::ArrowLeft)];
    WalkDown, "walk-down", OnFoot, "Walk down", &[Key(KeyCode::KeyS), Key(KeyCode::ArrowDown)];
    WalkRight, "walk-right", OnFoot, "Walk right", &[Key(KeyCode::KeyD), Key(KeyCode::ArrowRight)];
    CameraLeft, "camera-left", OnFoot, "Turn the camera left", &[Key(KeyCode::KeyQ)];
    CameraRight, "camera-right", OnFoot, "Turn the camera right", &[Key(KeyCode::KeyE)];
    Jump, "jump", OnFoot, "Jump", &[Key(KeyCode::Space)];
    Crouch, "crouch", OnFoot, "Crouch, or lunge in a jump", CROUCH;
    Reload, "reload", OnFoot, "Reload", &[Key(KeyCode::KeyR)];
    TieIn, "tie-in", OnFoot, "Tie in, or untie", &[Key(KeyCode::Digit6)];
    Ahead, "ahead", Piloting, "Thrust ahead", &[Key(KeyCode::KeyW), Key(KeyCode::ArrowUp)];
    Astern, "astern", Piloting, "Thrust astern", &[Key(KeyCode::KeyS), Key(KeyCode::ArrowDown)];
    StrafeLeft, "strafe-left", Piloting, "Strafe left",
        &[Key(KeyCode::KeyA), Key(KeyCode::ArrowLeft)];
    StrafeRight, "strafe-right", Piloting, "Strafe right",
        &[Key(KeyCode::KeyD), Key(KeyCode::ArrowRight)];
    TurnLeft, "turn-left", Piloting, "Turn left", &[Key(KeyCode::KeyQ)];
    TurnRight, "turn-right", Piloting, "Turn right", &[Key(KeyCode::KeyE)];
}

/// No Ctrl in browsers: together with W that closes the tab.
const CROUCH: &[Trigger] = if cfg!(target_arch = "wasm32") {
    &[Key(KeyCode::KeyC)]
} else {
    &[Key(KeyCode::KeyC), Key(KeyCode::ControlLeft), Key(KeyCode::ControlRight)]
};

impl Action {
    /// Each picks the slot of the inventory with the same place in the list.
    pub const SLOTS: [Self; INVENTORY_SLOTS] =
        [Self::Slot1, Self::Slot2, Self::Slot3, Self::Slot4, Self::Slot5];
    pub const WALK: [Self; 4] = [Self::WalkUp, Self::WalkLeft, Self::WalkDown, Self::WalkRight];
}

/// Which keys and buttons do what. Actions can have several, or none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "BTreeMap<Action, Vec<Trigger>>", into = "BTreeMap<Action, Vec<Trigger>>")]
pub struct Keybinds(BTreeMap<Action, Vec<Trigger>>);

impl Default for Keybinds {
    fn default() -> Self {
        let all = Action::ALL.iter();
        Self(all.map(|action| (*action, action.default_triggers().to_vec())).collect())
    }
}

impl From<BTreeMap<Action, Vec<Trigger>>> for Keybinds {
    /// Whatever is missing, because it is newer, gets its default.
    fn from(saved: BTreeMap<Action, Vec<Trigger>>) -> Self {
        let mut all = Self::default();
        all.0.extend(saved);
        all
    }
}

impl From<Keybinds> for BTreeMap<Action, Vec<Trigger>> {
    fn from(keybinds: Keybinds) -> Self {
        keybinds.0
    }
}

impl Keybinds {
    pub fn triggers(&self, action: Action) -> &[Trigger] {
        self.0.get(&action).map_or(&[], |triggers| triggers)
    }

    /// Everything that a key or button does. Only some of it applies at any time.
    pub fn actions(&self, trigger: Trigger) -> impl Iterator<Item = Action> + '_ {
        let all = self.0.iter().filter(move |(_, triggers)| triggers.contains(&trigger));
        all.map(|(action, _)| *action)
    }

    /// What to press for it, for people to read.
    pub fn name(&self, action: Action) -> String {
        self.triggers(action).first().map_or("no key".into(), |trigger| trigger.name())
    }

    /// All that work for it, like "C or Ctrl".
    pub fn all_names(&self, action: Action) -> String {
        let mut names: Vec<String> = self.triggers(action).iter().map(|t| t.name()).collect();
        names.dedup();
        if names.is_empty() { self.name(action) } else { names.join(" or ") }
    }

    /// The same as `name` for several that belong together, like "W/A/S/D" or "2-4".
    pub fn names(&self, actions: &[Action]) -> String {
        let names: Vec<String> = actions.iter().map(|action| self.name(*action)).collect();
        let number = |name: &String| name.parse::<u8>().ok();
        let row = names
            .windows(2)
            .all(|pair| number(&pair[0]).is_some_and(|a| number(&pair[1]) == a.checked_add(1)));
        match &names[..] {
            [first, .., last] if row && names.len() > 2 => format!("{first}-{last}"),
            _ => names.join("/"),
        }
    }

    /// Like "[F] Open hatch".
    pub fn prompt(&self, action: Action, what: &str) -> String {
        format!("[{}] {what}", self.name(action))
    }
}

/// For a window in the settings, which doesn't exist yet.
impl Keybinds {
    pub fn set(&mut self, action: Action, triggers: Vec<Trigger>) {
        self.0.insert(action, triggers);
    }

    /// Actions that would happen together because they have the same trigger. It is fine for actions to
    /// share one when they never work at the same time, like walking and piloting.
    pub fn conflicts(&self) -> Vec<(Trigger, Action, Action)> {
        let mut found = Vec::new();
        for (i, a) in Action::ALL.iter().enumerate() {
            for b in Action::ALL[i + 1..].iter().filter(|b| a.group().overlaps(b.group())) {
                let shared = self.triggers(*a).iter().filter(|t| self.triggers(*b).contains(t));
                found.extend(shared.map(|trigger| (*trigger, *a, *b)));
            }
        }
        found
    }

    /// Everything in the order to show it.
    pub fn groups(&self) -> impl Iterator<Item = (Group, Vec<(Action, &[Trigger])>)> {
        Group::ALL.into_iter().map(|group| {
            let actions = Action::ALL.iter().filter(|action| action.group() == group);
            (group, actions.map(|action| (*action, self.triggers(*action))).collect())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_no_conflicts_and_new_ones_are_found() {
        let mut keybinds = Keybinds::default();
        assert_eq!(keybinds.conflicts(), []);
        // Fine, as nobody walks while piloting.
        assert_eq!(keybinds.actions(Key(KeyCode::KeyD)).count(), 2);
        keybinds.set(Action::Jump, vec![Key(KeyCode::KeyF), Key(KeyCode::KeyG)]);
        let expected = (Key(KeyCode::KeyF), Action::Interact, Action::Jump);
        assert_eq!(keybinds.conflicts(), [expected]);
    }

    #[test]
    fn everything_is_listed_once_with_names() {
        let keybinds = Keybinds::default();
        let listed: Vec<Action> =
            keybinds.groups().flat_map(|(_, all)| all).map(|(action, _)| action).collect();
        assert_eq!(listed.len(), Action::ALL.len());
        for action in Action::ALL {
            assert!(listed.contains(action) && !action.name().is_empty());
            assert!(!keybinds.triggers(*action).is_empty(), "{action:?}");
        }
        assert!(Group::ALL.iter().all(|group| !group.name().is_empty()));
    }

    #[test]
    fn keys_are_shown_like_on_a_keyboard() {
        let mut keybinds = Keybinds::default();
        assert_eq!(keybinds.prompt(Action::Interact, "Open hatch"), "[F] Open hatch");
        assert_eq!(keybinds.all_names(Action::Crouch), "C or Ctrl");
        assert_eq!(keybinds.names(&Action::WALK), "W/A/S/D");
        assert_eq!(keybinds.names(&Action::SLOTS[1..4]), "2-4");
        assert_eq!(keybinds.names(&Action::SLOTS[..2]), "1/2");
        keybinds.set(Action::Slot3, vec![Key(KeyCode::ArrowUp)]);
        assert_eq!(keybinds.names(&Action::SLOTS[1..4]), "2/Up/4");
        keybinds.set(Action::Interact, vec![]);
        assert_eq!(keybinds.name(Action::Interact), "no key");
    }

    #[test]
    fn they_can_be_saved() {
        let mut keybinds = Keybinds::default();
        keybinds.set(Action::Jump, vec![Trigger::MouseBack, Key(KeyCode::KeyV)]);
        let text = serde_json::to_string(&keybinds).unwrap();
        assert!(text.contains(r#""jump":["mouse-back",{"key":"KeyV"}]"#), "{text}");
        assert_eq!(serde_json::from_str::<Keybinds>(&text).unwrap(), keybinds);
        // From before there was anything else.
        let old: Keybinds = serde_json::from_str(r#"{"jump":["mouse-back"]}"#).unwrap();
        assert_eq!(old.triggers(Action::Jump), [Trigger::MouseBack]);
        assert_eq!(old.name(Action::Interact), "F");
    }
}
