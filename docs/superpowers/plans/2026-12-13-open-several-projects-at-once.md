# Open Several Projects at Once Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On the project list (Mod+Alt+W), Tab marks rows and Enter opens every marked project at once, each on its own workspace, ending on the last one.

**Architecture:** Two layers, one task each. First the CLI: `niritasks project open -- a b c` takes several names and opens them in turn. Between two names it waits for the first one's new windows to appear, because niri puts a window on whichever workspace is focused when the window maps. Then the panel: `ProjectList` keeps a set of marked rows. Tab toggles a mark, and a pick with marks spawns that one command with every marked name. The panel still only spawns CLI commands and never opens projects itself.

**Tech Stack:** Rust 2021, GTK4 (the panel), niri IPC (`niri_ipc`), clap.

**Spec:** Taskwarrior task `ff629304-fb16-4742-8621-8bdd0a2c92cd` (its description and notes); read it with `task rc.json.array=on ff629304-fb16-4742-8621-8bdd0a2c92cd export`.

## Global Constraints

- Tab, not Space, marks rows. Space is real input in the text field (multi-word fzf queries; `my project` → `my-project`).
- A marked row shows a check icon in place of its folder or GitHub icon, and a tinted background: both.
- Tab marks or unmarks the highlighted row and moves the highlight down, as `fzf -m` does.
- Marks last through narrowing and through Escape's clear; closing the list drops them.
- Enter or a click with rows marked opens every marked row, in list order, and nothing else; with none marked it acts exactly as today.
- Only Mod+Alt+W's list marks. On Move to workspace Tab does nothing: a task moves to one place.
- The panel spawns one `niritasks project open -- a b c`. It opens each name in turn and waits up to 30s for a new workspace's windows before the next. It stops at the first name that fails.
- Commits are Conventional Commits, type `feat`.

## Background the implementer needs

- `niritasks project open` with no name shows the panel's project list. With a name it opens that one (`project_open` in `src/main.rs`, `Projects::open` in `src/project.rs`).
- `Projects::open` either focuses the project's existing workspace or names the last (empty) workspace on the focused output for the project. It then `start`s its programs (terminal, editor) with `niri::spawn`. niri places a new window on the workspace focused **when the window maps**, not when it was spawned (see the comment on `terminal()` in `src/main.rs`). Opening a second project straight away would steal the first one's slow windows (VS Code takes seconds). Hence the wait.
- The panel never opens anything itself. Picking a row returns `Effect::Spawn(args)`, and the daemon runs `niritasks <args>`.
- In the panel, keys map to a `KeyAction` (`src/panel/keys.rs`), and `PanelState::on_action` (`src/panel/state.rs`) decides by mode. On the project list (`Mode::Projects`), every key the panel does not claim returns `None` and goes to the GTK text field as typing. Today Tab is one of those keys.

---

### Task 1: `project open` takes several names and opens them in turn

**Files:**
- Modify: `src/project.rs`: `open_args`, `Projects::open`, `start`, and a new `Projects::open_all` and `wait_until`; tests in its `mod tests`.
- Modify: `src/main.rs`: `ProjectCommand::Open`, the dispatch line `Command::Project(ProjectCommand::Open { name }) => …`, `project_open`, and the test `opening_a_project_takes_an_optional_name`.
- Modify: `src/panel/projects.rs`: the `project::open_args` call in `ProjectList::pick`, and four in its tests.
- Modify: `src/panel/state.rs`: the test helper `fn open(row: &str) -> Effect`.
- Modify: `README.md`: the `niritasks project open <name>` line in the command list.

**Interfaces:**
- Produces: `pub fn open_args(names: &[String]) -> Vec<String>`, returning `["project", "open", "--", names…]`. Task 2 calls it with every marked name.
- Produces: `impl Projects { pub fn open_all(&self, names: &[String]) -> Result<()> }`.
- Changes: `Projects::open(&self, choice: Choice, settle: bool) -> Result<()>` (new `settle` parameter); `fn start(..) -> Result<usize>` (returns how many programs it spawned).

