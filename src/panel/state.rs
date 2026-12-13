//! What the task panel is showing and what a key or a press does to it, as
//! plain data.
//!
//! The cards, the filter tab, "+N more" opened or not, which card and button
//! has the keyboard's focus, what a first press has armed, which cards show
//! their notes, and the [`Mode`]: which of the task cards, the Ideas notepad,
//! the project list Move to workspace and Mod+Alt+W swap in, or a card's Go
//! to list is up, all live here, keyed by task uuid and slot rather than by
//! widget. The mode picks which key map a raw key goes through. Every change
//! comes back as a list of [`Effect`]s for `surface.rs` to run: draw again,
//! move the focus, spawn a command. So the rules between them (one arming at
//! a time, any re-render disarming, where the focus lands) are tested without
//! a window, and `surface.rs` only draws what this says and runs what it
//! asks. Where Edit left the panel, for the task box on that task closing to
//! take the keyboard back to, lives here too.
//! So does the peek: which task herdr's focused pane is on, whose card alone
//! the panel shows tucked away.

use crate::actions::{Action, TaskState};
use super::actions::{self, Step};
use super::keys::{self, KeyAction};
use super::model::{self, Card, Filter, Tab};
use super::projects::{Escaped, Matcher, Picked, ProjectList, Purpose, NO_DESTINATIONS};
use super::goto::{Found, GoToList, Since};
use crate::project::{Projects, Row};
use gtk4::gdk;

/// Where on a card the keyboard's focus is: its body, or one of the buttons
/// on its action row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Body,
    Button(Action),
}

/// The focused card, by its task's uuid, and the slot on it. Never "+N
/// more": Down onto it shows the cards it stands for instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Focus {
    pub uuid: String,
    pub slot: Slot,
}

impl Focus {
    pub fn body(uuid: &str) -> Focus {
        Focus { uuid: uuid.to_string(), slot: Slot::Body }
    }
}

/// What taking the keyboard on one task's card came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// The focus is on that card's body.
    Card,
    /// The card is not under All, so the focus is on the first card.
    First,
    /// No cards to take the keyboard for.
    Not,
}

/// What a first press has armed, waiting for its second. One enum, so only
/// one of Remove and Clear all can be armed at a time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Armed {
    #[default]
    None,
    /// This task's Remove reads Confirm remove.
    Remove(String),
    /// Clear all reads Confirm clear all, and the focus is off the cards.
    /// `before` is where it was, and where cancelling puts it back.
    ClearAll { before: Option<Focus> },
}

/// Where Edit left the panel as it gave the keyboard back for the task box:
/// the edited card's Edit, the tab it was pressed on and whether "+N more"
/// was opened. The box on that task closing takes the keyboard back to it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Return {
    focus: Focus,
    filter: Filter,
    expanded: bool,
}

/// A card as the panel draws it: the card, and the buttons on its action
/// row, left to right. None on "+N more".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub card: Card,
    pub actions: Vec<Action>,
    /// The task's state, for its hint; None on "+N more".
    pub state: Option<TaskState>,
}

impl Shown {
    /// What the keyboard can stop on, left to right: the body, then the
    /// buttons.
    pub fn slots(&self) -> Vec<Slot> {
        std::iter::once(Slot::Body).chain(self.actions.iter().map(|a| Slot::Button(*a))).collect()
    }
}

/// What `surface.rs` does once the state has changed, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Draw [`PanelState::visible`] again, with the tabs and Clear all, then
    /// put the focus on [`PanelState::focus`]. Or hide the panel, when
    /// [`PanelState::hidden`].
    Render,
    /// Put the focus on this card's slot, or on nothing: Clear all armed.
    Focus(Option<Focus>),
    /// The keyboard was given back: off exclusive keyboard, and the cards
    /// snapped back to the peek.
    Release,
    /// Run `niritasks` with these arguments on this monitor.
    Spawn(Vec<String>),
    /// Clear all's deletes: these tasks, one after another.
    DeleteAll(Vec<String>),
    /// Say this in a notification.
    Notify(String),
    /// Save what was typed on Ideas now, the panel having left it.
    SaveIdeas,
    /// Read the `~/Projects` folders this task can move to and hand them to
    /// [`PanelState::show_projects`]: Move to workspace's first step, which
    /// the state cannot take, having no disk to read.
    ListProjects(String),
    /// Find what the Go to list's rows need from the machine (a worktree,
    /// VS Code, a speech playing) for this task and hand it to
    /// [`PanelState::show_goto`]: Go to…'s first step, which the state
    /// cannot take, having no disk or processes to look at.
    ListGoTo(String),
    /// Scroll the highlighted row of the project list or the Go to list into view.
    ShowFolder,
    /// Empty the project list's text field: Escape with text typed.
    ClearQuery,
    /// Show or hide each card's notes as [`PanelState::shows_notes`] says,
    /// and fit the panel to the cards' new heights.
    Notes,
    /// Take the keyboard on this task's card and press this button there:
    /// Go to… or Move to workspace clicked on the peek, whose lists the
    /// keyboard drives. The surface asks herdr for the session's live agents
    /// first, as the daemon does for Mod+Alt+Ctrl+T, and hands them to
    /// [`PanelState::take_keyboard_for`].
    TakeKeyboard { uuid: String, action: Action },
}

/// Which of the screens the panel shows while it has the keyboard.
/// Without the keyboard it is always on Tasks: the peek is a task card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Mode {
    /// The task cards under their filter tabs.
    #[default]
    Tasks,
    /// The Ideas tab: the workspace's notepad in place of the cards.
    Ideas,
    /// The project list, for Move to workspace or Mod+Alt+W, with the
    /// folders and repos it was built from, so its hint and its pick mean
    /// what `project open` will.
    Projects { list: ProjectList, loaded: Projects },
    /// A card's Go to list: what can be done with its task and where it can
    /// be gone to, in place of the cards, with the project list's keys and
    /// no text field.
    GoTo(GoToList),
}

#[derive(Debug, Default)]
pub struct PanelState {
    /// Every card, uncapped and unfiltered.
    all: Vec<Card>,
    /// The panel has the keyboard, from Mod+Alt+Ctrl+T.
    keyboard: bool,
    /// The filter tab picked, or, on Ideas, the one picked before it. All
    /// whenever the panel takes the keyboard; kept across a refresh while it
    /// has it.
    filter: Filter,
    /// Which screen is up. Only ever Tasks without the keyboard, and Tasks
    /// whenever the panel takes it.
    mode: Mode,
    /// "+N more" was clicked, or Down reached it: every card shows until the
    /// panel tucks away or gives the keyboard back.
    expanded: bool,
    /// The live herdr agents in the workspace's session, asked once as the
    /// panel takes the keyboard: which Go to lists get their sessions, and
    /// which cards Ctrl+Enter takes to one.
    agents: Vec<String>,
    /// Where the keyboard's focus is. None without the keyboard, and while
    /// Clear all is armed.
    focus: Option<Focus>,
    /// The task whose card shows its notes, by uuid: one at a time, so a
    /// press on another card's body moves them there, and a second press on
    /// the same card closes them. Kept across a re-render, so a tick leaves
    /// them open; cleared as the keyboard is given back.
    notes: Option<String>,
    armed: Armed,
    /// Where Edit left the panel, until the box it opened closes. Dropped
    /// whenever the keyboard is taken or given back meanwhile, so a box
    /// closing later than that, or one opened from anywhere else, leaves the
    /// keyboard alone.
    returning: Option<Return>,
    /// The task herdr's focused pane is on, by uuid, whose card alone the
    /// panel shows tucked away: the peek. None peeks at nothing. Set by the
    /// daemon from `niritasks task peek`, and kept while the keyboard is
    /// taken and given back.
    peek: Option<String>,
}

impl PanelState {
    pub fn keyboard(&self) -> bool {
        self.keyboard
    }

    pub fn filter(&self) -> Filter {
        self.filter
    }

    /// Which screen is up: the task cards, Ideas or the project list.
    pub fn mode(&self) -> &Mode {
        &self.mode
    }

    /// On the task cards, where the tabs, Clear all and the cards' keys
    /// apply; not on Ideas or the project list.
    fn on_tasks(&self) -> bool {
        matches!(self.mode, Mode::Tasks)
    }

    /// The tab picked: a filter tab, or Ideas.
    pub fn tab(&self) -> Tab {
        if self.on_ideas() {
            Tab::Ideas
        } else {
            Tab::Filter(self.filter)
        }
    }

    /// On the Ideas tab, whose text area takes every key but Escape and the
    /// tab keys.
    pub fn on_ideas(&self) -> bool {
        matches!(self.mode, Mode::Ideas)
    }

    pub fn focus(&self) -> Option<&Focus> {
        self.focus.as_ref()
    }

    pub fn armed(&self) -> &Armed {
        &self.armed
    }

    /// This task's card shows its notes: with the keyboard, the card whose
    /// body was pressed; tucked away, the peeked card, always.
    pub fn shows_notes(&self, uuid: &str) -> bool {
        if self.keyboard {
            self.notes.as_deref() == Some(uuid)
        } else {
            self.peeked().is_some_and(|c| c.uuid.as_deref() == Some(uuid))
        }
    }

    /// The card whose action row shows: the focused one with the keyboard,
    /// the peeked one tucked away.
    pub fn row_card(&self) -> Option<&str> {
        if self.keyboard {
            self.focus.as_ref().map(|f| f.uuid.as_str())
        } else {
            self.peeked().and_then(|c| c.uuid.as_deref())
        }
    }

    /// The peeked task's card, while its task is under All: pending on this
    /// workspace, neither waiting nor finished. None otherwise, and the
    /// tucked-away panel then shows nothing.
    fn peeked(&self) -> Option<&Card> {
        let uuid = self.peek.as_deref()?;
        self.all.iter().find(|c| c.uuid.as_deref() == Some(uuid) && Filter::All.matches(c))
    }

    /// The project list, while it is up.
    pub fn projects(&self) -> Option<&ProjectList> {
        match &self.mode {
            Mode::Projects { list, .. } => Some(list),
            _ => None,
        }
    }

    /// The project list to narrow or step, while it is up.
    fn projects_mut(&mut self) -> Option<&mut ProjectList> {
        match &mut self.mode {
            Mode::Projects { list, .. } => Some(list),
            _ => None,
        }
    }

    /// The project list and the lists it was built from, while it is up.
    fn listing(&self) -> Option<(&ProjectList, &Projects)> {
        match &self.mode {
            Mode::Projects { list, loaded } => Some((list, loaded)),
            _ => None,
        }
    }

    /// The Go to list, while it is up.
    pub fn goto(&self) -> Option<&GoToList> {
        match &self.mode {
            Mode::GoTo(list) => Some(list),
            _ => None,
        }
    }

    fn goto_mut(&mut self) -> Option<&mut GoToList> {
        match &mut self.mode {
            Mode::GoTo(list) => Some(list),
            _ => None,
        }
    }

    /// On the project list or the Go to list, which draw rows in place of
    /// the cards and keep the task's focus for Escape to go back to.
    fn on_a_list(&self) -> bool {
        matches!(self.mode, Mode::Projects { .. } | Mode::GoTo(_))
    }

    /// The highlighted row of whichever list is up: what the surface
    /// darkens and scrolls to.
    pub fn row_at(&self) -> Option<usize> {
        self.projects().map(ProjectList::at).or_else(|| self.goto().map(GoToList::at))
    }

    /// Nothing to show, so the panel hides. Tucked away it shows the peeked
    /// card alone, so it hides with nothing peeked, or with a peeked task
    /// that is not under All. The keyboard's panel still has the Waiting and
    /// Finished tabs, and hides only with no task at all. On Ideas it never
    /// hides: the notepad is there with no task too. Nor on the project
    /// list, which Mod+Alt+W opens with no task.
    pub fn hidden(&self) -> bool {
        if self.keyboard {
            self.all.is_empty() && self.on_tasks()
        } else {
            self.peeked().is_none()
        }
    }

    /// The filter tabs on show, in `Filter::TABS` order: All, and every
    /// other tab with a task under it. None without the keyboard. Ideas,
    /// always shown, follows them. None on either list.
    pub fn tabs(&self) -> Vec<Filter> {
        if self.keyboard && !self.on_a_list() {
            Filter::shown(&self.all)
        } else {
            Vec::new()
        }
    }

    /// Clear all shows, on its strip under the tab bar, on the Waiting tab alone.
    pub fn shows_clear_all(&self) -> bool {
        self.keyboard && self.on_tasks() && self.filter == Filter::Waiting
    }

    /// The cards to draw, top to bottom. With the keyboard, the picked tab's,
    /// filtered before the cap so "+N more" is the rest of this tab, and
    /// uncapped once expanded. Tucked away, the peeked card alone, with its
    /// buttons: they are clicked while herdr keeps the keyboard, and with no
    /// agents asked for, its state knows of no live Claude. None on Ideas,
    /// which is a notepad, not cards, nor on the project list, which draws
    /// folders.
    pub fn visible(&self) -> Vec<Shown> {
        if !self.on_tasks() {
            return Vec::new();
        }
        if !self.keyboard {
            return self.peeked().map(|card| shown_card(card.clone(), &[])).into_iter().collect();
        }
        let picked = self.filter.pick(&self.all);
        let cards = if self.expanded { picked } else { model::cap(&picked, model::CAP) };
        cards.into_iter().map(|card| shown_card(card, &self.agents)).collect()
    }