- [ ] **Step 1: Write the failing tests**

In `src/project.rs`'s `mod tests`, replace the test `opening_a_row_is_project_open_with_the_row` with:

```rust
    /// Picking a row runs `project open` with the row's bare name, a repo's
    /// as much as a folder's; marked rows, every name after one `--`.
    #[test]
    fn opening_rows_is_project_open_with_the_rows() {
        assert_eq!(open_args(&["alpha".into()]), vec!["project", "open", "--", "alpha"]);
        assert_eq!(
            open_args(&["alpha".into(), "convo".into()]),
            vec!["project", "open", "--", "alpha", "convo"]
        );
    }

    /// The wait between two projects ends as soon as the windows are there,
    /// and gives up at the limit rather than hang on one that never maps.
    #[test]
    fn waiting_stops_when_ready_or_at_the_limit() {
        let mut polls = 0;
        assert!(wait_until(std::time::Duration::from_secs(5), std::time::Duration::ZERO, || {
            polls += 1;
            polls == 3
        }));
        assert_eq!(polls, 3);
        assert!(!wait_until(std::time::Duration::from_millis(20), std::time::Duration::from_millis(5), || false));
    }
```

In `src/main.rs`, replace the test `opening_a_project_takes_an_optional_name` with:

```rust
    /// Mod+Alt+W runs `project open` bare, for the panel's project list;
    /// picking a row runs it with the row's bare name, and marked rows with
    /// every name.
    #[test]
    fn opening_a_project_takes_any_number_of_names() {
        assert!(Cli::try_parse_from(["niritasks", "project", "open"]).is_ok());
        for names in [vec!["convo".to_string()], vec!["alpha".to_string(), "convo".to_string()]] {
            let mut argv = vec!["niritasks".to_string()];
            argv.extend(project::open_args(&names));
            assert!(Cli::try_parse_from(&argv).is_ok(), "{argv:?}");
        }
    }
```

In `src/main.rs`, the next test, `opening_a_dashed_name_is_not_a_flag`, calls `project::open_args("-foo")`: change it to `project::open_args(&["-foo".to_string()])`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --lib project:: 2>&1 | tail -20`
Expected: compile errors: `open_args` takes `&str`, and `wait_until` does not exist.

- [ ] **Step 3: Change `open_args`**

In `src/project.rs`, replace `open_args` and its doc comment with:

```rust
/// The `niritasks` words that open `names`, rows of the project list by
/// their bare names or a new folder's name: what picking one, or Enter on
/// marked rows, spawns. `project open` tells a repo from a folder itself,
/// by [`Projects::choice`]. The names follow `--` because one may start
/// with a dash, which clap would otherwise take for a flag.
pub fn open_args(names: &[String]) -> Vec<String> {
    let mut args = vec!["project".to_string(), "open".to_string(), "--".to_string()];
    args.extend(names.iter().cloned());
    args
}
```

Fix its other callers:
- `src/panel/projects.rs`, in `ProjectList::pick`: `Purpose::Open => project::open_args(&name),` becomes `Purpose::Open => project::open_args(&[name]),`.
- `src/panel/projects.rs`'s tests call `project::open_args("convo")`, `("my-thing")`, `("my-repo")` and `("my-project")`: each becomes `project::open_args(&["convo".into()])` and so on.
- `src/panel/state.rs`, the test helper: `Effect::Spawn(crate::project::open_args(row))` becomes `Effect::Spawn(crate::project::open_args(&[row.to_string()]))`.

- [ ] **Step 4: Add `wait_until`, the settle wait and `open_all`**

In `src/project.rs`, change `start` to return how many programs it spawned:

```rust
/// Start a project workspace's programs: its herdr session's terminal, and
/// the editor if installed, and say how many. The name is set before this
/// runs, which is what puts the windows on the right workspace: niri spawns
/// onto the focused one.
fn start(dir: &std::path::Path, workspace: &str) -> Result<usize> {
    let session = crate::session::herdr_session_name(workspace);
    let commands = crate::programs::startup_commands(dir, &session);
    for command in &commands {
        crate::niri::spawn(command.clone())?;
    }
    Ok(commands.len())
}
```

Add beside it:

```rust
/// How long to wait for a just-opened project's windows before opening the
/// next: VS Code can take seconds to map.
const SETTLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Poll `ready` every `every` until it holds or `limit` has passed; whether
/// it held.
fn wait_until(limit: std::time::Duration, every: std::time::Duration, mut ready: impl FnMut() -> bool) -> bool {
    let end = std::time::Instant::now() + limit;
    loop {
        if ready() {
            return true;
        }
        if std::time::Instant::now() >= end {
            return false;
        }
        std::thread::sleep(every);
    }
}

/// Wait until workspace `name` holds `started` windows, or give up at
/// [`SETTLE_LIMIT`]. Giving up is not an error: the project is open, and
/// only a slow window may land on the next one.
fn settle(name: &str, started: usize) -> Result<()> {
    let all = crate::niri::workspaces()?;
    let Some(ws) = crate::niri::find_workspace_by_name(&all, name) else { return Ok(()) };
    let id = ws.id;
    wait_until(SETTLE_LIMIT, std::time::Duration::from_millis(100), || {
        crate::niri::window_count(id).is_ok_and(|n| n >= started)
    });
    Ok(())
}
```

In `Projects::open`, add a `settle: bool` parameter and use `start`'s count. Change the signature to `pub fn open(&self, choice: Choice, settle: bool) -> Result<()>`. Append this sentence to its doc comment: `With \`settle\`, it waits for the programs it started to show their windows, so the next project opened cannot take them.` Then, in its body, the two `start(&dir, &name)?;` calls become:

```rust
            if crate::niri::window_count(id)? == 0 {
                let started = start(&dir, &name)?;
                if settle {
                    self::settle(&name, started)?;
                }
            }
```

and

```rust
            crate::niri::set_workspace_name(&name, None)?;
            let started = start(&dir, &name)?;
            if settle {
                self::settle(&name, started)?;
            }
```

Add `open_all` after `open`:

```rust
    /// Open each of `names` in turn, as Enter on marked rows asks, ending on
    /// the last one's workspace. Each but the last settles before the next
    /// opens. Stops at the first that fails, whose error it returns.
    pub fn open_all(&self, names: &[String]) -> Result<()> {
        for (i, name) in names.iter().enumerate() {
            self.open(self.choice(name), i + 1 < names.len())?;
        }
        Ok(())
    }
```

- [ ] **Step 5: Take several names on the command line**

In `src/main.rs`, change `ProjectCommand::Open` to:

```rust
    /// Show the task panel's project list (Mod+Alt+W); with names, put each project on its own named workspace, in turn
    Open {
        /// ~/Projects folders, GitHub repos as the list shows them, or new names to make folders of
        names: Vec<String>,
    },
```

The dispatch line becomes `Command::Project(ProjectCommand::Open { names }) => return project_open(names),`. Change `project_open` to:

```rust
fn project_open(names: Vec<String>) -> Result<()> {
    if names.is_empty() {
        if let Some(cache) = github::cache_path() {
            github::spawn_refresh(&cache);
        }
        return ipc::send(&ipc::Request::Projects);
    }
    project::Projects::load()?.open_all(&names)
}
```

`project_open` was `Projects::open`'s only caller outside `project.rs`, so nothing else passes `settle`.

- [ ] **Step 6: Run the tests**

Run: `cargo test --lib 2>&1 | tail -5`
Expected: all pass, including `opening_rows_is_project_open_with_the_rows`, `waiting_stops_when_ready_or_at_the_limit` and `opening_a_project_takes_any_number_of_names`.

- [ ] **Step 7: Update the README's command list**

In `README.md`, replace:

```
niritasks project open <name>      # open that one, cloning or making it first: what a pick runs
```

with:

```
niritasks project open <name>...   # open each, cloning or making it first, in turn: what a pick runs
```

- [ ] **Step 8: Run the whole suite and commit**