    /// The footer under the list: the keys that act alike on every card, or
    /// the project list's own. None on Ideas, where the text area has every
    /// key, and none without the keyboard.
    pub fn footer(&self) -> Option<&'static str> {
        if !self.keyboard {
            return None;
        }
        match &self.mode {
            Mode::Ideas => None,
            Mode::Projects { list, .. } => Some(list.keys()),
            Mode::GoTo(_) => Some(super::goto::GOTO_KEYS),
            Mode::Tasks => Some(actions::CARD_KEYS),
        }
    }

    /// The hint beside this card's buttons: the focused button's key and
    /// name, or what Space does to its notes, then what Ctrl+Enter does to
    /// the task. Empty on every card but the focused one, and on the focused
    /// one while its Remove is armed: Confirm remove says what Enter does,
    /// and the hint would not fit beside it.
    pub fn card_hint(&self, uuid: &str) -> String {
        if !self.keyboard || !self.on_tasks() {
            return String::new();
        }
        let Some(focus) = self.focus.as_ref().filter(|f| f.uuid == uuid) else { return String::new() };
        if self.armed == Armed::Remove(uuid.to_string()) {
            return String::new();
        }
        let shown = self.visible();
        let Some(card) = shown.iter().find(|s| s.card.uuid.as_deref() == Some(uuid)) else { return String::new() };
        let Some(state) = card.state else { return String::new() };
        let focused = match focus.slot {
            Slot::Button(action) => Some(action),
            Slot::Body => None,
        };
        Action::hint(state, &card.actions, focused, self.shows_notes(uuid))
    }

    /// The line shown in place of cards when the tab has none: only All, on
    /// a workspace whose tasks are all waiting or finished. Never on Ideas, which has no
    /// cards to have none of.
    pub fn empty_text(&self) -> Option<&'static str> {
        if !self.on_tasks() {
            return None;
        }
        let filter = self.shown_filter();
        filter.pick(&self.all).is_empty().then(|| filter.empty_text())
    }

    /// The daemon's cards, on each tick. Nothing when they have not changed;
    /// otherwise a re-render, which disarms and keeps the focus where it can.
    /// The last task going while the panel has the keyboard gives it back, so
    /// the next card shows as a peek and the next Mod+Alt+Ctrl+T opens on All.
    /// Not on Ideas, where it could be mid-typing: giving the keyboard back
    /// there would send the next keystrokes to another window. Nor on the
    /// project list, which needs no task.
    pub fn set_cards(&mut self, cards: &[Card]) -> Vec<Effect> {
        if self.all == cards {
            return Vec::new();
        }
        self.all = cards.to_vec();
        // Notes stay shown only for a card still there: otherwise a stale
        // uuid would reopen the card unasked when it came back, with the
        // toggle unable to reach it meanwhile.
        let all = &self.all;
        self.notes = self.notes.take().filter(|uuid| all.iter().any(|c| c.uuid.as_deref() == Some(uuid.as_str())));
        // The task being moved, or whose Go to list is up, has gone (done
        // elsewhere, say): its list goes with it.
        let listed = self.projects().and_then(ProjectList::moving).or_else(|| self.goto().map(GoToList::uuid));
        let gone = listed.is_some_and(|uuid| !self.all.iter().any(|c| c.uuid.as_deref() == Some(uuid)));
        if gone {
            self.mode = Mode::Tasks;
        }
        if self.keyboard && self.all.is_empty() && self.on_tasks() {
            return self.release();
        }
        self.rerender()
    }

    /// Take the keyboard, on All every time, also when taken again while it
    /// has it, with the focus on the first card. `agents` are the session's
    /// live agent names, for the Go to list's sessions and Ctrl+Enter's.
    /// False with no cards to take it for.
    pub fn take_keyboard(&mut self, agents: Vec<String>) -> bool {
        if self.all.is_empty() {
            return false;
        }
        self.keyboard = true;
        self.agents = agents;
        self.filter = Filter::All;
        self.mode = Mode::Tasks;
        self.armed = Armed::None;
        self.returning = None;
        self.focus = first_task(&self.visible());
        true
    }

    /// Take the keyboard as `take_keyboard` does, with the focus on `uuid`'s
    /// card body instead of the first card and every card's notes hidden:
    /// herdr's task-docs.panel, from that task's pane. A card past "+N more"
    /// opens the list expanded. A task that is not under All, on another
    /// workspace or waiting or finished, leaves the focus on the first card.
    pub fn take_keyboard_on(&mut self, uuid: &str, agents: Vec<String>) -> Taken {
        if !self.take_keyboard(agents) {
            return Taken::Not;
        }
        self.notes = None;
        let Some(at) = Filter::All.pick(&self.all).iter().position(|c| c.uuid.as_deref() == Some(uuid)) else {
            return Taken::First;
        };
        if at >= model::CAP {
            self.expanded = true;
        }
        self.focus = Some(Focus::body(uuid));
        Taken::Card
    }

    /// herdr's focused pane is on this task, or on none: the card the panel
    /// shows tucked away. Nothing when it is the task already peeked at, so
    /// the focus events one switch fires draw once. With the keyboard nothing
    /// redraws: the peek shows once the keyboard is given back. Tucked away
    /// the card redraws, and a Remove armed on the old one is disarmed.
    pub fn set_peek(&mut self, uuid: Option<&str>) -> Vec<Effect> {
        if self.peek.as_deref() == uuid {
            return Vec::new();
        }
        self.peek = uuid.map(String::from);
        if self.keyboard {
            return Vec::new();
        }
        self.armed = Armed::None;
        vec![Effect::Render]
    }

    /// A click on the peek's Go to… or Move to workspace: take the keyboard
    /// on that card, as herdr's task-docs.panel does, and press the button
    /// there, its list needing the keyboard. A render of the keyboard's cards
    /// first, then the press's own effects. Nothing once the peek has moved
    /// off that card or left All, and nothing with the keyboard already
    /// taken. `agents` are as `take_keyboard`'s.
    pub fn take_keyboard_for(&mut self, uuid: &str, action: Action, agents: Vec<String>) -> Vec<Effect> {
        if self.keyboard || self.peeked().and_then(|c| c.uuid.as_deref()) != Some(uuid) {
            return Vec::new();
        }
        self.take_keyboard_on(uuid, agents);
        let mut effects = vec![Effect::Render];
        effects.extend(self.on_press(uuid, Slot::Button(action)));
        effects
    }

    /// The task box on `uuid` closing takes the keyboard back here: this
    /// panel's Edit opened it, and the keyboard has been neither taken nor
    /// given back since.
    pub fn returns_to(&self, uuid: &str) -> bool {
        !self.keyboard && self.returning.as_ref().is_some_and(|r| r.focus.uuid == uuid)
    }

    /// The task box on `uuid` closed. When this panel's Edit opened it, take
    /// the keyboard back as Edit left the panel: on that tab, or All once
    /// the tab has nothing under it, with the focus on the edited card's
    /// Edit, or the tab's first card once the edited card has left it.
    /// Nothing for any other box, and nothing with no cards to take the
    /// keyboard for. `agents` are as `take_keyboard`'s.
    pub fn take_keyboard_back(&mut self, uuid: &str, agents: Vec<String>) -> Vec<Effect> {
        if !self.returns_to(uuid) {
            return Vec::new();
        }
        let Some(back) = self.returning.take() else { return Vec::new() };
        if !self.take_keyboard(agents) {
            return Vec::new();
        }
        // The re-render keeps the focus where it can and falls back as
        // anywhere else: the card's body, the tab's first card, All.
        self.filter = back.filter;
        self.expanded = back.expanded;
        self.focus = Some(back.focus);
        self.rerender()
    }

    /// The task box on this panel's Edit will not come: the task was gone,
    /// or another box was up instead. Drop the return, so a later box on
    /// that task, from the CLI or a keybind, leaves the keyboard alone.
    pub fn forget_return(&mut self) {
        self.returning = None;
    }

    /// Mod+Alt+W: take the keyboard on the project list for opening a
    /// project, `projects` being the `~/Projects` folders and the GitHub
    /// repos not cloned yet. With no cards too, and on an unnamed workspace.
    /// It takes the panel over as `take_keyboard` does: All, nothing
    /// expanded, armed or focused.
    pub fn open_projects(&mut self, projects: Projects) -> Vec<Effect> {
        self.keyboard = true;
        self.filter = Filter::All;
        self.expanded = false;
        self.armed = Armed::None;
        self.returning = None;
        self.focus = None;
        let list = ProjectList::new(Purpose::Open, projects.rows());
        self.mode = Mode::Projects { list, loaded: projects };
        vec![Effect::Render]
    }

    /// The pointer left and the peek slid back: a Remove armed on it is
    /// disarmed, so the next click starts from Remove again. Its label comes
    /// back with the sync that follows every effect the surface runs.
    pub fn on_tuck(&mut self) -> Vec<Effect> {
        if !self.keyboard {
            self.armed = Armed::None;
        }
        Vec::new()
    }

    /// "+N more" clicked, or Down onto it: every card in its place, the focus
    /// on the first it hid so the next Down carries on down the list.
    pub fn on_more(&mut self) -> Vec<Effect> {
        self.expanded = true;
        self.armed = Armed::None;
        if self.keyboard {
            let shown = self.visible();
            self.focus = shown.get(model::CAP).and_then(|s| s.card.uuid.as_deref()).map(Focus::body);
        }
        vec![Effect::Render]
    }

    /// A click on a tab: a filter tab, or Ideas.
    pub fn on_tab(&mut self, tab: Tab) -> Vec<Effect> {
        self.pick(tab)
    }

    /// GTK moved the focus: a click on a button, or the focus an
    /// [`Effect::Focus`] asked for, which is no change. Moving off an armed
    /// Remove disarms it, and moving at all disarms Clear all. Without the
    /// keyboard it is ignored: GTK moves focus in a window that is only being
    /// shown, and the peek has none. On either list too: a row is no
    /// task's, and the task's focus is kept for Escape.
    pub fn on_focus(&mut self, focus: Option<Focus>) {
        if !self.keyboard || self.on_a_list() || self.focus == focus {
            return;
        }
        self.focus = focus;
        let keep = match &self.armed {
            Armed::Remove(uuid) => self.focus.as_ref().is_some_and(|f| {
                f.uuid == *uuid && f.slot == Slot::Button(Action::Remove)
            }),
            Armed::ClearAll { .. } => false,
            Armed::None => true,
        };
        if !keep {
            self.armed = Armed::None;
        }
    }

    /// A key while the panel has the keyboard, mapped by the mode it is in:
    /// on Tasks the letters press buttons and the digits pick tabs; on Ideas
    /// and on the project list every key is typing but the few the mode
    /// keeps. None when the key is not the panel's and GTK should have it,
    /// and always None without the keyboard: a key landing after it was
    /// given back is not for the panel.
    pub fn on_key(&mut self, key: gdk::Key, ctrl: bool, shift: bool) -> Option<Vec<Effect>> {
        if !self.keyboard {
            return None;
        }
        let action = match &self.mode {
            Mode::Ideas => keys::ideas_key_action(key, ctrl),
            Mode::Projects { .. } | Mode::GoTo(_) => keys::project_key_action(key),
            Mode::Tasks => keys::key_action(key, ctrl, shift),
        };
        self.on_action(action)
    }

    /// What a mapped key does, by mode. Pure, and the tests' way in: they
    /// drive the state with `KeyAction`s rather than key codes. None when it
    /// is not the panel's key, and GTK should have it: Enter and Space press
    /// the focused button. Armed, Clear all takes every key: Enter confirms
    /// rather than opening a card, Escape and the keys that move cancel, the
    /// tab keys switch tab as ever, and a card's keys do nothing, there being
    /// no card focused to act on. On Ideas only Escape, which goes back to
    /// the tab picked before it, and the tab keys are the panel's; the rest
    /// are typing, for the text area. On the project list Up and Down, Enter
    /// and Escape are the panel's, and the rest are typing, for its text
    /// field.
    pub(crate) fn on_action(&mut self, action: KeyAction) -> Option<Vec<Effect>> {
        if !self.keyboard {
            return None;
        }
        match &self.mode {
            // The text area's: every key is typing but these.
            Mode::Ideas => match action {
                KeyAction::Release => Some(self.leave_ideas()),
                KeyAction::Filter(_) | KeyAction::Ideas | KeyAction::PrevFilter | KeyAction::NextFilter => {
                    Some(self.filter_key(action))
                }
                _ => None,
            },
            // The project list's: Up and Down walk it, Tab marks a row, Enter
            // picks the folder (or every marked one), Escape clears the text,
            // then goes back to the cards. Every other key is typing, for the
            // text field.
            Mode::Projects { .. } => match action {
                KeyAction::Release => Some(self.escape_projects()),
                KeyAction::PrevCard | KeyAction::NextCard => Some(self.move_folder(action == KeyAction::NextCard)),
                KeyAction::Enter => {
                    let at = self.projects().map_or(0, ProjectList::at);
                    Some(self.on_folder(at))
                }
                // Tab is the panel's here, not the field's: it marks on the
                // open list and does nothing on Move's.
                KeyAction::Mark => Some(if self.projects_mut().is_some_and(ProjectList::mark) {
                    vec![Effect::Render]
                } else {
                    Vec::new()
                }),
                _ => None,
            },
            // The Go to list's: Up and Down walk it, Enter runs the row,
            // Escape goes back to the card. No text field, so every other
            // key does nothing rather than reach GTK.
            Mode::GoTo(_) => Some(match action {
                KeyAction::Release => self.close_goto(),
                KeyAction::PrevCard | KeyAction::NextCard => self.move_goto_row(action == KeyAction::NextCard),
                KeyAction::Enter => {
                    let at = self.goto().map_or(0, GoToList::at);
                    self.on_goto_row(at)
                }
                _ => Vec::new(),
            }),
            Mode::Tasks if matches!(self.armed, Armed::ClearAll { .. }) => Some(match action {
                KeyAction::Enter | KeyAction::ClearAll => self.on_clear_all(),
                KeyAction::Release
                | KeyAction::PrevCard
                | KeyAction::NextCard
                | KeyAction::PrevSlot
                | KeyAction::NextSlot => self.cancel_clear(),
                KeyAction::Filter(_) | KeyAction::Ideas | KeyAction::PrevFilter | KeyAction::NextFilter => {
                    self.filter_key(action)
                }
                KeyAction::Run(_) | KeyAction::Advance | KeyAction::Delete | KeyAction::Ignore | KeyAction::Mark => {
                    Vec::new()
                }
            }),
            Mode::Tasks => Some(match action {
                KeyAction::Enter | KeyAction::Ignore | KeyAction::Mark => return None,
                KeyAction::Release => self.release(),
                KeyAction::ClearAll => self.on_clear_all(),
                KeyAction::Filter(_) | KeyAction::Ideas | KeyAction::PrevFilter | KeyAction::NextFilter => {
                    self.filter_key(action)
                }
                KeyAction::PrevCard | KeyAction::NextCard => self.move_card(action == KeyAction::NextCard),
                KeyAction::PrevSlot | KeyAction::NextSlot => self.move_slot(action == KeyAction::NextSlot),
                KeyAction::Run(button) => self.run(button),
                KeyAction::Advance => self.advance(),
                KeyAction::Delete => self.delete(),
            }),
        }
    }

    /// A press on a task's card: a button, as a click or a key presses it,
    /// or the body, which shows the task's notes on the card, focusing it, or
    /// hides them again. Remove only arms itself the first time; the second
    /// press runs it.
    /// Everything that opens something gives the keyboard back first, so the
    /// box or terminal it opens can take it. Edit remembers where it was, for
    /// the box closing to come back to. Back, Waiting and Remove take
    /// the card off the list, so the focus moves to the next card (the one
    /// above, from the last) to still be there when the next tick drops this
    /// one. Up next keeps the card and the focus, so a second press undoes
    /// it. Move to workspace disarms and asks for the project list. Go to…
    /// disarms and asks for its list.
    /// Tucked away, the peek's buttons are clicked while herdr keeps the
    /// keyboard, and run as they would with it, but for Go to… and Move to
    /// workspace, which take the keyboard on the card first.
    pub fn on_press(&mut self, uuid: &str, slot: Slot) -> Vec<Effect> {
        if self.on_a_list() {
            return Vec::new();
        }
        let action = match slot {
            Slot::Body => return self.toggle_notes(uuid),
            Slot::Button(action) => action,
        };
        // Tucked away, Go to… and Move to workspace open lists the keyboard
        // drives: the surface takes it on this card, then presses the button
        // again from there.
        if !self.keyboard && matches!(action, Action::GoTo | Action::Move) {
            self.armed = Armed::None;
            return vec![Effect::TakeKeyboard { uuid: uuid.into(), action }];
        }
        // The rows need a look at the machine, which the surface takes: it
        // answers with show_goto. The keyboard and the focus stay put.
        if action == Action::GoTo {
            self.armed = Armed::None;
            return vec![Effect::ListGoTo(uuid.into())];
        }
        // The folders are on disk, which the surface reads: it answers
        // with show_projects. The keyboard and the focus stay put.
        if action == Action::Move {
            self.armed = Armed::None;
            return vec![Effect::ListProjects(uuid.into())];
        }
        if action == Action::Remove && self.armed != Armed::Remove(uuid.into()) {
            // Focus first: the move disarms whatever was armed before, and
            // this one is armed only after it. Tucked away there is no focus
            // to move: the peek's buttons are clicked, never focused.
            let effects = if self.keyboard { self.focus_on(Focus { uuid: uuid.into(), slot }) } else { Vec::new() };
            self.armed = Armed::Remove(uuid.into());
            return effects;
        }
        let mut effects = Vec::new();
        if action.leaves_the_list() {
            if let Some(next) = self.neighbour(uuid) {
                effects = self.focus_on(next);
            }
        } else if !action.keeps_keyboard() {
            // Read before the release, which puts the panel back on All.
            let returning = (action == Action::Edit && self.keyboard).then(|| Return {
                focus: Focus { uuid: uuid.into(), slot },
                filter: self.filter,
                expanded: self.expanded,
            });
            effects = self.release();
            self.returning = returning;
        }
        effects.push(Effect::Spawn(action.args(uuid)));
        effects
    }

    /// Show this task's notes on its card, under the line of its id and
    /// uuid, hiding any other card's, or hide them again. Only while the
    /// panel has the keyboard, and only on a card still there: anywhere else
    /// the body still does nothing. Showing them moves the focus to the
    /// card's body, so its action row, its hint and the scroll follow the
    /// card just opened, and that move disarms as any other does. Hiding
    /// them leaves the focus and anything armed as they are. The keyboard
    /// stays either way.
    fn toggle_notes(&mut self, uuid: &str) -> Vec<Effect> {
        if !self.keyboard || !self.all.iter().any(|c| c.uuid.as_deref() == Some(uuid)) {
            return Vec::new();
        }
        if self.notes.as_deref() == Some(uuid) {
            self.notes = None;
            return vec![Effect::Notes];
        }
        self.notes = Some(uuid.to_string());
        // Focus first, so the Notes effect's scroll follows this card.
        let mut effects = self.focus_on(Focus::body(uuid));
        effects.push(Effect::Notes);
        effects
    }

    /// Clear all, by its button or Ctrl+Shift+Delete. The first press arms it and
    /// takes the focus off the cards, so Enter confirms rather than pressing a
    /// card's button. The second deletes every task the Waiting tab lists,
    /// those past "+N more" too, and puts the panel on All at once rather
    /// than as each delete lands, keeping the keyboard. Nothing off the
    /// Waiting tab, where Clear all is hidden.
    pub fn on_clear_all(&mut self) -> Vec<Effect> {
        if !self.shows_clear_all() {
            return Vec::new();
        }
        if !matches!(self.armed, Armed::ClearAll { .. }) {
            let before = self.focus.take();
            self.armed = Armed::ClearAll { before };
            return vec![Effect::Focus(None)];
        }
        let uuids = Filter::Waiting.uuids(&self.all);
        let mut effects = self.pick(Tab::Filter(Filter::All));
        if !uuids.is_empty() {
            effects.push(Effect::DeleteAll(uuids));
        }
        effects
    }

    /// The folders Move to workspace asked for, `rows`, out of `projects`:
    /// the project list in place of the cards, the keyboard on the first.
    /// With none, a notification and the cards stay. Nothing without the
    /// keyboard, or once the task has left the cards.
    pub fn show_projects(&mut self, uuid: &str, rows: Vec<Row>, projects: Projects) -> Vec<Effect> {
        if !self.keyboard {
            return Vec::new();
        }
        let Some(text) = self.all.iter().find(|c| c.uuid.as_deref() == Some(uuid)).map(|c| c.text.clone()) else {
            return Vec::new();
        };
        if rows.is_empty() {
            return vec![Effect::Notify(NO_DESTINATIONS.into())];
        }
        self.armed = Armed::None;
        self.mode = Mode::Projects {
            list: ProjectList::new(Purpose::Move { uuid: uuid.into(), text }, rows),
            loaded: projects,
        };
        vec![Effect::Render]
    }

    /// The project list's text field changed: narrow the list to `query`,
    /// ranked by `matcher`. Nothing when the text is what it was, as when
    /// Escape empties the field.
    pub fn on_query(&mut self, query: &str, matcher: Matcher) -> Vec<Effect> {
        if self.projects_mut().is_some_and(|list| list.narrow(query, matcher)) {
            vec![Effect::Render]
        } else {
            Vec::new()
        }
    }

    /// The project list's line under its title, when it has one: what Enter
    /// will do with the text typed.
    pub fn hint(&self) -> Option<String> {
        let (list, loaded) = self.listing()?;
        list.hint(loaded)
    }

    /// A folder on the project list, by Enter or a click. Moving, `task
    /// move` takes the task there, back on the cards with the focus on the
    /// next one, since the task leaves this workspace; the keyboard stays.
    /// Opening, `project open` opens it, or makes a folder of a new name
    /// with nothing matching, and the keyboard goes back first: the user is
    /// off to that workspace. Nothing with no row and no new name.
    pub fn on_folder(&mut self, at: usize) -> Vec<Effect> {
        let Some((list, loaded)) = self.listing() else { return Vec::new() };
        let Picked::Spawn(args) = list.pick(at, loaded) else { return Vec::new() };
        let purpose = list.purpose().clone();
        self.mode = Mode::Tasks;
        match purpose {
            Purpose::Open => {
                let mut effects = self.release();
                effects.push(Effect::Spawn(args));
                effects
            }
            Purpose::Move { uuid, .. } => {
                if let Some(next) = self.neighbour(&uuid) {
                    self.focus = Some(next);
                }
                let mut effects = self.rerender();
                effects.push(Effect::Spawn(args));
                effects
            }
        }
    }

    /// What the surface found for Go to… on this task's card: its Go to
    /// list in place of the cards, the first row highlighted. `modified` is
    /// when a document's file last changed, for a document whose note's
    /// date cannot be read. Nothing without the keyboard, with a list
    /// already up, or for a card no longer there.
    pub fn show_goto(&mut self, uuid: &str, found: Found, modified: &dyn Fn(&str) -> Option<i64>) -> Vec<Effect> {
        if !self.keyboard || self.on_a_list() {
            return Vec::new();
        }
        let Some(card) = self.all.iter().find(|c| c.uuid.as_deref() == Some(uuid)) else { return Vec::new() };
        let since = Since::of(card.report.as_ref(), card.branch_report.as_ref(), card.plan.as_ref(), card.spec.as_ref(), modified);
        let Some(list) = card.state(&self.agents).and_then(|state| GoToList::new(uuid, &card.text, state, found, since))
        else {
            return Vec::new();
        };
        self.mode = Mode::GoTo(list);
        vec![Effect::Render]
    }

    /// A row on the Go to list, by Enter or a click: its command, after the
    /// keyboard is given back, since the row opens something elsewhere, a
    /// herdr tab, a browser, a terminal or an editor; or, for Read aloud,
    /// which plays in the background, after going back to the cards with the
    /// keyboard kept. Nothing once the list has gone.
    pub fn on_goto_row(&mut self, at: usize) -> Vec<Effect> {
        let Some(list) = self.goto() else { return Vec::new() };
        let Some(item) = list.item(at) else { return Vec::new() };
        let args = item.args(list.uuid());
        let mut effects = if item.keeps_keyboard() { self.close_goto() } else { self.release() };
        effects.push(Effect::Spawn(args));
        effects
    }

    /// Escape on the Go to list: back to the cards, on the card and slot
    /// the focus was on, keeping the keyboard.
    fn close_goto(&mut self) -> Vec<Effect> {
        self.mode = Mode::Tasks;
        self.rerender()
    }

    /// Up and Down on the Go to list, stopping at the ends.
    fn move_goto_row(&mut self, forward: bool) -> Vec<Effect> {
        match self.goto_mut() {
            Some(list) => {
                list.step(forward);
                vec![Effect::ShowFolder]
            }
            None => Vec::new(),
        }
    }

    /// Give the keyboard back: the keyboard's cards go (the peek shows
    /// again), its notes hidden, All for the next time, and nothing
    /// expanded, armed or focused.
    fn release(&mut self) -> Vec<Effect> {
        if !self.keyboard {
            return Vec::new();
        }
        self.keyboard = false;
        self.agents.clear();
        self.expanded = false;
        self.filter = Filter::All;
        self.mode = Mode::Tasks;
        self.armed = Armed::None;
        self.returning = None;
        self.focus = None;
        self.notes = None;
        vec![Effect::Render, Effect::Release]
    }

    /// The tab the cards are drawn under: only the keyboard's panel has tabs.
    fn shown_filter(&self) -> Filter {
        if self.keyboard {
            self.filter
        } else {
            Filter::All
        }
    }

    /// Show this tab: a filter tab's cards, or Ideas. Nothing without the
    /// keyboard, for a filter tab hidden for having no tasks, or for the tab
    /// already picked. Leaving Ideas for a filter tab once the last task has
    /// gone gives the keyboard back, as the last task going does off Ideas:
    /// with no cards the panel hides, and must not hide holding the keyboard.
    /// Leaving Ideas saves what was typed there at once.
    fn pick(&mut self, tab: Tab) -> Vec<Effect> {
        if !self.keyboard || self.on_a_list() || self.tab() == tab {
            return Vec::new();
        }
        if matches!(tab, Tab::Filter(_)) && self.all.is_empty() {
            return self.release();
        }
        let leaving_ideas = self.on_ideas();
        match tab {
            Tab::Filter(filter) if !Filter::shown(&self.all).contains(&filter) => return Vec::new(),
            Tab::Filter(filter) => {
                self.filter = filter;
                self.mode = Mode::Tasks;
            }
            Tab::Ideas => self.mode = Mode::Ideas,
        }
        let mut effects = self.rerender();
        if leaving_ideas {
            effects.push(Effect::SaveIdeas);
        }
        effects
    }

    /// Escape on Ideas: back to the task list, on the filter tab picked
    /// before Ideas, or All once that tab has nothing left under it. The
    /// panel keeps the keyboard; a second Escape gives it back.
    fn leave_ideas(&mut self) -> Vec<Effect> {
        let back = if Filter::shown(&self.all).contains(&self.filter) { self.filter } else { Filter::All };
        self.pick(Tab::Filter(back))
    }

    /// Escape on the project list: with text typed, clear it and show every
    /// folder again; with none, back to the cards, on the card and slot the
    /// focus was on; or, on the open list, the keyboard given back.
    fn escape_projects(&mut self) -> Vec<Effect> {
        let Some(list) = self.projects_mut() else { return Vec::new() };
        match list.escape() {
            Escaped::Cleared => vec![Effect::ClearQuery, Effect::Render],
            Escaped::Closed => {
                // The open list was asked for from anywhere, not from the
                // cards, which there may be none of: it closes the panel.
                let open = list.purpose() == &Purpose::Open;
                if open {
                    return self.release();
                }
                self.mode = Mode::Tasks;
                self.rerender()
            }
        }
    }

    /// Up and Down on the project list, stopping at the ends. Nothing when no
    /// folder matches.
    fn move_folder(&mut self, forward: bool) -> Vec<Effect> {
        if self.projects_mut().is_some_and(|list| list.step(forward)) {
            vec![Effect::ShowFolder]
        } else {
            Vec::new()
        }
    }

    /// 1 to 6 pick a filter tab and 7 Ideas; [ and ] step along the tabs on
    /// show, Ideas the last, stopping at the ends.
    fn filter_key(&mut self, key: KeyAction) -> Vec<Effect> {
        let to = match key {
            KeyAction::Filter(filter) => Tab::Filter(filter),
            KeyAction::Ideas => Tab::Ideas,
            _ => {
                let shown = Tab::shown(&self.all);
                let at = shown.iter().position(|t| *t == self.tab()).unwrap_or(0);
                shown[keys::step(at, shown.len(), key == KeyAction::NextFilter)]
            }
        };
        self.pick(to)
    }

    /// Everything a re-render does to the state. A tab shows only while it
    /// has tasks, so once the last under the picked tab goes, the panel is on
    /// All. Any re-render disarms, a tab switch included. The focus stays on
    /// the same card and slot; on the card's body when it lost that button
    /// (Stop on a task that just stopped); on the first card when the card
    /// left. On Ideas no card has the focus: the text area has it.
    fn rerender(&mut self) -> Vec<Effect> {
        if self.keyboard && !Filter::shown(&self.all).contains(&self.filter) {
            self.filter = Filter::All;
        }
        self.armed = Armed::None;
        // Either list keeps the task's focus for Escape to go back to.
        if self.on_a_list() {
            return vec![Effect::Render];
        }
        self.focus = if self.keyboard && !self.on_ideas() {
            let shown = self.visible();
            let kept = self.focus.take().and_then(|f| {
                let card = shown.iter().find(|s| s.card.uuid.as_deref() == Some(f.uuid.as_str()))?;
                let slot = if card.slots().contains(&f.slot) { f.slot } else { Slot::Body };
                Some(Focus { uuid: f.uuid, slot })
            });
            kept.or_else(|| first_task(&shown))
        } else {
            None
        };
        vec![Effect::Render]
    }

    /// Move the focus here, as GTK will once it runs the effect.
    fn focus_on(&mut self, focus: Focus) -> Vec<Effect> {
        self.on_focus(Some(focus.clone()));
        vec![Effect::Focus(Some(focus))]
    }

    /// The index in `shown` of the card the keys act on: the focused one, or
    /// the first when the focus is on none.
    fn current(&self, shown: &[Shown]) -> Option<usize> {
        let focused = self
            .focus
            .as_ref()
            .and_then(|f| shown.iter().position(|s| s.card.uuid.as_deref() == Some(f.uuid.as_str())));
        focused.or_else(|| (!shown.is_empty()).then_some(0))
    }

    /// Up and Down land on a card's body. "+N more" is always last, so only
    /// Down reaches it, and it shows the cards it stands for there and then.
    fn move_card(&mut self, forward: bool) -> Vec<Effect> {
        let shown = self.visible();
        let Some(at) = self.current(&shown) else { return Vec::new() };
        match shown[keys::step(at, shown.len(), forward)].card.uuid.as_deref() {
            Some(uuid) => self.focus_on(Focus::body(uuid)),
            None => self.on_more(),
        }
    }

    /// Left, Right and Tab move along the focused card.
    fn move_slot(&mut self, forward: bool) -> Vec<Effect> {
        let shown = self.visible();
        let Some(card) = self.current(&shown).map(|at| &shown[at]) else { return Vec::new() };
        let Some(uuid) = card.card.uuid.clone() else { return Vec::new() };
        let slots = card.slots();
        let slot = self.focus.as_ref().filter(|f| f.uuid == uuid).map_or(Slot::Body, |f| f.slot);
        let at = slots.iter().position(|s| *s == slot).unwrap_or(0);
        self.focus_on(Focus { uuid, slot: slots[keys::step(at, slots.len(), forward)] })
    }

    /// A letter, or Delete: press that button on the focused card, as a
    /// click does. Nothing when the card has no such button: Stop on a task
    /// that is not active, a letter on "+N more".
    fn run(&mut self, action: Action) -> Vec<Effect> {
        let shown = self.visible();
        let Some(card) = self.current(&shown).map(|at| &shown[at]) else { return Vec::new() };
        match &card.card.uuid {
            Some(uuid) if card.actions.contains(&action) => self.on_press(uuid, Slot::Button(action)),
            _ => Vec::new(),
        }
    }

    /// Ctrl+Delete: the focused card's Remove as its second press, from
    /// whichever slot has the focus — deleted at once with no Confirm
    /// remove, the focus on to the neighbour and the keyboard kept. Nothing
    /// with no card focused, or on one without Remove.
    fn delete(&mut self) -> Vec<Effect> {
        let shown = self.visible();
        let Some(card) = self.current(&shown).map(|at| &shown[at]) else { return Vec::new() };
        let Some(uuid) = card.card.uuid.clone().filter(|_| card.actions.contains(&Action::Remove)) else {
            return Vec::new();
        };
        // Armed first, so on_press takes this as the second press. Moving to
        // the neighbour is what disarms a second Delete; the only card has
        // none, so it is disarmed here.
        self.armed = Armed::Remove(uuid.clone());
        let effects = self.on_press(&uuid, Slot::Button(Action::Remove));
        self.armed = Armed::None;
        effects
    }

    /// Ctrl+Enter: the focused card's Refine, or its Start once it is
    /// planned, keeping the keyboard and the focus so the user can go on down
    /// the list — not through `on_press`, which would give the keyboard
    /// back. On a worked task with a Claude it goes to the session, giving
    /// the keyboard back first, as the Go to list's session rows do. A
    /// button step only when the card has that button; Refine, which has
    /// none, whenever it is the step.
    fn advance(&mut self) -> Vec<Effect> {
        let shown = self.visible();
        let Some(card) = self.current(&shown).map(|at| &shown[at]) else { return Vec::new() };
        let Some(uuid) = card.card.uuid.clone() else { return Vec::new() };
        let Some(state) = card.state else { return Vec::new() };
        match Action::advance(state) {
            Some(Step::Session) => {
                let mut effects = self.release();
                effects.push(Effect::Spawn(Step::Session.args(&uuid)));
                effects
            }
            Some(Step::Press(action)) if card.actions.contains(&action) || action == Action::Refine => vec![
                Effect::Notify(format!("{}: {}", action.label(state), card.card.text)),
                Effect::Spawn(action.args(&uuid)),
            ],
            _ => Vec::new(),
        }
    }

    /// Put Clear all back and the focus where it was before it armed, or on
    /// the first card when that card has gone.
    fn cancel_clear(&mut self) -> Vec<Effect> {
        let Armed::ClearAll { before } = std::mem::take(&mut self.armed) else { return Vec::new() };
        let shown = self.visible();
        let before = before.filter(|f| shown.iter().any(|s| s.card.uuid.as_deref() == Some(f.uuid.as_str())));
        self.focus = before.or_else(|| first_task(&shown));
        vec![Effect::Focus(self.focus.clone())]
    }

    /// The card the focus moves to when this one leaves the list: the next
    /// task's, or, from the last, the one above.
    fn neighbour(&self, uuid: &str) -> Option<Focus> {
        let tasks: Vec<String> = self.visible().into_iter().filter_map(|s| s.card.uuid).collect();
        let at = tasks.iter().position(|u| u == uuid)?;
        let next = tasks.get(at + 1).or_else(|| at.checked_sub(1).and_then(|i| tasks.get(i)));
        next.map(|u| Focus::body(u))
    }
}