Run: `cargo test 2>&1 | tail -5` and `cargo clippy --all-targets 2>&1 | grep -A5 "src/project.rs\|src/main.rs" | head -20`
Expected: tests pass, and no new clippy warnings in the files touched.

```bash
git add src/project.rs src/main.rs src/panel/projects.rs src/panel/state.rs README.md
git commit -m "feat(project): open several projects in one project open

project open now takes any number of names and opens each in turn,
waiting for a new workspace's windows before the next, since niri
places a window on whichever workspace is focused when it maps. The
project list will spawn it with every marked row.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 2: Tab marks rows on the project list, and Enter opens them all

**Files:**
- Modify: `src/panel/keys.rs`: a `KeyAction::Mark` variant; `project_key_action` maps Tab to it; its test.
- Modify: `src/panel/projects.rs`: `ProjectList` gains `marked`, `mark`, `is_marked`; `pick`, `label` and `OPEN_KEYS` change; tests.
- Modify: `src/panel/state.rs`: `on_action`'s `Mode::Projects`, armed-Clear-all and `Mode::Tasks` arms; tests.
- Modify: `src/panel/surface.rs`: `draw_projects`.
- Modify: `src/panel/style.rs`: a `MARKED_BACKGROUND` constant and a `.task-card.marked` rule.
- Modify: `README.md` (the Mod+Alt+W bullets) and `CONTEXT.md` (the **Project list** entry).

**Interfaces:**
- Consumes: `crate::project::open_args(names: &[String]) -> Vec<String>` from Task 1.
- Produces: `KeyAction::Mark`; `ProjectList::mark(&mut self) -> bool`; `ProjectList::is_marked(&self, row: &Row) -> bool`; `ProjectList::label(row: &Row, marked: bool) -> String` (gains `marked`).

- [ ] **Step 1: Write the failing tests**

In `src/panel/keys.rs`, in the test `on_the_project_list_only_the_arrows_enter_and_escape_are_the_panels`, add after the Escape assert:

```rust
        assert_eq!(project_key_action(gdk::Key::Tab), KeyAction::Mark);
```

and remove `gdk::Key::Tab` from the `for key in [...]` list of keys that are `Ignore`. Rename the test to `on_the_project_list_only_the_arrows_tab_enter_and_escape_are_the_panels`.

In `src/panel/projects.rs`'s `mod tests`, add:

```rust
    /// Tab marks the highlighted row and moves down, as fzf -m does, and a
    /// second Tab on a marked row unmarks it.
    #[test]
    fn tab_marks_the_highlighted_row_and_moves_down() {
        let p = projects(&["alpha", "beta"], &["convo"]);
        let mut list = opening(&p);
        assert!(list.mark());
        assert!(list.is_marked(&Row::Folder("alpha".into())));
        assert_eq!(list.at(), 1);
        assert!(list.step(false));
        assert!(list.mark());
        assert!(!list.is_marked(&Row::Folder("alpha".into())));
    }

    /// Enter with marks opens every marked row in list order, not the
    /// highlighted one; marks outlive narrowing and Escape's clear.
    #[test]
    fn a_pick_with_marks_opens_every_marked_row_in_list_order() {
        let p = projects(&["alpha", "beta"], &["convo"]);
        let mut list = opening(&p);
        assert!(list.narrow("convo", &substring));
        assert!(list.mark());
        assert_eq!(list.escape(), Escaped::Cleared);
        assert!(list.mark());
        assert_eq!(
            list.pick(1, &p),
            Picked::Spawn(project::open_args(&["alpha".into(), "convo".into()]))
        );
    }

    /// Move to workspace takes a task to one place: no marks there.
    #[test]
    fn moves_list_does_not_mark() {
        let mut list = moving(&["x", "y"]);
        assert!(!list.mark());
        assert_eq!(list.at(), 0);
        assert!(!list.is_marked(&Row::Folder("x".into())));
    }

    /// A marked row reads with a check where its icon was.
    #[test]
    fn a_marked_row_shows_a_check_in_place_of_its_icon() {
        assert_eq!(ProjectList::label(&Row::Folder("alpha".into()), true), "\u{f00c}  alpha");
        assert_eq!(ProjectList::label(&Row::Repo("convo".into()), false), "\u{f09b}  convo");
    }