/// The first task card's body: where the focus goes with nowhere better.
fn first_task(shown: &[Shown]) -> Option<Focus> {
    shown.iter().find_map(|s| s.card.uuid.as_deref()).map(Focus::body)
}

/// A card as drawn: its buttons and its state, from the session's live
/// agents. "+N more" has neither.
fn shown_card(card: Card, agents: &[String]) -> Shown {
    let state = card.state(agents);
    let actions = state.map(Action::row).unwrap_or_default();
    Shown { card, actions, state }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::model::Status;
    use crate::panel::goto::{Found, Item};

    fn card(uuid: &str, status: Status) -> Card {
        Card { status, text: uuid.into(), uuid: Some(uuid.into()), id: 0, planned: status == Status::Planned, up_next: false, since: String::new(), notes: Vec::new(), report: None, branch_report: None, spec: None, plan: None, processing: false }
    }

    /// A pending card whose task has one note.
    fn noted(uuid: &str) -> Card {
        Card { notes: vec![format!("a note on {uuid}")], ..card(uuid, Status::Pending) }
    }

    /// A card being planned in the background.
    fn processing(uuid: &str) -> Card {
        Card { processing: true, ..card(uuid, Status::Processing) }
    }

    fn pending(uuids: &[&str]) -> Vec<Card> {
        uuids.iter().map(|u| card(u, Status::Pending)).collect()
    }

    fn uuids(state: &PanelState) -> Vec<String> {
        state.visible().into_iter().map(|s| s.card.uuid.unwrap_or_else(|| "more".into())).collect()
    }

    /// A panel with these cards and the keyboard, as Mod+Alt+Ctrl+T leaves it.
    fn keyboard(cards: Vec<Card>) -> PanelState {
        let mut state = PanelState::default();
        state.set_cards(&cards);
        assert!(state.take_keyboard(Vec::new()));
        state
    }

    fn key(state: &mut PanelState, key: KeyAction) -> Vec<Effect> {
        state.on_action(key).expect("the panel's key")
    }

    fn focused(uuid: &str, slot: Slot) -> Option<Focus> {
        Some(Focus { uuid: uuid.into(), slot })
    }

    #[test]
    fn the_footer_follows_the_mode() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a"]));
        assert_eq!(state.footer(), None, "no footer without the keyboard");
        assert!(state.take_keyboard(Vec::new()));
        assert_eq!(state.footer(), Some(actions::CARD_KEYS));
        key(&mut state, KeyAction::Ideas);
        assert_eq!(state.footer(), None, "the text area has every key");
        key(&mut state, KeyAction::Release);
        state.show_projects("a", folders(&["x"]), projects(&["a", "x"], &[]));
        assert_eq!(state.footer(), Some(crate::panel::projects::MOVE_KEYS));
    }

    #[test]
    fn only_the_focused_card_has_a_hint_and_an_armed_remove_blanks_it() {
        let mut state = keyboard(pending(&["a", "b"]));
        assert!(!state.card_hint("a").is_empty());
        assert_eq!(state.card_hint("b"), "");
        key(&mut state, KeyAction::NextSlot);
        assert!(state.card_hint("a").starts_with("o: Go to…"), "{}", state.card_hint("a"));
        state.on_press("a", Slot::Button(Action::Remove));
        assert_eq!(state.card_hint("a"), "", "Confirm remove says what Enter does");
    }

    /// The body's hint offers Space on every task card, notes or none, and
    /// follows the toggle.
    #[test]
    fn the_body_hint_follows_the_notes_toggle() {
        let mut state = keyboard(pending(&["a"]));
        assert!(state.card_hint("a").starts_with("Space: view notes"), "{}", state.card_hint("a"));
        state.on_press("a", Slot::Body);
        assert!(state.card_hint("a").starts_with("Space: hide notes"), "{}", state.card_hint("a"));
    }

    /// The lists a project list was built from travel with it: leaving the
    /// list, however it is left, leaves no loaded projects behind.
    #[test]
    fn the_loaded_projects_live_and_die_with_the_list() {
        let mut state = keyboard(pending(&["a", "b"]));
        state.show_projects("a", folders(&["x"]), projects(&["a", "x"], &[]));
        assert!(matches!(state.mode(), Mode::Projects { loaded, .. } if loaded.local == vec!["a", "x"]));
        key(&mut state, KeyAction::Release);
        assert!(matches!(state.mode(), Mode::Tasks));
        state.open_projects(projects(&["x"], &["y"]));
        assert!(matches!(state.mode(), Mode::Projects { loaded, .. } if loaded.remote == vec!["y"]));
        state.on_folder(0);
        assert!(matches!(state.mode(), Mode::Tasks));
    }

    /// The three screens, and the way between them.
    #[test]
    fn the_mode_follows_the_keyboard_the_tabs_and_the_lists() {
        let mut state = keyboard(pending(&["a", "b"]));
        assert!(matches!(state.mode(), Mode::Tasks));
        key(&mut state, KeyAction::Ideas);
        assert!(matches!(state.mode(), Mode::Ideas));
        key(&mut state, KeyAction::Release);
        assert!(matches!(state.mode(), Mode::Tasks), "Escape on Ideas is back to the list");
        state.show_projects("a", folders(&["x"]), projects(&["a", "x"], &[]));
        assert!(matches!(state.mode(), Mode::Projects { .. }));
        key(&mut state, KeyAction::Release);
        assert!(matches!(state.mode(), Mode::Tasks), "Escape with nothing typed closes Move's list");
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
        state.open_projects(projects(&["x"], &[]));
        assert!(matches!(state.mode(), Mode::Projects { .. }));
        key(&mut state, KeyAction::Release);
        assert!(!state.keyboard(), "Escape on the open list gives the keyboard back");
        assert!(matches!(state.mode(), Mode::Tasks));
    }

    #[test]
    fn the_moving_task_leaving_closes_its_list() {
        let mut state = keyboard(pending(&["a", "b"]));
        state.show_projects("a", folders(&["x"]), projects(&["a", "x"], &[]));
        state.set_cards(&pending(&["b"]));
        assert!(matches!(state.mode(), Mode::Tasks));
    }

    /// The state picks the key map by mode: a letter presses a button on
    /// Tasks and is typing on Ideas and on the project list.
    #[test]
    fn a_raw_key_is_mapped_by_the_mode() {
        use gtk4::gdk::Key;
        let mut state = keyboard(pending(&["a"]));
        assert!(state.on_key(Key::s, false, false).is_some_and(|e| e.iter().any(|x| matches!(x, Effect::Spawn(_)))));
        let mut state = keyboard(pending(&["a"]));
        key(&mut state, KeyAction::Ideas);
        assert_eq!(state.on_key(Key::s, false, false), None, "typing on Ideas");
        assert!(state.on_key(Key::Escape, false, false).is_some());
        let mut state = keyboard(pending(&["a"]));
        state.show_projects("a", folders(&["x"]), projects(&["a", "x"], &[]));
        assert_eq!(state.on_key(Key::s, false, false), None, "typing on the project list");
        assert_eq!(state.on_key(Key::Down, false, false), Some(vec![Effect::ShowFolder]));
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a"]));
        assert_eq!(state.on_key(Key::s, false, false), None, "no key is the panel's without the keyboard");
    }

    // ─── what shows ──────────────────────────────────────────────────────

    /// Tucked away, the panel shows the peeked card alone, its buttons on and
    /// its notes shown, with no tabs and no focus; nothing peeked shows
    /// nothing.
    #[test]
    fn tucked_away_only_the_peeked_card_shows_with_its_buttons() {
        let mut state = PanelState::default();
        state.set_cards(&[noted("a"), card("b", Status::Pending)]);
        assert!(state.hidden(), "nothing peeked, nothing on the edge");
        assert!(state.visible().is_empty());
        assert_eq!(state.set_peek(Some("b")), vec![Effect::Render]);
        assert!(!state.hidden());
        assert_eq!(uuids(&state), vec!["b"]);
        let shown = &state.visible()[0];
        assert_eq!(shown.actions, Action::row(shown.state.expect("a task's card has a state")));
        assert!(!shown.actions.is_empty());
        assert!(state.tabs().is_empty());
        assert_eq!(state.focus(), None);
        assert_eq!(state.row_card(), Some("b"));
        state.set_peek(Some("a"));
        assert!(state.shows_notes("a"));
        assert!(!state.shows_notes("b"));
    }

    /// The three focus events one herdr switch can fire draw once; a clear
    /// hides the panel, and a second clear does nothing.
    #[test]
    fn the_same_peek_again_changes_nothing() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a"]));
        state.set_peek(Some("a"));
        assert_eq!(state.set_peek(Some("a")), Vec::new());
        assert_eq!(state.set_peek(None), vec![Effect::Render]);
        assert!(state.hidden());
        assert_eq!(state.set_peek(None), Vec::new());
    }

    /// A peeked task not under All shows nothing: waiting, finished, or on
    /// another workspace. Back on the list, it shows again.
    #[test]
    fn a_peeked_task_off_all_shows_nothing() {
        let mut state = PanelState::default();
        state.set_cards(&[card("a", Status::Waiting), card("f", Status::Finished)]);
        for uuid in ["a", "f", "elsewhere"] {
            state.set_peek(Some(uuid));
            assert!(state.hidden(), "{uuid}");
            assert_eq!(state.row_card(), None, "{uuid}");
        }
        state.set_peek(Some("a"));
        state.set_cards(&pending(&["a"]));
        assert!(!state.hidden(), "Back to list puts the peek back");
    }

    /// Mod+Alt+Ctrl+T is as it was: every card, the focus on the first. A
    /// peek set meanwhile redraws nothing, and shows once the keyboard is
    /// given back.
    #[test]
    fn the_keyboard_shows_every_card_and_keeps_the_peek_for_after() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a", "b"]));
        state.set_peek(Some("b"));
        assert!(state.take_keyboard(Vec::new()));
        assert_eq!(uuids(&state), vec!["a", "b"]);
        assert_eq!(state.row_card(), Some("a"), "the focused card's row");
        assert_eq!(state.set_peek(Some("a")), Vec::new(), "nothing redraws under the keyboard");
        key(&mut state, KeyAction::Release);
        assert_eq!(uuids(&state), vec!["a"]);
        assert_eq!(state.row_card(), Some("a"));
    }

    /// The peek's buttons run as they do with the keyboard, which stays
    /// herdr's: Complete and Start working spawn at once, Edit's box will
    /// not hand the keyboard to the panel as it closes, and Remove arms
    /// first, with no focus to move.
    #[test]
    fn the_peeks_buttons_run_by_click_without_the_keyboard() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a"]));
        state.set_peek(Some("a"));
        for action in [Action::Complete, Action::Start, Action::Edit] {
            assert_eq!(state.on_press("a", Slot::Button(action)), vec![Effect::Spawn(action.args("a"))], "{action:?}");
        }
        assert!(!state.returns_to("a"), "Edit's box closing leaves herdr the keyboard");
        assert_eq!(state.on_press("a", Slot::Button(Action::Remove)), Vec::new(), "armed, no focus to move");
        assert_eq!(state.armed(), &Armed::Remove("a".into()));
        assert_eq!(state.on_press("a", Slot::Button(Action::Remove)), vec![Effect::Spawn(Action::Remove.args("a"))]);
        assert!(!state.keyboard());
    }

    /// Go to… and Move to workspace on the peek open lists the keyboard
    /// drives: the click asks for the keyboard on that card, and taking it
    /// presses the button there, after a render of the keyboard's cards.
    #[test]
    fn the_peeks_go_to_and_move_take_the_keyboard_on_its_card() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a", "b"]));
        state.set_peek(Some("b"));
        for action in [Action::GoTo, Action::Move] {
            assert_eq!(state.on_press("b", Slot::Button(action)), vec![Effect::TakeKeyboard { uuid: "b".into(), action }]);
            assert!(!state.keyboard(), "only asked for");
        }
        assert_eq!(
            state.take_keyboard_for("b", Action::GoTo, Vec::new()),
            vec![Effect::Render, Effect::ListGoTo("b".into())]
        );
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("b", Slot::Body).as_ref());

        let mut fresh = PanelState::default();
        fresh.set_cards(&pending(&["a", "b"]));
        fresh.set_peek(Some("b"));
        assert_eq!(
            fresh.take_keyboard_for("b", Action::Move, Vec::new()),
            vec![Effect::Render, Effect::ListProjects("b".into())]
        );
    }

    /// An answer that comes late finds the peek moved on, or the keyboard
    /// already taken: nothing.
    #[test]
    fn taking_the_keyboard_for_a_peek_that_left_does_nothing() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a", "b"]));
        state.set_peek(Some("b"));
        state.set_peek(Some("a"));
        assert_eq!(state.take_keyboard_for("b", Action::GoTo, Vec::new()), Vec::new());
        assert!(!state.keyboard());
        state.set_peek(Some("b"));
        assert!(state.take_keyboard(Vec::new()));
        assert_eq!(state.take_keyboard_for("b", Action::Move, Vec::new()), Vec::new());
    }

    /// The pointer leaving, or the peek moving to another task, disarms a
    /// Remove armed on the peek.
    #[test]
    fn tucking_away_or_a_new_peek_disarms_the_peeks_remove() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a", "b"]));
        state.set_peek(Some("a"));
        state.on_press("a", Slot::Button(Action::Remove));
        assert_eq!(state.on_tuck(), Vec::new());
        assert_eq!(state.armed(), &Armed::None);
        state.on_press("a", Slot::Button(Action::Remove));
        state.set_peek(Some("b"));
        assert_eq!(state.armed(), &Armed::None);
    }

    #[test]
    fn the_same_cards_again_change_nothing() {
        let mut state = keyboard(pending(&["a"]));
        assert_eq!(state.set_cards(&pending(&["a"])), Vec::new());
    }

    /// A workspace whose tasks are all waiting shows nothing on its edge, but
    /// the keyboard's panel opens on All saying so, beside the Waiting tab.
    #[test]
    fn only_waiting_tasks_hide_the_hover_but_not_the_keyboards_panel() {
        let mut state = PanelState::default();
        state.set_cards(&[card("w", Status::Waiting)]);
        assert!(state.hidden());
        assert!(state.take_keyboard(Vec::new()));
        assert!(!state.hidden());
        assert!(state.visible().is_empty());
        assert_eq!(state.empty_text(), Some("No tasks"));
        assert_eq!(state.tabs(), vec![Filter::All, Filter::Waiting]);
        assert_eq!(state.focus(), None);
    }

    #[test]
    fn no_cards_no_keyboard() {
        assert!(!PanelState::default().take_keyboard(Vec::new()));
    }

    #[test]
    fn a_tab_shows_only_while_it_has_tasks() {
        let state = keyboard(vec![card("a", Status::Active), card("p", Status::Pending)]);
        assert_eq!(state.tabs(), vec![Filter::All, Filter::Active, Filter::ToRefine]);
    }

    /// Filtered before the cap, so "+N more" is the rest of this tab.
    #[test]
    fn the_tab_filters_before_the_cap() {
        let mut cards = pending(&["p"]);
        cards.extend((0..10).map(|i| card(&format!("w{i}"), Status::Waiting)));
        let mut state = keyboard(cards);
        assert_eq!(uuids(&state), vec!["p"]);
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        let shown = uuids(&state);
        assert_eq!(shown.len(), model::CAP + 1);
        assert_eq!(shown.last().unwrap(), "more");
        assert_eq!(state.visible().last().unwrap().card.text, "+2 more");
    }

    #[test]
    fn only_a_task_card_on_the_keyboard_gets_buttons() {
        let names: Vec<String> = (0..10).map(|i| format!("t{i}")).collect();
        let state = keyboard(pending(&names.iter().map(String::as_str).collect::<Vec<_>>()));
        let shown = state.visible();
        assert!(shown[0].actions.contains(&Action::Start));
        assert_eq!(shown[0].actions.first(), Some(&Action::GoTo), "Go to… leads the row");
        assert!(shown.last().unwrap().actions.is_empty(), "\"+N more\" has none");
    }

    #[test]
    fn the_keyboard_opens_on_all_every_time() {
        let mut state = keyboard(vec![card("p", Status::Pending), card("w", Status::Waiting)]);
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        assert_eq!(state.filter(), Filter::Waiting);
        assert!(state.take_keyboard(Vec::new()), "taken again while open");
        assert_eq!(state.filter(), Filter::All);
        assert_eq!(state.focus(), focused("p", Slot::Body).as_ref());
    }

    #[test]
    fn a_hidden_tabs_key_does_nothing() {
        let mut state = keyboard(pending(&["a"]));
        assert_eq!(key(&mut state, KeyAction::Filter(Filter::Planned)), Vec::new());
        assert_eq!(state.filter(), Filter::All);
    }

    #[test]
    fn the_brackets_skip_hidden_tabs_and_stop_at_the_ends() {
        let mut state = keyboard(pending(&["a", "b"]));
        assert_eq!(key(&mut state, KeyAction::NextFilter), vec![Effect::Render]);
        assert_eq!(state.filter(), Filter::ToRefine, "past the hidden Active and Planned");
        assert_eq!(key(&mut state, KeyAction::NextFilter), vec![Effect::Render]);
        assert_eq!(state.tab(), Tab::Ideas, "after the last filter tab shown");
        assert_eq!(key(&mut state, KeyAction::NextFilter), Vec::new(), "Ideas is the last");
        key(&mut state, KeyAction::PrevFilter);
        key(&mut state, KeyAction::PrevFilter);
        assert_eq!(state.tab(), Tab::Filter(Filter::All));
        assert_eq!(key(&mut state, KeyAction::PrevFilter), Vec::new());
    }

    // ─── the Finished tab ────────────────────────────────────────────────

    /// Only finished tasks: the keyboard's panel opens on All saying it has
    /// none, beside the Finished tab, as with only waiting tasks.
    #[test]
    fn only_finished_tasks_open_on_all_beside_the_finished_tab() {
        let state = keyboard(vec![card("f", Status::Finished)]);
        assert!(!state.hidden());
        assert_eq!(state.empty_text(), Some("No tasks"));
        assert_eq!(state.tabs(), vec![Filter::All, Filter::Finished]);
        assert_eq!(state.focus(), None);
    }

    /// After Waiting, and only while it has a task.
    #[test]
    fn the_finished_tab_shows_after_waiting_while_it_has_a_task() {
        let state = keyboard(vec![card("p", Status::Pending), card("w", Status::Waiting), card("f", Status::Finished)]);
        assert_eq!(state.tabs(), vec![Filter::All, Filter::ToRefine, Filter::Waiting, Filter::Finished]);
        assert!(!keyboard(pending(&["p"])).tabs().contains(&Filter::Finished));
    }

    /// Its cards alone, each with Go to…, Back to list, Edit and Remove, and
    /// no Clear all.
    #[test]
    fn the_finished_tab_lists_its_cards_with_their_buttons_and_no_clear_all() {
        let mut state = keyboard(vec![card("p", Status::Pending), card("f1", Status::Finished), card("f2", Status::Finished)]);
        assert_eq!(uuids(&state), vec!["p"], "All leaves them out");
        assert_eq!(key(&mut state, KeyAction::Filter(Filter::Finished)), vec![Effect::Render]);
        assert_eq!(uuids(&state), vec!["f1", "f2"]);
        assert_eq!(state.visible()[0].actions, vec![Action::GoTo, Action::Back, Action::Edit, Action::Remove]);
        assert_eq!(state.focus(), focused("f1", Slot::Body).as_ref());
        assert!(!state.shows_clear_all());
        assert_eq!(key(&mut state, KeyAction::ClearAll), Vec::new());
    }

    /// Back to list reopens the task with `task status <uuid> stopped`: it
    /// leaves the tab, the focus moves on and the keyboard stays. Once the
    /// daemon's next cards have it pending, it is back on All.
    #[test]
    fn back_to_list_on_a_finished_card_puts_it_back_on_all() {
        let mut state = keyboard(vec![card("p", Status::Pending), card("f1", Status::Finished), card("f2", Status::Finished)]);
        key(&mut state, KeyAction::Filter(Filter::Finished));
        assert_eq!(
            key(&mut state, KeyAction::Run(Action::Back)),
            vec![Effect::Focus(focused("f2", Slot::Body)), Effect::Spawn(vec![
                "task".into(), "status".into(), "f1".into(), "stopped".into(),
            ])],
        );
        assert!(state.keyboard());
        state.set_cards(&[card("p", Status::Pending), card("f1", Status::Pending), card("f2", Status::Finished)]);
        assert_eq!(state.filter(), Filter::Finished);
        assert_eq!(uuids(&state), vec!["f2"]);
        key(&mut state, KeyAction::Filter(Filter::All));
        assert_eq!(uuids(&state), vec!["p", "f1"]);
    }

    /// Finishing a task while the panel is up takes it off All and onto
    /// the Finished tab, which comes up with it.
    #[test]
    fn finishing_a_task_moves_it_to_the_finished_tab() {
        let mut state = keyboard(pending(&["a", "b"]));
        assert!(!state.tabs().contains(&Filter::Finished));
        state.set_cards(&[card("b", Status::Pending), card("a", Status::Finished)]);
        assert_eq!(uuids(&state), vec!["b"]);
        assert!(state.tabs().contains(&Filter::Finished));
        key(&mut state, KeyAction::Filter(Filter::Finished));
        assert_eq!(uuids(&state), vec!["a"]);
    }

    /// [ and ] step from Waiting to Finished, then Ideas.
    #[test]
    fn the_brackets_step_from_waiting_to_finished_to_ideas() {
        let mut state = keyboard(vec![card("w", Status::Waiting), card("f", Status::Finished)]);
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        key(&mut state, KeyAction::NextFilter);
        assert_eq!(state.tab(), Tab::Filter(Filter::Finished));
        key(&mut state, KeyAction::NextFilter);
        assert_eq!(state.tab(), Tab::Ideas);
        key(&mut state, KeyAction::PrevFilter);
        assert_eq!(state.tab(), Tab::Filter(Filter::Finished));
    }

    #[test]
    fn the_tab_falls_back_to_all_when_it_empties() {
        let mut state = keyboard(vec![card("a", Status::Active), card("p", Status::Pending)]);
        key(&mut state, KeyAction::Filter(Filter::Active));
        state.set_cards(&pending(&["a", "p"]));
        assert_eq!(state.filter(), Filter::All);
        assert_eq!(state.tabs(), vec![Filter::All, Filter::ToRefine]);
    }

    #[test]
    fn the_last_task_going_gives_the_keyboard_back() {
        let mut state = keyboard(pending(&["a"]));
        assert_eq!(state.set_cards(&[]), vec![Effect::Render, Effect::Release]);
        assert!(!state.keyboard());
        assert!(state.hidden());
    }

    /// Escape: All for the next time, nothing expanded or focused, and the
    /// peek back on the right edge.
    #[test]
    fn escape_gives_the_keyboard_back_on_all_folded_up() {
        let mut cards = pending(&["p"]);
        cards.extend((0..10).map(|i| card(&format!("w{i}"), Status::Waiting)));
        let mut state = keyboard(cards);
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        state.on_more();
        state.set_peek(Some("p"));
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render, Effect::Release]);
        assert!(!state.keyboard());
        assert_eq!(state.filter(), Filter::All);
        assert_eq!(state.focus(), None);
        assert_eq!(uuids(&state), vec!["p"]);
        assert_eq!(state.on_action(KeyAction::Release), None, "already given back, not the panel's key");
    }

    // ─── the focus ───────────────────────────────────────────────────────

    #[test]
    fn the_keyboard_lands_on_the_first_card() {
        let state = keyboard(pending(&["a", "b"]));
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    #[test]
    fn up_and_down_move_between_bodies_and_stop_at_the_ends() {
        let mut state = keyboard(pending(&["a", "b"]));
        assert_eq!(key(&mut state, KeyAction::NextCard), vec![Effect::Focus(focused("b", Slot::Body))]);
        assert_eq!(key(&mut state, KeyAction::NextCard), vec![Effect::Focus(focused("b", Slot::Body))]);
        key(&mut state, KeyAction::PrevCard);
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    #[test]
    fn down_onto_more_shows_the_rest_and_lands_on_the_first_it_hid() {
        let names: Vec<String> = (0..10).map(|i| format!("t{i}")).collect();
        let mut state = keyboard(pending(&names.iter().map(String::as_str).collect::<Vec<_>>()));
        for _ in 0..model::CAP - 1 {
            key(&mut state, KeyAction::NextCard);
        }
        assert_eq!(state.focus(), focused("t7", Slot::Body).as_ref());
        assert_eq!(key(&mut state, KeyAction::NextCard), vec![Effect::Render]);
        assert_eq!(uuids(&state).len(), 10, "no \"+N more\" once expanded");
        assert_eq!(state.focus(), focused("t8", Slot::Body).as_ref());
        key(&mut state, KeyAction::NextCard);
        assert_eq!(state.focus(), focused("t9", Slot::Body).as_ref());
    }

    #[test]
    fn left_and_right_walk_the_card_and_stop_at_the_ends() {
        let mut state = keyboard(pending(&["a"]));
        assert_eq!(key(&mut state, KeyAction::PrevSlot), vec![Effect::Focus(focused("a", Slot::Body))]);
        key(&mut state, KeyAction::NextSlot);
        let first = state.visible()[0].actions[0];
        assert_eq!(state.focus(), focused("a", Slot::Button(first)).as_ref());
        for _ in 0..20 {
            key(&mut state, KeyAction::NextSlot);
        }
        assert_eq!(state.focus(), focused("a", Slot::Button(Action::Remove)).as_ref());
    }

    #[test]
    fn a_refresh_keeps_the_focus_on_the_same_card_and_button() {
        let mut state = keyboard(pending(&["a", "b"]));
        state.on_focus(focused("b", Slot::Button(Action::Edit)));
        state.set_cards(&pending(&["new", "a", "b"]));
        assert_eq!(state.focus(), focused("b", Slot::Button(Action::Edit)).as_ref());
    }

    /// Stop on a task that just stopped has gone: the body, not another card.
    #[test]
    fn a_refresh_that_drops_the_button_lands_on_the_body() {
        let mut state = keyboard(vec![card("a", Status::Active)]);
        state.on_focus(focused("a", Slot::Button(Action::Stop)));
        state.set_cards(&pending(&["a"]));
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    #[test]
    fn a_refresh_that_drops_the_card_lands_on_the_first() {
        let mut state = keyboard(pending(&["a", "b"]));
        state.on_focus(focused("b", Slot::Button(Action::Edit)));
        state.set_cards(&pending(&["a"]));
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    #[test]
    fn a_letter_presses_only_a_button_the_card_has() {
        let mut state = keyboard(pending(&["a"]));
        assert_eq!(key(&mut state, KeyAction::Run(Action::Stop)), Vec::new(), "not active, no Stop");
        assert_eq!(
            key(&mut state, KeyAction::Run(Action::Edit)),
            vec![Effect::Render, Effect::Release, Effect::Spawn(Action::Edit.args("a"))],
        );
    }

    // ─── back from Edit's task box ───────────────────────────────────────

    /// An active card, which is off To refine, and two to refine: Edit on
    /// the second of those, pressed on the To refine tab.
    fn edited_on_to_refine() -> PanelState {
        let mut state = keyboard(vec![card("x", Status::Active), card("b", Status::Pending), card("c", Status::Pending)]);
        key(&mut state, KeyAction::Filter(Filter::ToRefine));
        assert_eq!(uuids(&state), vec!["b", "c"]);
        assert_eq!(
            state.on_press("c", Slot::Button(Action::Edit)),
            vec![Effect::Render, Effect::Release, Effect::Spawn(Action::Edit.args("c"))],
        );
        state
    }

    /// Edit gives the keyboard back for the box, and the box on that task
    /// closing takes it again: on the tab Edit was pressed on, the focus on
    /// the edited card's Edit. Once only.
    #[test]
    fn the_box_edit_opened_closing_takes_the_keyboard_back_where_it_was() {
        let mut state = edited_on_to_refine();
        assert!(!state.keyboard());
        assert!(state.returns_to("c"));
        assert!(!state.returns_to("b"), "another task's box");
        assert_eq!(state.take_keyboard_back("c", Vec::new()), vec![Effect::Render]);
        assert!(state.keyboard());
        assert_eq!(state.tab(), Tab::Filter(Filter::ToRefine));
        assert_eq!(state.focus(), focused("c", Slot::Button(Action::Edit)).as_ref());
        assert!(!state.returns_to("c"), "the return is spent");
        key(&mut state, KeyAction::Release);
        assert_eq!(state.take_keyboard_back("c", Vec::new()), Vec::new(), "a second close of that task's box");
        assert!(!state.keyboard());
    }

    /// A box Edit did not open leaves the keyboard alone: one on another
    /// task, and one on a panel whose Edit was never pressed.
    #[test]
    fn a_box_edit_did_not_open_leaves_the_keyboard_alone() {
        let mut state = edited_on_to_refine();
        assert_eq!(state.take_keyboard_back("b", Vec::new()), Vec::new());
        assert!(!state.keyboard());
        assert!(state.returns_to("c"), "another task's box spends nothing");

        let mut untouched = PanelState::default();
        untouched.set_cards(&pending(&["a"]));
        assert!(!untouched.returns_to("a"));
        assert_eq!(untouched.take_keyboard_back("a", Vec::new()), Vec::new());
        assert!(!untouched.keyboard());
    }

    /// Taking the keyboard, by Mod+Alt+Ctrl+T or Mod+Alt+W, or giving it
    /// back, while the box is open drops the return.
    #[test]
    fn taking_or_giving_back_the_keyboard_meanwhile_drops_the_return() {
        let mut state = edited_on_to_refine();
        assert!(state.take_keyboard(Vec::new()));
        assert!(!state.returns_to("c"));
        key(&mut state, KeyAction::Release);
        assert_eq!(state.take_keyboard_back("c", Vec::new()), Vec::new());
        assert!(!state.keyboard());

        let mut state = edited_on_to_refine();
        state.open_projects(projects(&["x"], &[]));
        key(&mut state, KeyAction::Release);
        assert_eq!(state.take_keyboard_back("c", Vec::new()), Vec::new());
        assert!(!state.keyboard());
    }

    /// The edited card gone from the tab: the tab's first card. The tab
    /// gone too: All's first card.
    #[test]
    fn back_from_edit_falls_back_to_the_tabs_first_card() {
        let mut state = edited_on_to_refine();
        state.set_cards(&[card("x", Status::Active), card("b", Status::Pending)]);
        assert_eq!(state.take_keyboard_back("c", Vec::new()), vec![Effect::Render]);
        assert_eq!(state.tab(), Tab::Filter(Filter::ToRefine));
        assert_eq!(state.focus(), focused("b", Slot::Body).as_ref());

        let mut state = edited_on_to_refine();
        state.set_cards(&[card("x", Status::Active)]);
        assert_eq!(state.take_keyboard_back("c", Vec::new()), vec![Effect::Render]);
        assert_eq!(state.tab(), Tab::Filter(Filter::All));
        assert_eq!(state.focus(), focused("x", Slot::Body).as_ref());
    }

    /// The edited card past "+N more" comes back with the list still
    /// opened, so the focus can land on it.
    #[test]
    fn back_from_edit_keeps_the_list_opened_past_more() {
        let names: Vec<String> = (0..model::CAP + 2).map(|i| format!("t{i}")).collect();
        let last = names.last().unwrap().clone();
        let mut state = keyboard(pending(&names.iter().map(String::as_str).collect::<Vec<_>>()));
        state.on_more();
        state.on_press(&last, Slot::Button(Action::Edit));
        assert_eq!(state.take_keyboard_back(&last, Vec::new()), vec![Effect::Render]);
        assert_eq!(state.focus(), focused(&last, Slot::Button(Action::Edit)).as_ref());
    }

    /// With no card left there is nothing to take the keyboard for.
    #[test]
    fn back_from_edit_takes_nothing_with_no_cards() {
        let mut state = edited_on_to_refine();
        state.set_cards(&[]);
        assert_eq!(state.take_keyboard_back("c", Vec::new()), Vec::new());
        assert!(!state.keyboard());
    }

    /// A box that never opened, or a workspace switch, forgets the return:
    /// a later box on that task leaves the keyboard alone.
    #[test]
    fn a_forgotten_return_takes_nothing_back() {
        let mut state = edited_on_to_refine();
        state.forget_return();
        assert!(!state.returns_to("c"));
        assert_eq!(state.take_keyboard_back("c", Vec::new()), Vec::new());
        assert!(!state.keyboard());
    }

    #[test]
    fn enter_and_space_are_gtks_while_nothing_is_armed() {
        let mut state = keyboard(pending(&["a"]));
        assert_eq!(state.on_action(KeyAction::Enter), None);
        assert_eq!(state.on_action(KeyAction::Ignore), None);
    }

    // ─── presses ─────────────────────────────────────────────────────────

    /// A press on a card's body, Enter or a click, shows its task's notes
    /// and puts the focus on it; a second hides them, keeping the keyboard
    /// and the focus.
    #[test]
    fn a_press_on_the_body_toggles_its_notes() {
        let mut state = keyboard(vec![noted("a"), noted("b")]);
        assert_eq!(
            state.on_press("a", Slot::Body),
            vec![Effect::Focus(focused("a", Slot::Body)), Effect::Notes],
        );
        assert!(state.shows_notes("a"));
        assert!(!state.shows_notes("b"), "only the card pressed");
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
        assert_eq!(state.on_press("a", Slot::Body), vec![Effect::Notes]);
        assert!(!state.shows_notes("a"));
    }

    /// One card shows its notes at a time: opening another's closes the
    /// first, the focus going with them, and closing that one leaves both
    /// closed.
    #[test]
    fn opening_a_cards_notes_closes_the_others() {
        let mut state = keyboard(vec![noted("a"), noted("b")]);
        state.on_press("a", Slot::Body);
        assert_eq!(
            state.on_press("b", Slot::Body),
            vec![Effect::Focus(focused("b", Slot::Body)), Effect::Notes]
        );
        assert!(state.shows_notes("b"));
        assert!(!state.shows_notes("a"), "closed by b's opening");
        state.on_press("b", Slot::Body);
        assert!(!state.shows_notes("a"));
        assert!(!state.shows_notes("b"));
    }

    /// A card with no notes still opens, on the line of its id and uuid
    /// alone, and a second press closes it.
    #[test]
    fn a_card_with_no_notes_opens_on_its_id_line() {
        let mut state = keyboard(pending(&["a"]));
        assert_eq!(
            state.on_press("a", Slot::Body),
            vec![Effect::Focus(focused("a", Slot::Body)), Effect::Notes],
        );
        assert!(state.shows_notes("a"));
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
        assert_eq!(state.on_press("a", Slot::Body), vec![Effect::Notes]);
        assert!(!state.shows_notes("a"));
    }

    /// A click on another card's body opens its notes and brings the focus,
    /// and with it the action row, the hint and the scroll, to that card.
    /// Closing them again leaves the focus where it is.
    #[test]
    fn opening_another_cards_notes_moves_the_focus_to_it() {
        let mut state = keyboard(vec![noted("a"), noted("b")]);
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
        assert_eq!(
            state.on_press("b", Slot::Body),
            vec![Effect::Focus(focused("b", Slot::Body)), Effect::Notes],
        );
        assert!(state.shows_notes("b"));
        assert_eq!(state.focus(), focused("b", Slot::Body).as_ref());
        assert!(state.card_hint("b").starts_with("Space: hide notes"), "{}", state.card_hint("b"));
        assert_eq!(state.on_press("b", Slot::Body), vec![Effect::Notes]);
        assert!(!state.shows_notes("b"));
        assert_eq!(state.focus(), focused("b", Slot::Body).as_ref(), "closing does not move it");
    }

    /// Opening a card's notes from one of its own buttons puts the focus on
    /// its body, as Up and Down would, and the move disarms its Remove.
    #[test]
    fn opening_notes_from_an_armed_remove_moves_to_the_body_and_disarms() {
        let mut state = keyboard(vec![noted("a"), noted("b")]);
        state.on_press("b", Slot::Button(Action::Remove));
        assert_eq!(state.armed(), &Armed::Remove("b".into()));
        assert_eq!(
            state.on_press("b", Slot::Body),
            vec![Effect::Focus(focused("b", Slot::Body)), Effect::Notes],
        );
        assert_eq!(state.focus(), focused("b", Slot::Body).as_ref());
        assert_eq!(state.armed(), &Armed::None);
    }

    /// The peeked card always shows its notes: a click on its body neither
    /// hides them nor takes the keyboard.
    #[test]
    fn a_click_on_the_peeks_body_changes_nothing() {
        let mut state = PanelState::default();
        state.set_cards(&[noted("a")]);
        state.set_peek(Some("a"));
        assert_eq!(state.on_press("a", Slot::Body), Vec::new());
        assert!(state.shows_notes("a"));
        assert!(!state.keyboard());
    }

    /// Shown notes are the panel's, not the widgets', so the daemon's tick
    /// keeps them: unchanged cards draw nothing, and changed ones re-render
    /// with the notes still shown.
    #[test]
    fn a_tick_keeps_the_notes_shown() {
        let mut state = keyboard(vec![noted("a"), noted("b")]);
        state.on_press("a", Slot::Body);
        assert_eq!(state.set_cards(&[noted("a"), noted("b")]), Vec::new());
        assert!(state.shows_notes("a"));
        assert_eq!(state.set_cards(&[noted("a"), noted("b"), noted("c")]), vec![Effect::Render]);
        assert!(state.shows_notes("a"));
    }

    /// A card that loses its notes stays open, on its id line. One that
    /// leaves the list stops being shown: when it comes back it does not
    /// reopen by itself.
    #[test]
    fn a_card_that_leaves_the_list_does_not_reopen() {
        let mut state = keyboard(vec![noted("a"), noted("b")]);
        state.on_press("a", Slot::Body);
        state.set_cards(&[card("a", Status::Pending), noted("b")]);
        assert!(state.shows_notes("a"), "still open, on its id line");
        state.on_press("b", Slot::Body);
        state.set_cards(&[noted("a")]);
        state.set_cards(&[noted("a"), noted("b")]);
        assert!(!state.shows_notes("b"));
    }

    /// Giving the keyboard back hides the notes it showed, and the next time the keyboard is taken they start hidden.
    #[test]
    fn giving_the_keyboard_back_hides_the_notes() {
        let mut state = keyboard(vec![noted("a")]);
        state.on_press("a", Slot::Body);
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render, Effect::Release]);
        assert!(!state.shows_notes("a"));
        assert!(state.take_keyboard(Vec::new()));
        assert!(!state.shows_notes("a"));
    }

    #[test]
    fn up_next_keeps_the_keyboard_and_the_focus() {
        let mut state = keyboard(pending(&["a"]));
        state.on_focus(focused("a", Slot::Button(Action::UpNext)));
        assert_eq!(state.on_press("a", Slot::Button(Action::UpNext)), vec![Effect::Spawn(Action::UpNext.args("a"))]);
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("a", Slot::Button(Action::UpNext)).as_ref());
    }

    #[test]
    fn ctrl_enter_refines_or_starts_keeping_the_keyboard_and_the_focus() {
        let mut state = keyboard(vec![card("p", Status::Pending), card("q", Status::Planned)]);
        assert_eq!(
            key(&mut state, KeyAction::Advance),
            vec![Effect::Notify("Refine: p".into()), Effect::Spawn(Action::Refine.args("p"))],
        );
        key(&mut state, KeyAction::NextCard);
        assert_eq!(
            key(&mut state, KeyAction::Advance),
            vec![Effect::Notify("Start working: q".into()), Effect::Spawn(Action::Start.args("q"))],
        );
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("q", Slot::Body).as_ref());
    }

    #[test]
    fn ctrl_enter_does_nothing_on_a_planned_task_being_worked() {
        let mut planned_active = card("a", Status::Active);
        planned_active.planned = true;
        let mut state = keyboard(vec![planned_active]);
        assert_eq!(key(&mut state, KeyAction::Advance), Vec::new());
    }

    /// An active card with a live Claude on it, planned or not, with the
    /// keyboard and the focus on its body.
    fn worked_with_claude(planned: bool) -> PanelState {
        let mut active = card("a", Status::Active);
        active.planned = planned;
        let mut state = PanelState::default();
        state.set_cards(&[active]);
        assert!(state.take_keyboard(vec![crate::names::work_agent("a")]));
        state
    }

    /// Ctrl+Enter on a worked task with a Claude goes to its session: the
    /// keyboard back, then `task session <uuid>`.
    #[test]
    fn ctrl_enter_goes_to_the_session_giving_the_keyboard_back() {
        for planned in [false, true] {
            let mut state = worked_with_claude(planned);
            assert_eq!(state.card_hint("a"), "Space: view notes · Ctrl+Enter: Go to session", "planned={planned}");
            let effects = key(&mut state, KeyAction::Advance);
            assert_eq!(
                effects,
                vec![Effect::Render, Effect::Release, Effect::Spawn(vec!["task".into(), "session".into(), "a".into()])],
                "planned={planned}"
            );
            assert!(!state.keyboard(), "planned={planned}");
        }
    }

    /// With no Claude on it, an unplanned worked task still refines and
    /// keeps the keyboard, as before.
    #[test]
    fn ctrl_enter_still_refines_a_worked_task_with_no_claude() {
        let mut state = keyboard(vec![card("a", Status::Active)]);
        assert_eq!(state.card_hint("a"), "Space: view notes · Ctrl+Enter: Refine");
        assert_eq!(
            key(&mut state, KeyAction::Advance),
            vec![Effect::Notify("Refine: a".into()), Effect::Spawn(Action::Refine.args("a"))],
        );
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    // ─── the Go to list ──────────────────────────────────────────────────

    /// The panel with the keyboard on card `a`, active and planned, with a
    /// live refine Claude; and card `b`.
    fn going_from_a() -> PanelState {
        let mut a = card("a", Status::Active);
        a.planned = true;
        let mut state = PanelState::default();
        state.set_cards(&[a, card("b", Status::Pending)]);
        assert!(state.take_keyboard(vec![crate::names::refine_agent("a")]));
        state
    }

    /// `going_from_a` with `a`'s Go to list up, nothing found on the machine.
    fn listing_a() -> PanelState {
        let mut state = going_from_a();
        assert_eq!(key(&mut state, KeyAction::Run(Action::GoTo)), vec![Effect::ListGoTo("a".into())]);
        assert_eq!(state.show_goto("a", Found::default(), &|_| None), vec![Effect::Render]);
        state
    }

    /// o asks the surface what is on the machine, keeping the keyboard and
    /// the focus; the answer shows the task's Go to list in place of the
    /// cards: its rows under a line naming it, the first highlighted, no
    /// tabs, its own footer, and the card's focus kept for Escape.
    #[test]
    fn o_shows_the_go_to_list_in_place_of_the_cards() {
        let state = listing_a();
        let list = state.goto().unwrap();
        assert_eq!(list.rows(), [Item::Start, Item::Report, Item::RefineSession, Item::ReadAloud], "its live refine takes Refine's and Grill me's place");
        assert_eq!(list.title(), "Go to…: a");
        assert_eq!(list.row_label(Item::Start), format!("{}  Back to worktree", Item::Start.icon()));
        assert_eq!(state.row_at(), Some(0));
        assert!(state.keyboard());
        assert!(state.visible().is_empty(), "no task cards");
        assert!(state.tabs().is_empty(), "no tabs");
        assert_eq!(state.footer(), Some(crate::panel::goto::GOTO_KEYS));
        assert_eq!(state.card_hint("a"), "");
        assert!(!state.hidden());
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref(), "kept for Escape");
    }

    /// What the surface found shows as rows.
    #[test]
    fn what_was_found_adds_its_rows() {
        let mut state = going_from_a();
        key(&mut state, KeyAction::Run(Action::GoTo));
        state.show_goto("a", Found { worktree: true, editor: true, speaking: true }, &|_| None);
        let list = state.goto().unwrap();
        assert!(list.rows().contains(&Item::Worktree) && list.rows().contains(&Item::Editor));
        assert_eq!(list.row_label(Item::ReadAloud), format!("{}  Stop reading aloud", Item::ReadAloud.icon()));
    }

    /// A card's linked report reaches its Go to row's age, through the
    /// file's date when the note's cannot be read.
    #[test]
    fn a_linked_reports_date_reaches_its_row() {
        let mut a = card("a", Status::Active);
        a.planned = true;
        a.report = Some(crate::task::Link { path: "/r/a.html".into(), entry: "someday".into() });
        let mut state = PanelState::default();
        state.set_cards(&[a, card("b", Status::Pending)]);
        assert!(state.take_keyboard(vec![crate::names::refine_agent("a")]));
        assert_eq!(key(&mut state, KeyAction::Run(Action::GoTo)), vec![Effect::ListGoTo("a".into())]);
        let now = crate::task::stamp_secs("20261008T000000Z").unwrap();
        state.show_goto("a", Found::default(), &|path| (path == "/r/a.html").then_some(now - 120));
        let list = state.goto().unwrap();
        assert!(list.rows().contains(&Item::OpenReport));
        assert_eq!(list.row_age(Item::OpenReport, now).as_deref(), Some("2m"));
    }

    /// Up and Down walk the rows and stop at the ends; Enter gives the
    /// keyboard back and runs the highlighted row's command.
    #[test]
    fn up_down_and_enter_run_the_picked_row_giving_the_keyboard_back() {
        let mut state = listing_a();
        assert_eq!(key(&mut state, KeyAction::NextCard), vec![Effect::ShowFolder]);
        assert_eq!(state.row_at(), Some(1));
        key(&mut state, KeyAction::PrevCard);
        key(&mut state, KeyAction::PrevCard);
        assert_eq!(state.row_at(), Some(0), "stops at the first");
        assert_eq!(
            key(&mut state, KeyAction::Enter),
            vec![Effect::Render, Effect::Release, Effect::Spawn(Item::Start.args("a"))],
        );
        assert!(!state.keyboard());
        assert_eq!(state.goto(), None);
    }

    #[test]
    fn a_click_on_a_row_runs_it() {
        let mut state = listing_a();
        assert_eq!(
            state.on_goto_row(2),
            vec![Effect::Render, Effect::Release, Effect::Spawn(vec!["task".into(), "session".into(), "a".into(), "--refine".into()])],
        );
        assert_eq!(state.on_goto_row(0), Vec::new(), "once the list has gone");
    }

    /// Read aloud plays in the background, as Speak's button did: back to
    /// the cards with the keyboard and the focus kept.
    #[test]
    fn read_aloud_goes_back_to_the_cards_keeping_the_keyboard() {
        let mut state = listing_a();
        assert_eq!(state.on_goto_row(3), vec![Effect::Render, Effect::Spawn(Item::ReadAloud.args("a"))]);
        assert_eq!(state.goto(), None);
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    /// Escape goes back to the cards on the same card and slot, keeping
    /// the keyboard; a second gives it back.
    #[test]
    fn escape_on_the_go_to_list_goes_back_to_the_same_button() {
        let mut state = going_from_a();
        key(&mut state, KeyAction::NextSlot);
        assert_eq!(state.focus(), focused("a", Slot::Button(Action::GoTo)).as_ref());
        assert_eq!(state.on_press("a", Slot::Button(Action::GoTo)), vec![Effect::ListGoTo("a".into())]);
        state.show_goto("a", Found::default(), &|_| None);
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render]);
        assert_eq!(state.goto(), None);
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("a", Slot::Button(Action::GoTo)).as_ref());
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render, Effect::Release]);
    }

    /// No text field, so every other key does nothing: no letter presses a
    /// card's button, no tab key leaves, and a click or a GTK focus move
    /// elsewhere is ignored.
    #[test]
    fn the_go_to_list_leaves_every_other_key_alone() {
        let mut state = listing_a();
        for other in [
            KeyAction::Run(Action::Start),
            KeyAction::Filter(Filter::Active),
            KeyAction::Ideas,
            KeyAction::NextFilter,
            KeyAction::NextSlot,
            KeyAction::Advance,
            KeyAction::Delete,
            KeyAction::ClearAll,
            KeyAction::Ignore,
        ] {
            assert_eq!(key(&mut state, other), Vec::new(), "{other:?}");
            assert!(state.goto().is_some(), "{other:?}");
        }
        assert_eq!(state.on_tab(Tab::Filter(Filter::Active)), Vec::new());
        assert_eq!(state.on_press("b", Slot::Body), Vec::new());
        state.on_focus(None);
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
        assert_eq!(state.show_goto("b", Found::default(), &|_| None), Vec::new(), "one list at a time");
    }

    /// The raw keys map as on the project list: the arrows, Enter and
    /// Escape are the list's, and a letter is nothing.
    #[test]
    fn a_raw_key_on_the_go_to_list_maps_as_on_the_project_list() {
        use gtk4::gdk::Key;
        let mut state = listing_a();
        assert_eq!(state.on_key(Key::Down, false, false), Some(vec![Effect::ShowFolder]));
        assert_eq!(state.on_key(Key::s, false, false), Some(Vec::new()));
        assert_eq!(state.on_key(Key::Escape, false, false), Some(vec![Effect::Render]));
    }

    /// A refresh keeps the list and its highlight while its task is there,
    /// and closes it, keeping the keyboard, once the task has gone.
    #[test]
    fn a_refresh_keeps_the_go_to_list_until_its_task_goes() {
        let mut state = listing_a();
        key(&mut state, KeyAction::NextCard);
        let mut a = card("a", Status::Active);
        a.planned = true;
        assert_eq!(state.set_cards(&[a, card("b", Status::Pending), card("c", Status::Pending)]), vec![Effect::Render]);
        assert_eq!(state.row_at(), Some(1));
        state.set_cards(&[card("b", Status::Pending)]);
        assert_eq!(state.goto(), None);
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("b", Slot::Body).as_ref());
    }

    /// The surface's answer for a task that has left the cards, or with the
    /// keyboard gone, shows nothing.
    #[test]
    fn a_late_answer_shows_nothing() {
        let mut state = going_from_a();
        assert_eq!(state.show_goto("gone", Found::default(), &|_| None), Vec::new());
        let mut released = going_from_a();
        key(&mut released, KeyAction::Release);
        assert_eq!(released.show_goto("a", Found::default(), &|_| None), Vec::new());
    }

    // ─── Ctrl+Delete ─────────────────────────────────────────────────────

    /// One press: Remove's own command, no Confirm remove, the focus on to
    /// the next card and the list kept up.
    #[test]
    fn ctrl_delete_deletes_the_focused_task_in_one_press() {
        let mut state = keyboard(pending(&["a", "b"]));
        assert_eq!(
            key(&mut state, KeyAction::Delete),
            vec![Effect::Focus(focused("b", Slot::Body)), Effect::Spawn(Action::Remove.args("a"))],
        );
        assert!(state.keyboard(), "the list stays up");
        assert_eq!(state.armed(), &Armed::None, "no Confirm remove left behind");
        assert_eq!(state.focus(), focused("b", Slot::Body).as_ref());
    }

    /// It acts on the focused task, not the focused button: the same from
    /// any of the card's buttons.
    #[test]
    fn ctrl_delete_works_from_any_button_on_the_card() {
        for slot in [Slot::Button(Action::Edit), Slot::Button(Action::Start), Slot::Button(Action::Remove)] {
            let mut state = keyboard(pending(&["a", "b"]));
            state.on_focus(focused("a", slot));
            assert_eq!(
                key(&mut state, KeyAction::Delete),
                vec![Effect::Focus(focused("b", Slot::Body)), Effect::Spawn(Action::Remove.args("a"))],
                "{slot:?}",
            );
        }
    }

    #[test]
    fn ctrl_delete_on_an_armed_remove_deletes_without_asking_again() {
        let mut state = keyboard(pending(&["a", "b"]));
        key(&mut state, KeyAction::Run(Action::Remove));
        assert_eq!(
            key(&mut state, KeyAction::Delete),
            vec![Effect::Focus(focused("b", Slot::Body)), Effect::Spawn(Action::Remove.args("a"))],
        );
        assert_eq!(state.armed(), &Armed::None);
    }

    #[test]
    fn ctrl_delete_on_the_last_card_focuses_the_one_above() {
        let mut state = keyboard(pending(&["a", "b"]));
        key(&mut state, KeyAction::NextCard);
        assert_eq!(
            key(&mut state, KeyAction::Delete),
            vec![Effect::Focus(focused("a", Slot::Body)), Effect::Spawn(Action::Remove.args("b"))],
        );
    }

    /// No neighbour to move to, so nothing moves the focus off it to disarm
    /// it: it is disarmed all the same.
    #[test]
    fn ctrl_delete_on_the_only_card_deletes_it_and_disarms() {
        let mut state = keyboard(pending(&["a"]));
        assert_eq!(key(&mut state, KeyAction::Delete), vec![Effect::Spawn(Action::Remove.args("a"))]);
        assert_eq!(state.armed(), &Armed::None);
        assert!(state.keyboard());
    }

    /// No card to act on — All, with every task waiting — and nothing to
    /// delete. ("+N more" is never focused and has no Remove either.)
    #[test]
    fn ctrl_delete_with_no_card_does_nothing() {
        let mut state = keyboard(vec![card("w", Status::Waiting)]);
        assert_eq!(key(&mut state, KeyAction::Delete), Vec::new());
    }

    // ─── processing ──────────────────────────────────────────────────────

    /// A card being planned in the background has no buttons, its hint says
    /// so, and the keys that act on a task do nothing to it: not Ctrl+Enter,
    /// not Ctrl+Delete, not a letter or Delete. The list stays up and the
    /// focus stays on its body; the next card is untouched.
    #[test]
    fn a_processing_card_has_no_buttons_and_the_keys_leave_it_alone() {
        let mut state = keyboard(vec![processing("a"), card("b", Status::Pending)]);
        assert_eq!(state.visible()[0].actions, Vec::<Action>::new());
        assert_eq!(state.card_hint("a"), Action::PROCESSING_HINT);
        assert_eq!(key(&mut state, KeyAction::Advance), Vec::new(), "Ctrl+Enter");
        assert_eq!(key(&mut state, KeyAction::Delete), Vec::new(), "Ctrl+Delete");
        assert_eq!(key(&mut state, KeyAction::Run(Action::Remove)), Vec::new(), "Delete");
        assert_eq!(key(&mut state, KeyAction::Run(Action::Refine)), Vec::new(), "r");
        assert_eq!(
            key(&mut state, KeyAction::NextSlot),
            vec![Effect::Focus(focused("a", Slot::Body))],
            "the only slot is the body: Tab stays on it",
        );
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
        key(&mut state, KeyAction::NextCard);
        assert_eq!(
            key(&mut state, KeyAction::Advance),
            vec![Effect::Notify("Refine: b".into()), Effect::Spawn(Action::Refine.args("b"))],
        );
    }

    // ─── arming ──────────────────────────────────────────────────────────

    #[test]
    fn the_first_remove_arms_and_the_second_deletes() {
        let mut state = keyboard(pending(&["a", "b"]));
        assert_eq!(
            key(&mut state, KeyAction::Run(Action::Remove)),
            vec![Effect::Focus(focused("a", Slot::Button(Action::Remove)))],
        );
        assert_eq!(state.armed(), &Armed::Remove("a".into()));
        let effects = key(&mut state, KeyAction::Run(Action::Remove));
        assert_eq!(effects, vec![Effect::Focus(focused("b", Slot::Body)), Effect::Spawn(Action::Remove.args("a"))]);
        assert_eq!(state.armed(), &Armed::None);
    }

    #[test]
    fn leaving_the_list_from_the_last_card_focuses_the_one_above() {
        let mut state = keyboard(pending(&["a", "b"]));
        key(&mut state, KeyAction::NextCard);
        assert_eq!(
            state.on_press("b", Slot::Button(Action::Wait)),
            vec![Effect::Focus(focused("a", Slot::Body)), Effect::Spawn(Action::Wait.args("b"))],
        );
        assert!(state.keyboard());
    }

    #[test]
    fn moving_off_an_armed_remove_disarms_it() {
        let mut state = keyboard(pending(&["a", "b"]));
        key(&mut state, KeyAction::Run(Action::Remove));
        state.on_focus(focused("a", Slot::Button(Action::Remove)));
        assert_eq!(state.armed(), &Armed::Remove("a".into()), "its own focus coming back");
        key(&mut state, KeyAction::NextCard);
        assert_eq!(state.armed(), &Armed::None);
    }

    #[test]
    fn a_refresh_disarms_remove() {
        let mut state = keyboard(pending(&["a", "b"]));
        key(&mut state, KeyAction::Run(Action::Remove));
        state.set_cards(&pending(&["a", "b", "c"]));
        assert_eq!(state.armed(), &Armed::None);
        assert_eq!(state.focus(), focused("a", Slot::Button(Action::Remove)).as_ref());
    }

    fn waiting_tab() -> PanelState {
        let mut state = keyboard(vec![card("p", Status::Pending), card("w1", Status::Waiting), card("w2", Status::Waiting)]);
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        state
    }

    #[test]
    fn clear_all_is_only_on_the_waiting_tab() {
        let mut state = keyboard(vec![card("p", Status::Pending), card("w", Status::Waiting)]);
        assert!(!state.shows_clear_all());
        assert_eq!(key(&mut state, KeyAction::ClearAll), Vec::new());
        assert_eq!(state.armed(), &Armed::None);
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        assert!(state.shows_clear_all());
    }

    #[test]
    fn the_first_clear_all_arms_it_and_takes_the_focus_off_the_cards() {
        let mut state = waiting_tab();
        key(&mut state, KeyAction::Run(Action::Remove));
        assert_eq!(key(&mut state, KeyAction::ClearAll), vec![Effect::Focus(None)]);
        assert_eq!(
            state.armed(),
            &Armed::ClearAll { before: focused("w1", Slot::Button(Action::Remove)) },
            "and Remove is not armed beside it",
        );
        assert_eq!(state.focus(), None);
        state.on_focus(None);
        assert!(matches!(state.armed(), Armed::ClearAll { .. }), "its own focus move coming back");
    }

    #[test]
    fn enter_confirms_clear_all_deleting_every_waiting_task_onto_all() {
        let mut state = keyboard({
            let mut cards = pending(&["p"]);
            cards.extend((0..10).map(|i| card(&format!("w{i}"), Status::Waiting)));
            cards
        });
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        key(&mut state, KeyAction::ClearAll);
        let every: Vec<String> = (0..10).map(|i| format!("w{i}")).collect();
        assert_eq!(key(&mut state, KeyAction::Enter), vec![Effect::Render, Effect::DeleteAll(every)]);
        assert!(state.keyboard());
        assert_eq!(state.filter(), Filter::All);
        assert_eq!(state.armed(), &Armed::None);
        assert_eq!(state.focus(), focused("p", Slot::Body).as_ref());
    }

    #[test]
    fn escape_and_moving_cancel_clear_all_putting_the_focus_back() {
        for cancel in [KeyAction::Release, KeyAction::PrevCard, KeyAction::NextCard, KeyAction::PrevSlot, KeyAction::NextSlot] {
            let mut state = waiting_tab();
            key(&mut state, KeyAction::NextCard);
            key(&mut state, KeyAction::ClearAll);
            assert_eq!(key(&mut state, cancel), vec![Effect::Focus(focused("w2", Slot::Body))], "{cancel:?}");
            assert_eq!(state.armed(), &Armed::None);
            assert!(state.keyboard(), "Escape cancels without giving the keyboard back");
        }
    }

    #[test]
    fn a_tab_key_switches_tab_and_disarms_clear_all() {
        let mut state = waiting_tab();
        key(&mut state, KeyAction::ClearAll);
        assert_eq!(key(&mut state, KeyAction::Filter(Filter::All)), vec![Effect::Render]);
        assert_eq!(state.armed(), &Armed::None);
        assert_eq!(state.focus(), focused("p", Slot::Body).as_ref());
    }

    /// Ctrl+Shift+Delete again confirms, as Enter does.
    #[test]
    fn a_second_clear_all_key_confirms_it() {
        let mut state = waiting_tab();
        key(&mut state, KeyAction::ClearAll);
        assert_eq!(
            key(&mut state, KeyAction::ClearAll),
            vec![Effect::Render, Effect::DeleteAll(vec!["w1".into(), "w2".into()])],
        );
    }

    #[test]
    fn a_cards_keys_do_nothing_while_clear_all_is_armed() {
        let mut state = waiting_tab();
        key(&mut state, KeyAction::ClearAll);
        for k in [KeyAction::Run(Action::Edit), KeyAction::Run(Action::Remove), KeyAction::Advance, KeyAction::Delete, KeyAction::Ignore] {
            assert_eq!(state.on_action(k), Some(Vec::new()), "{k:?}");
        }
        assert!(matches!(state.armed(), Armed::ClearAll { .. }));
    }

    /// A click on Remove moves the focus onto it, which puts an armed Clear
    /// all back: one arming at a time.
    #[test]
    fn clicking_remove_disarms_clear_all() {
        let mut state = waiting_tab();
        key(&mut state, KeyAction::ClearAll);
        state.on_focus(focused("w2", Slot::Button(Action::Remove)));
        state.on_press("w2", Slot::Button(Action::Remove));
        assert_eq!(state.armed(), &Armed::Remove("w2".into()));
    }

    #[test]
    fn a_refresh_disarms_clear_all() {
        let mut state = waiting_tab();
        key(&mut state, KeyAction::ClearAll);
        state.set_cards(&[card("p", Status::Pending), card("w1", Status::Waiting)]);
        assert_eq!(state.armed(), &Armed::None);
        assert_eq!(state.focus(), focused("w1", Slot::Body).as_ref());
    }

    #[test]
    fn leaving_the_list_above_more_focuses_the_one_above() {
        let names: Vec<String> = (0..model::CAP + 2).map(|i| format!("t{i}")).collect();
        let mut state = keyboard(pending(&names.iter().map(String::as_str).collect::<Vec<_>>()));
        for _ in 0..model::CAP - 1 {
            key(&mut state, KeyAction::NextCard);
        }
        let last = format!("t{}", model::CAP - 1);
        let above = format!("t{}", model::CAP - 2);
        assert_eq!(state.focus(), focused(&last, Slot::Body).as_ref());
        assert_eq!(
            state.on_press(&last, Slot::Button(Action::Wait)),
            vec![Effect::Focus(focused(&above, Slot::Body)), Effect::Spawn(Action::Wait.args(&last))],
            "the next task card, not \"+N more\""
        );
    }

    #[test]
    fn focus_moves_without_the_keyboard_are_ignored() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a", "b"]));
        state.on_focus(focused("a", Slot::Body));
        assert_eq!(state.focus(), None);
    }

    #[test]
    fn keys_without_the_keyboard_are_not_the_panels() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a", "b"]));
        assert_eq!(state.on_action(KeyAction::NextCard), None);
    }

    // ─── the Ideas tab ───────────────────────────────────────────────────

    #[test]
    fn six_opens_ideas_with_no_cards_no_focus_and_no_clear_all() {
        let mut state = keyboard(vec![card("p", Status::Pending), card("w", Status::Waiting)]);
        assert_eq!(key(&mut state, KeyAction::Ideas), vec![Effect::Render]);
        assert_eq!(state.tab(), Tab::Ideas);
        assert!(state.on_ideas());
        assert!(state.visible().is_empty(), "Ideas shows no cards");
        assert_eq!(state.empty_text(), None, "nor says it has none");
        assert_eq!(state.focus(), None);
        assert!(!state.shows_clear_all());
        assert_eq!(key(&mut state, KeyAction::Ideas), Vec::new(), "already there");
    }

    /// ] from Waiting, the last filter tab, reaches Ideas; [ comes back, onto
    /// the first card.
    #[test]
    fn the_bracket_past_waiting_is_ideas() {
        let mut state = keyboard(vec![card("p", Status::Pending), card("w", Status::Waiting)]);
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        assert_eq!(key(&mut state, KeyAction::NextFilter), vec![Effect::Render]);
        assert_eq!(state.tab(), Tab::Ideas);
        assert_eq!(key(&mut state, KeyAction::NextFilter), Vec::new(), "Ideas is the last");
        assert_eq!(key(&mut state, KeyAction::PrevFilter), vec![Effect::Render, Effect::SaveIdeas]);
        assert_eq!(state.tab(), Tab::Filter(Filter::Waiting));
        assert_eq!(state.focus(), focused("w", Slot::Body).as_ref());
    }

    /// The text area takes every key as typing: on Ideas a card's keys, the
    /// arrows, Enter and the rest are not the panel's.
    #[test]
    fn on_ideas_only_escape_and_the_tab_keys_are_the_panels() {
        let mut state = keyboard(pending(&["a"]));
        key(&mut state, KeyAction::Ideas);
        for k in [
            KeyAction::Run(Action::Edit),
            KeyAction::Run(Action::Remove),
            KeyAction::PrevCard,
            KeyAction::NextCard,
            KeyAction::PrevSlot,
            KeyAction::NextSlot,
            KeyAction::Enter,
            KeyAction::Advance,
            KeyAction::ClearAll,
            KeyAction::Ignore,
        ] {
            assert_eq!(state.on_action(k), None, "{k:?}");
        }
        assert!(state.on_ideas());
    }

    /// Escape on Ideas saves and goes back to the task list, on the tab
    /// picked before Ideas, keeping the keyboard; a second Escape gives it
    /// back.
    #[test]
    fn escape_on_ideas_saves_and_goes_back_to_the_tab_before_it() {
        let mut state = keyboard(vec![card("p", Status::Pending), card("w", Status::Waiting)]);
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        key(&mut state, KeyAction::Ideas);
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render, Effect::SaveIdeas]);
        assert!(state.keyboard());
        assert_eq!(state.tab(), Tab::Filter(Filter::Waiting));
        assert_eq!(state.focus(), focused("w", Slot::Body).as_ref());
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render, Effect::Release]);
        assert!(!state.keyboard());
    }

    /// The tab picked before Ideas may have emptied meanwhile: then All.
    #[test]
    fn escape_on_ideas_goes_to_all_when_the_tab_before_it_emptied() {
        let mut state = keyboard(vec![card("p", Status::Pending), card("w", Status::Waiting)]);
        key(&mut state, KeyAction::Filter(Filter::Waiting));
        key(&mut state, KeyAction::Ideas);
        state.set_cards(&pending(&["p"]));
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render, Effect::SaveIdeas]);
        assert_eq!(state.tab(), Tab::Filter(Filter::All));
    }

    /// Leaving Ideas works for the filter tab picked before it too: All here.
    #[test]
    fn a_tab_key_or_click_leaves_ideas_for_its_tab() {
        let mut state = keyboard(pending(&["a", "b"]));
        key(&mut state, KeyAction::Ideas);
        assert_eq!(key(&mut state, KeyAction::Filter(Filter::All)), vec![Effect::Render, Effect::SaveIdeas]);
        assert_eq!(state.tab(), Tab::Filter(Filter::All));
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
        assert_eq!(state.on_tab(Tab::Ideas), vec![Effect::Render], "nothing to save on the way in");
        assert_eq!(state.on_tab(Tab::Filter(Filter::ToRefine)), vec![Effect::Render, Effect::SaveIdeas]);
        assert_eq!(state.tab(), Tab::Filter(Filter::ToRefine));
    }

    #[test]
    fn a_hidden_tabs_key_on_ideas_stays_on_ideas() {
        let mut state = keyboard(pending(&["a"]));
        key(&mut state, KeyAction::Ideas);
        assert_eq!(key(&mut state, KeyAction::Filter(Filter::Planned)), Vec::new());
        assert!(state.on_ideas());
    }

    /// A tick mid-typing draws again and stays on Ideas, no card focused.
    #[test]
    fn a_refresh_keeps_ideas() {
        let mut state = keyboard(pending(&["a"]));
        key(&mut state, KeyAction::Ideas);
        assert_eq!(state.set_cards(&pending(&["a", "b"])), vec![Effect::Render]);
        assert!(state.on_ideas());
        assert_eq!(state.focus(), None);
    }

    /// The last task going mid-typing keeps the keyboard on Ideas: giving it
    /// back would send the next keystrokes to whatever window is under it.
    #[test]
    fn the_last_task_going_on_ideas_keeps_the_keyboard() {
        let mut state = keyboard(pending(&["a"]));
        key(&mut state, KeyAction::Ideas);
        assert_eq!(state.set_cards(&[]), vec![Effect::Render]);
        assert!(state.keyboard());
        assert!(state.on_ideas());
        assert!(!state.hidden(), "the notepad still shows");
    }

    /// With no cards left, leaving Ideas for a filter tab gives the keyboard
    /// back rather than hide the panel while it holds it.
    #[test]
    fn leaving_ideas_with_no_cards_gives_the_keyboard_back() {
        for k in [KeyAction::Filter(Filter::All), KeyAction::PrevFilter, KeyAction::Release] {
            let mut state = keyboard(pending(&["a"]));
            key(&mut state, KeyAction::Ideas);
            state.set_cards(&[]);
            assert_eq!(key(&mut state, k), vec![Effect::Render, Effect::Release], "{k:?}");
            assert!(!state.keyboard());
            assert!(state.hidden());
        }
    }

    #[test]
    fn clicking_a_filter_tab_from_ideas_with_no_cards_gives_the_keyboard_back() {
        let mut state = keyboard(pending(&["a"]));
        key(&mut state, KeyAction::Ideas);
        state.set_cards(&[]);
        assert_eq!(state.on_tab(Tab::Filter(Filter::All)), vec![Effect::Render, Effect::Release]);
        assert!(!state.keyboard());
    }

    #[test]
    fn the_keyboard_opens_on_all_even_from_ideas() {
        let mut state = keyboard(pending(&["a"]));
        key(&mut state, KeyAction::Ideas);
        assert!(state.take_keyboard(Vec::new()));
        assert_eq!(state.tab(), Tab::Filter(Filter::All));
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    #[test]
    fn six_disarms_clear_all_on_the_way_to_ideas() {
        let mut state = waiting_tab();
        key(&mut state, KeyAction::ClearAll);
        assert_eq!(key(&mut state, KeyAction::Ideas), vec![Effect::Render]);
        assert_eq!(state.armed(), &Armed::None);
        assert!(state.on_ideas());
    }

    // ─── Move to workspace ───────────────────────────────────────────────

    fn projects(local: &[&str], remote: &[&str]) -> crate::project::Projects {
        crate::project::Projects {
            dir: std::path::PathBuf::from("/home/x/Projects"),
            local: local.iter().map(|s| s.to_string()).collect(),
            remote: remote.iter().map(|s| s.to_string()).collect(),
            worked: Default::default(),
        }
    }

    fn folders(names: &[&str]) -> Vec<Row> {
        names.iter().map(|n| Row::Folder(n.to_string())).collect()
    }

    /// The matcher the tests rank with: fzf is the daemon's.
    fn substring(names: &[String], query: &str) -> Vec<String> {
        crate::panel::matching::substring_matches(names, query)
    }

    /// The panel on `a`'s project list, of folders x and y.
    fn moving_a() -> PanelState {
        let mut state = keyboard(pending(&["a", "b"]));
        assert_eq!(key(&mut state, KeyAction::Run(Action::Move)), vec![Effect::ListProjects("a".into())]);
        assert_eq!(state.show_projects("a", folders(&["x", "y"]), projects(&["a", "x", "y"], &[])), vec![Effect::Render]);
        state
    }

    /// m asks for the folders, keeping the keyboard and the focus; they come
    /// back as the project list, on the first.
    #[test]
    fn move_shows_the_project_list_in_place_of_the_cards() {
        let state = moving_a();
        assert!(state.keyboard());
        let list = state.projects().unwrap();
        assert_eq!(list.purpose(), &Purpose::Move { uuid: "a".into(), text: "a".into() });
        assert_eq!(list.shown(), folders(&["x", "y"]));
        assert_eq!(list.query(), "");
        assert_eq!(list.at(), 0);
        assert!(state.visible().is_empty(), "no task cards");
        assert!(state.tabs().is_empty(), "no tabs");
        assert_eq!(state.empty_text(), None);
        assert!(!state.shows_clear_all());
        assert!(!state.hidden());
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref(), "kept for Escape");
    }

    /// The line over the folders names the task, and the footer Move's keys.
    #[test]
    fn the_move_list_names_its_task_and_its_keys() {
        let state = moving_a();
        let list = state.projects().unwrap();
        assert_eq!(list.title(), format!("{}: a", Action::Move.label(TaskState::default())));
        assert_eq!(list.keys(), crate::panel::projects::MOVE_KEYS);
        assert_eq!(list.moving(), Some("a"));
    }

    #[test]
    fn no_other_project_says_so_and_stays_on_the_cards() {
        let mut state = keyboard(pending(&["a"]));
        assert_eq!(state.show_projects("a", Vec::new(), projects(&[], &[])), vec![Effect::Notify(NO_DESTINATIONS.into())]);
        assert_eq!(state.projects(), None);
    }

    /// An armed Remove must not survive an m that finds no folders: the next
    /// Enter would delete the task.
    #[test]
    fn move_disarms_remove_even_when_there_is_no_folder() {
        let mut state = keyboard(pending(&["a", "b"]));
        key(&mut state, KeyAction::Run(Action::Remove));
        assert_eq!(state.armed(), &Armed::Remove("a".into()));
        assert_eq!(key(&mut state, KeyAction::Run(Action::Move)), vec![Effect::ListProjects("a".into())]);
        assert_eq!(state.armed(), &Armed::None);
        assert_eq!(state.show_projects("a", Vec::new(), projects(&[], &[])), vec![Effect::Notify(NO_DESTINATIONS.into())]);
        assert_eq!(state.armed(), &Armed::None);
    }

    #[test]
    fn up_and_down_walk_the_folders_and_stop_at_the_ends() {
        let mut state = moving_a();
        assert_eq!(key(&mut state, KeyAction::NextCard), vec![Effect::ShowFolder]);
        assert_eq!(state.projects().map(ProjectList::at), Some(1));
        key(&mut state, KeyAction::NextCard);
        assert_eq!(state.projects().map(ProjectList::at), Some(1), "stops at the last");
        key(&mut state, KeyAction::PrevCard);
        key(&mut state, KeyAction::PrevCard);
        assert_eq!(state.projects().map(ProjectList::at), Some(0), "stops at the first");
    }

    /// Enter moves the task to the folder the keyboard is on, back on the
    /// cards with the focus on the next one, as the task leaves this list.
    #[test]
    fn enter_moves_the_task_to_the_focused_folder() {
        let mut state = moving_a();
        key(&mut state, KeyAction::NextCard);
        assert_eq!(
            key(&mut state, KeyAction::Enter),
            vec![Effect::Render, Effect::Spawn(vec!["task".into(), "move".into(), "a".into(), "y".into()])],
        );
        assert_eq!(state.projects(), None);
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("b", Slot::Body).as_ref());
    }

    #[test]
    fn a_click_on_a_folder_moves_the_task_there() {
        let mut state = moving_a();
        assert_eq!(
            state.on_folder(0),
            vec![Effect::Render, Effect::Spawn(vec!["task".into(), "move".into(), "a".into(), "x".into()])],
        );
        assert_eq!(state.on_folder(0), Vec::new(), "once the list has gone");
    }

    /// Escape goes back to the cards on the same card and slot; a second
    /// gives the keyboard back.
    #[test]
    fn escape_goes_back_to_the_same_card() {
        let mut state = moving_a();
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render]);
        assert_eq!(state.projects(), None);
        assert!(state.keyboard());
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render, Effect::Release]);
    }

    /// Every other key is typing, for the text field: not the panel's.
    #[test]
    fn the_project_list_leaves_every_other_key_to_the_text_field() {
        let mut state = moving_a();
        for k in [
            KeyAction::Run(Action::Edit),
            KeyAction::Run(Action::Remove),
            KeyAction::PrevSlot,
            KeyAction::NextSlot,
            KeyAction::Filter(Filter::All),
            KeyAction::Ideas,
            KeyAction::PrevFilter,
            KeyAction::NextFilter,
            KeyAction::Advance,
            KeyAction::Delete,
            KeyAction::ClearAll,
            KeyAction::Ignore,
        ] {
            assert_eq!(state.on_action(k), None, "{k:?}");
        }
        assert!(state.projects().is_some());
        assert_eq!(state.on_tab(Tab::Ideas), Vec::new());
    }

    /// What is typed narrows the list to the matches the surface ranked, and
    /// puts the highlight back on the top one.
    #[test]
    fn typing_narrows_the_list_to_the_top_match() {
        let mut state = moving_a();
        key(&mut state, KeyAction::NextCard);
        assert_eq!(state.on_query("y", &substring), vec![Effect::Render]);
        let m = state.projects().unwrap();
        assert_eq!((m.query(), m.shown().to_vec(), m.at()), ("y", folders(&["y"]), 0));
        assert_eq!(
            key(&mut state, KeyAction::Enter),
            vec![Effect::Render, Effect::Spawn(vec!["task".into(), "move".into(), "a".into(), "y".into()])],
        );
    }

    /// The field's text set to what it already is (as clearing it does)
    /// changes nothing.
    #[test]
    fn the_same_text_again_changes_nothing() {
        let mut state = moving_a();
        assert_eq!(state.on_query("", &substring), Vec::new());
        state.on_query("y", &substring);
        assert_eq!(state.on_query("y", &substring), Vec::new());
    }

    #[test]
    fn down_then_enter_picks_the_second_match() {
        let mut state = moving_a();
        // A ranking that puts y over x, as fzf can.
        let ranked = |_: &[String], _: &str| vec!["y".to_string(), "x".to_string()];
        state.on_query("q", &ranked);
        assert_eq!(key(&mut state, KeyAction::NextCard), vec![Effect::ShowFolder]);
        assert_eq!(
            key(&mut state, KeyAction::Enter),
            vec![Effect::Render, Effect::Spawn(vec!["task".into(), "move".into(), "a".into(), "x".into()])],
        );
    }

    /// Nothing matches: Enter and the arrows do nothing, and the list stays.
    #[test]
    fn with_no_match_enter_does_nothing() {
        let mut state = moving_a();
        state.on_query("zz", &substring);
        assert_eq!(key(&mut state, KeyAction::NextCard), Vec::new());
        assert_eq!(key(&mut state, KeyAction::Enter), Vec::new());
        assert!(state.projects().is_some());
    }

    /// A click picks from the list as it shows, narrowed.
    #[test]
    fn a_click_picks_from_the_narrowed_list() {
        let mut state = moving_a();
        state.on_query("y", &substring);
        assert_eq!(
            state.on_folder(0),
            vec![Effect::Render, Effect::Spawn(vec!["task".into(), "move".into(), "a".into(), "y".into()])],
        );
    }

    /// With text typed, Escape clears it and shows every folder again; the
    /// next Escape goes back to the cards.
    #[test]
    fn escape_clears_the_text_then_goes_back() {
        let mut state = moving_a();
        state.on_query("y", &substring);
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::ClearQuery, Effect::Render]);
        let m = state.projects().unwrap();
        assert_eq!((m.query(), m.shown().to_vec(), m.at()), ("", folders(&["x", "y"]), 0));
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render]);
        assert_eq!(state.projects(), None);
    }

    /// The text typed for one task's list does not carry over to the next.
    #[test]
    fn a_new_list_starts_with_no_text() {
        let mut state = moving_a();
        state.on_query("y", &substring);
        key(&mut state, KeyAction::Release);
        key(&mut state, KeyAction::Release);
        key(&mut state, KeyAction::Run(Action::Move));
        state.show_projects("a", folders(&["x", "y"]), projects(&["a", "x", "y"], &[]));
        assert_eq!(state.projects().map(ProjectList::query), Some(""));
    }

    /// GTK's focus on a folder card is no card's: the task's focus is kept
    /// for Escape.
    #[test]
    fn focus_moves_on_the_project_list_keep_the_tasks_focus() {
        let mut state = moving_a();
        state.on_focus(None);
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    #[test]
    fn a_refresh_keeps_the_list_while_its_task_is_there() {
        let mut state = moving_a();
        key(&mut state, KeyAction::NextCard);
        assert_eq!(state.set_cards(&pending(&["a", "b", "c"])), vec![Effect::Render]);
        assert_eq!(state.projects().map(ProjectList::at), Some(1));
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    /// The task done or moved elsewhere meanwhile: the list goes with it.
    #[test]
    fn a_refresh_without_its_task_closes_the_list() {
        let mut state = moving_a();
        assert_eq!(state.set_cards(&pending(&["b"])), vec![Effect::Render]);
        assert_eq!(state.projects(), None);
        assert_eq!(state.focus(), focused("b", Slot::Body).as_ref());
    }

    #[test]
    fn taking_the_keyboard_again_closes_the_list() {
        let mut state = moving_a();
        assert!(state.take_keyboard(Vec::new()));
        assert_eq!(state.projects(), None);
    }

    #[test]
    fn no_project_list_without_the_keyboard() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a"]));
        assert_eq!(state.show_projects("a", folders(&["x"]), projects(&["a", "x"], &[])), Vec::new());
        assert_eq!(state.projects(), None);
    }

    // ─── Open a project (Mod+Alt+W) ──────────────────────────────────────

    /// The panel on the open list of folder x and GitHub repo y.
    fn opening(cards: &[Card]) -> PanelState {
        let mut state = PanelState::default();
        state.set_cards(cards);
        assert_eq!(state.open_projects(projects(&["x"], &["y"])), vec![Effect::Render]);
        state
    }

    fn open(row: &str) -> Effect {
        Effect::Spawn(crate::project::open_args(&[row.to_string()]))
    }

    /// With no task on the workspace, the list still takes the keyboard and
    /// shows: no cards, no tabs, no focus.
    #[test]
    fn the_open_list_shows_with_no_cards() {
        let state = opening(&[]);
        assert!(state.keyboard());
        assert!(!state.hidden());
        let list = state.projects().unwrap();
        assert_eq!(list.purpose(), &Purpose::Open);
        assert_eq!(list.shown(), [Row::Folder("x".into()), Row::Repo("y".into())]);
        assert_eq!(
            (list.title(), list.keys()),
            (crate::panel::projects::OPEN_TITLE.to_string(), crate::panel::projects::OPEN_KEYS)
        );
        assert_eq!(list.moving(), None);
        assert!(state.visible().is_empty());
        assert!(state.tabs().is_empty());
        assert_eq!(state.empty_text(), None);
        assert_eq!(state.focus(), None);
    }

    /// Over cards it takes their place, dropping the focus and anything armed.
    #[test]
    fn the_open_list_takes_the_place_of_the_cards() {
        let mut state = keyboard(pending(&["a", "b"]));
        key(&mut state, KeyAction::Run(Action::Remove));
        assert_eq!(state.open_projects(projects(&["x"], &[])), vec![Effect::Render]);
        assert!(state.visible().is_empty());
        assert_eq!(state.focus(), None);
        assert_eq!(state.armed(), &Armed::None);
    }

    /// Opening the list from Ideas leaves the notepad: the text there was
    /// saved on the way in, and the list is what shows.
    #[test]
    fn the_open_list_leaves_ideas() {
        let mut state = keyboard(pending(&["a"]));
        key(&mut state, KeyAction::Ideas);
        assert!(state.on_ideas());
        assert_eq!(state.open_projects(projects(&["x"], &[])), vec![Effect::Render]);
        assert!(!state.on_ideas());
        assert!(state.projects().is_some());
    }

    /// Opening it over Move's list replaces Move's purpose and drops the
    /// text typed there, so a leftover filter cannot hide the rows.
    #[test]
    fn the_open_list_replaces_moves_list_and_its_query() {
        let mut state = moving_a();
        state.on_query("zz", &substring);
        assert_eq!(state.open_projects(projects(&["x"], &[])), vec![Effect::Render]);
        let list = state.projects().unwrap();
        assert_eq!(list.purpose(), &Purpose::Open);
        assert_eq!(list.query(), "");
        assert_eq!(list.shown(), folders(&["x"]));
    }

    /// Without fzf the ranking is plain text, so "my project" shows no row
    /// for the folder "my-project". Enter still opens it, and the line says so
    /// rather than leaving a dead key.
    #[test]
    fn typed_text_naming_an_existing_folder_opens_it_with_no_row() {
        let mut state = PanelState::default();
        state.open_projects(projects(&["my-project"], &[]));
        state.on_query("my project", &substring);
        assert_eq!(state.projects().map(|l| l.shown().len()), Some(0));
        assert_eq!(state.hint(), Some("Enter opens ~/Projects/my-project".to_string()));
        assert_eq!(key(&mut state, KeyAction::Enter), vec![Effect::Render, Effect::Release, open("my-project")]);
    }

    /// Enter opens the highlighted row by its bare name, a repo as a folder,
    /// giving the keyboard back first: the user is off to that workspace.
    #[test]
    fn enter_opens_the_highlighted_row_and_gives_the_keyboard_back() {
        let mut state = opening(&[]);
        assert_eq!(key(&mut state, KeyAction::NextCard), vec![Effect::ShowFolder]);
        assert_eq!(key(&mut state, KeyAction::Enter), vec![Effect::Render, Effect::Release, open("y")]);
        assert!(!state.keyboard());
        assert_eq!(state.projects(), None);
        assert!(state.hidden(), "no cards to peek");
    }

    /// Tab marks rows on the open list and Enter opens all of them, in one
    /// `project open`, giving the keyboard back.
    #[test]
    fn tab_marks_rows_and_enter_opens_every_marked_one() {
        let mut state = opening(&[]);
        assert_eq!(key(&mut state, KeyAction::Mark), vec![Effect::Render]);
        assert_eq!(key(&mut state, KeyAction::Mark), vec![Effect::Render]);
        assert_eq!(
            key(&mut state, KeyAction::Enter),
            vec![Effect::Render, Effect::Release, Effect::Spawn(crate::project::open_args(&["x".into(), "y".into()]))]
        );
        assert!(!state.keyboard());
    }

    /// On Move to workspace's list Tab is the panel's but does nothing: it
    /// neither marks nor reaches the text field.
    #[test]
    fn tab_does_nothing_on_moves_list() {
        let mut state = moving_a();
        assert_eq!(key(&mut state, KeyAction::Mark), Vec::<Effect>::new());
    }

    #[test]
    fn a_click_opens_that_row() {
        let mut state = opening(&pending(&["a"]));
        state.set_peek(Some("a"));
        assert_eq!(state.on_folder(0), vec![Effect::Render, Effect::Release, open("x")]);
        assert!(!state.hidden(), "the peeked card peeks again");
    }

    /// A name matching nothing makes a folder of it, normalised as
    /// `project open` will, and the line under the title says so first.
    #[test]
    fn a_name_matching_nothing_makes_a_typed_pick() {
        let mut state = opening(&[]);
        state.on_query("my thing", &substring);
        assert_eq!(state.hint(), Some("Enter makes ~/Projects/my-thing".to_string()));
        assert_eq!(key(&mut state, KeyAction::Enter), vec![Effect::Render, Effect::Release, open("my-thing")]);
    }

    /// While anything matches, Enter takes the match. The ranking shows x
    /// for "xx", as fzf can, so the typed text alone would be a new name.
    #[test]
    fn a_match_wins_over_a_new_name() {
        let mut state = opening(&[]);
        state.on_query("xx", &|_: &[String], _: &str| vec!["x".to_string()]);
        assert_eq!(state.hint(), None);
        assert_eq!(key(&mut state, KeyAction::Enter), vec![Effect::Render, Effect::Release, open("x")]);
    }

    /// A typed repo name the ranking missed clones, and the line says so:
    /// the hint is decided against the repos the list was built from.
    #[test]
    fn a_typed_repo_name_with_no_row_says_it_clones() {
        let mut state = PanelState::default();
        state.open_projects(projects(&[], &["y"]));
        state.on_query("y", &|_: &[String], _: &str| Vec::new());
        assert_eq!(state.hint(), Some("Enter clones y from GitHub".into()));
        assert_eq!(key(&mut state, KeyAction::Enter), vec![Effect::Render, Effect::Release, open("y")]);
    }

    /// A name that cannot be a folder says why, and Enter does nothing.
    #[test]
    fn a_name_that_cannot_be_a_folder_says_why() {
        let mut state = opening(&[]);
        state.on_query("a/b", &substring);
        let text = state.hint().unwrap();
        assert!(text.contains("can't contain '/'"), "{text}");
        assert_eq!(key(&mut state, KeyAction::Enter), Vec::new());
        assert!(state.projects().is_some());
    }

    /// An empty ~/Projects with nothing typed asks for a name.
    #[test]
    fn no_folder_and_nothing_typed_asks_for_a_name() {
        let mut state = PanelState::default();
        state.open_projects(projects(&[], &[]));
        assert_eq!(state.hint(), Some(crate::panel::projects::TYPE_A_NAME.to_string()));
        assert_eq!(key(&mut state, KeyAction::Enter), Vec::new());
    }

    /// Move's list never makes a folder: with nothing matching, Enter does
    /// nothing and no line says otherwise.
    #[test]
    fn the_move_list_makes_no_typed_pick() {
        let mut state = moving_a();
        state.on_query("zz", &substring);
        assert_eq!(state.hint(), None);
        assert_eq!(key(&mut state, KeyAction::Enter), Vec::new());
    }

    /// Escape clears the text, then gives the keyboard back: there may be
    /// no cards to go back to.
    #[test]
    fn escape_clears_the_text_then_closes_the_open_list() {
        let mut state = opening(&pending(&["a"]));
        state.on_query("y", &substring);
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::ClearQuery, Effect::Render]);
        assert_eq!(key(&mut state, KeyAction::Release), vec![Effect::Render, Effect::Release]);
        assert!(!state.keyboard());
        assert_eq!(state.projects(), None);
    }

    /// The daemon's ticks with no task, or with tasks coming and going,
    /// leave the open list up and the keyboard held.
    #[test]
    fn ticks_keep_the_open_list() {
        let mut state = opening(&[]);
        assert_eq!(state.set_cards(&[]), Vec::new());
        assert_eq!(state.set_cards(&pending(&["a"])), vec![Effect::Render]);
        assert_eq!(state.set_cards(&[]), vec![Effect::Render]);
        assert!(state.keyboard());
        assert_eq!(state.projects().map(|l| l.purpose().clone()), Some(Purpose::Open));
    }

    /// Mod+Alt+Ctrl+T over the open list puts the cards back.
    #[test]
    fn taking_the_keyboard_closes_the_open_list() {
        let mut state = opening(&pending(&["a"]));
        assert!(state.take_keyboard(Vec::new()));
        assert_eq!(state.projects(), None);
        assert_eq!(state.focus(), focused("a", Slot::Body).as_ref());
    }

    /// herdr's task-docs.panel: the keyboard on All with the focus on that
    /// task's card body, not the first card.
    #[test]
    fn taking_the_keyboard_on_a_task_focuses_its_card() {
        let mut state = PanelState::default();
        state.set_cards(&pending(&["a", "b", "c"]));
        assert_eq!(state.take_keyboard_on("b", Vec::new()), Taken::Card);
        assert_eq!(state.focus, focused("b", Slot::Body));
        assert_eq!(state.filter, Filter::All);
    }

    /// From another tab, with another card's notes open, it still lands on
    /// All with every card's notes hidden.
    #[test]
    fn taking_the_keyboard_on_a_task_picks_all_and_hides_notes() {
        let mut state = keyboard(vec![noted("a"), card("b", Status::Planned)]);
        state.on_press("a", Slot::Body);
        assert!(state.shows_notes("a"));
        key(&mut state, KeyAction::Filter(Filter::Planned));
        assert_eq!(state.take_keyboard_on("a", Vec::new()), Taken::Card);
        assert_eq!(state.filter, Filter::All);
        assert_eq!(state.focus, focused("a", Slot::Body));
        assert!(!state.shows_notes("a"));
    }

    /// A card past "+N more" is shown: the list opens expanded.
    #[test]
    fn taking_the_keyboard_on_a_hidden_task_expands_the_list() {
        let names: Vec<String> = (0..10).map(|i| format!("t{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut state = PanelState::default();
        state.set_cards(&pending(&refs));
        assert_eq!(state.take_keyboard_on("t9", Vec::new()), Taken::Card);
        assert_eq!(state.focus, focused("t9", Slot::Body));
        assert!(uuids(&state).contains(&"t9".to_string()), "{:?}", uuids(&state));
    }

    /// Another workspace's task, or one finished or waiting, is not under
    /// All: the panel opens as usual on the first card.
    #[test]
    fn taking_the_keyboard_on_a_task_not_here_focuses_the_first_card() {
        let mut state = PanelState::default();
        state.set_cards(&[card("a", Status::Pending), card("w", Status::Waiting), card("f", Status::Finished)]);
        assert_eq!(state.take_keyboard_on("elsewhere", Vec::new()), Taken::First);
        assert_eq!(state.focus, focused("a", Slot::Body));
        assert_eq!(state.take_keyboard_on("w", Vec::new()), Taken::First);
        assert_eq!(state.focus, focused("a", Slot::Body));
        assert_eq!(state.take_keyboard_on("f", Vec::new()), Taken::First);
        assert_eq!(state.focus, focused("a", Slot::Body));
    }

    #[test]
    fn taking_the_keyboard_on_a_task_with_no_cards_takes_nothing() {
        let mut state = PanelState::default();
        assert_eq!(state.take_keyboard_on("a", Vec::new()), Taken::Not);
        assert_eq!(state.footer(), None, "no keyboard");
    }
}