```

Fix every existing call of `ProjectList::label(row)` in the tests to `ProjectList::label(row, false)` (`grep -n "label(" src/panel/projects.rs`).

In `src/panel/state.rs`'s `mod tests`, after `enter_opens_the_highlighted_row_and_gives_the_keyboard_back`, add:

```rust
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
```

(`key`, `opening` and `moving_a` are the existing test helpers in that module; `key` returns `Vec<Effect>`, panicking if the panel did not take the key.)

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --lib panel:: 2>&1 | tail -20`
Expected: compile errors: no `KeyAction::Mark`, no `ProjectList::mark`, `label` takes one argument.

- [ ] **Step 3: Map Tab to Mark**

In `src/panel/keys.rs`, add to `enum KeyAction`, after `Enter`:

```rust
    /// Tab on Mod+Alt+W's project list: mark the highlighted row, or unmark
    /// it, to open with the others marked.
    Mark,
```

In `project_key_action`, add `gdk::Key::Tab => KeyAction::Mark,` before the `_ =>` arm. Update its doc comment's first sentence to: `Up and Down walk the rows, Tab marks one, Enter picks one and Escape clears the text or goes back;`.

- [ ] **Step 4: Keep marks on the list**

In `src/panel/projects.rs`:

Add a field to `ProjectList`, after `at`:

```rust
    /// The rows Tab marked, which a pick opens together. Kept through
    /// narrowing and Escape's clear, so a mark made under one search stays
    /// under the next.
    marked: Vec<Row>,
```

and `marked: Vec::new()` in `ProjectList::new`.

Add after `step`:

```rust
    /// Tab: mark the highlighted row, or unmark it, and move down, as fzf -m
    /// does. Only on the open list, since a task moves to one place. False
    /// when nothing changed.
    pub fn mark(&mut self) -> bool {
        if self.purpose != Purpose::Open {
            return false;
        }
        let Some(row) = self.shown.get(self.at).cloned() else { return false };
        match self.marked.iter().position(|r| *r == row) {
            Some(i) => {
                self.marked.remove(i);
            }
            None => self.marked.push(row),
        }
        self.at = super::keys::step(self.at, self.shown.len(), true);
        true
    }

    /// Whether Tab marked `row`.
    pub fn is_marked(&self, row: &Row) -> bool {
        self.marked.contains(row)
    }
```

At the top of `pick`, before `let Some(name) = …`, add:

```rust
        // Marks win over the row at `at`: Enter or a click opens them all.
        if !self.marked.is_empty() {
            let names: Vec<String> =
                self.rows.iter().filter(|r| self.marked.contains(r)).map(|r| r.name().to_string()).collect();
            return Picked::Spawn(project::open_args(&names));
        }
```

(Only the open list can hold marks, because `mark` refuses on Move.) Add to `pick`'s doc comment: `With rows marked, every marked row, in list order.`

Replace `label` with:

```rust
    /// A row as its card reads: the icon, then the name, a check in place of
    /// the icon when Tab marked it. The two spaces are the gap a task card
    /// leaves after its icon.
    pub fn label(row: &Row, marked: bool) -> String {
        let icon = match row {
            _ if marked => CHECK_ICON,
            Row::Repo(_) => GITHUB_ICON,
            Row::Folder(_) => FOLDER_ICON,
        };
        format!("{icon}  {}", row.name())
    }
```

and add beside `GITHUB_ICON`:

```rust
/// A marked row's icon: Font Awesome's check, in place of the folder or
/// GitHub mark.
const CHECK_ICON: &str = "\u{f00c}";
```

Change `OPEN_KEYS` to:

```rust
pub const OPEN_KEYS: &str = "Type to filter · Up, Down: pick · Tab: mark · Enter: open · Esc: clear, then close";
```

- [ ] **Step 5: Handle Mark in the panel state**

In `src/panel/state.rs`, `on_action`:

- In the `Mode::Projects { .. } => match action {` arm, add before `_ => None,`:

```rust
                // Tab is the panel's here, not the field's: it marks on the
                // open list and does nothing on Move's.
                KeyAction::Mark => Some(if self.projects_mut().is_some_and(ProjectList::mark) {
                    vec![Effect::Render]
                } else {
                    Vec::new()
                }),
```

- In the armed-Clear-all arm, add `| KeyAction::Mark` to the list ending `KeyAction::Ignore => Vec::new(),`.
- In the `Mode::Tasks` arm, change `KeyAction::Enter | KeyAction::Ignore => return None,` to `KeyAction::Enter | KeyAction::Ignore | KeyAction::Mark => return None,`. The cards never get Mark: `key_action` keeps Tab as `NextSlot`.

Update the comment above the `Mode::Projects` arm to: `// The project list's: Up and Down walk it, Tab marks a row, Enter picks the folder (or every marked one), Escape clears the text, then goes back to the cards. Every other key is typing, for the text field.`

- [ ] **Step 6: Draw marked rows**

In `src/panel/surface.rs`'s `draw_projects`, replace the loop body's `row_card` call with:

```rust
            let marked = list.is_marked(row);
            let card = self.row_card(
                at,
                &ProjectList::label(row, marked),
                None,
                marked.then_some("marked"),
                PanelState::on_folder,
            );
```

In `src/panel/style.rs`, add with the other colour constants:

```rust
/// A row Tab marked on the project list: the active task's green, faint, so
/// the highlight's darker fill still reads over it.
pub const MARKED_BACKGROUND: &str = "rgba(140, 210, 131, 0.18)";
```

In the CSS string, add right **before** the `.task-panel .task-card:focus-within,` line (so the highlight's rule, coming later, wins on a row that is both):

```
/* A row Tab marked on the project list, tinted as well as checked. */
.task-panel .task-card.marked {{ background-color: {MARKED_BACKGROUND}; }}
```

- [ ] **Step 7: Run the tests**

Run: `cargo test --lib panel:: 2>&1 | tail -5`
Expected: all pass, including the five new tests. If a test elsewhere compares the footer to the old `OPEN_KEYS` text literally, it should already go through the constant (`state.rs` around line 3080 does). Fix any literal copy.

- [ ] **Step 8: Update README.md and CONTEXT.md**

In `README.md`'s "`Mod+Alt+W`, the project list" bullets, after the line `- Type to narrow it.`, add:

```
- Tab marks a project, and Enter then opens every marked one, each on its own workspace.
```

In `CONTEXT.md`'s **Project list** entry, after the sentence ending `cloning a repo first.` (the one about Mod+Alt+W), add:

```
On that list Tab marks the highlighted row, shown with a check and a tint, and
moves down; Enter or a click then opens every marked row in turn.
```

Re-wrap that paragraph to the file's width (lines up to 76 characters).

- [ ] **Step 9: Run the whole suite and commit**

Run: `cargo test 2>&1 | tail -5` and `cargo clippy --all-targets 2>&1 | grep -A5 "src/panel/" | head -20`
Expected: tests pass and there are no new warnings in `src/panel/`.

```bash
git add src/panel/keys.rs src/panel/projects.rs src/panel/state.rs src/panel/surface.rs src/panel/style.rs README.md CONTEXT.md
git commit -m "feat(panel): mark projects with Tab and open them all with Enter

On Mod+Alt+W's project list Tab marks or unmarks the highlighted row,
shown with a check and a tint, and moves down, as fzf -m does. Enter or
a click with marks opens every marked project in one project open.
Space stays typing, and Move to workspace ignores Tab.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

- [ ] **Step 10: Check it by hand (Done when)**

With the branch's build installed, press Mod+Alt+W, Tab two rows and check each shows the check and the tint, with the highlight moving down. Press Enter: each project opens on its own workspace with its terminal and editor on it, and you end on the last one. Open a card's Move to workspace and press Tab: nothing happens.
