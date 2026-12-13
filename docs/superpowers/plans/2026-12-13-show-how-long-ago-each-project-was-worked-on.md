# Show How Long Ago Each Project Was Worked On Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Each folder row in the project list shows how long ago the folder was last worked on (`5m`, `3h`, `2d`, `4w`), right-aligned and dimmed at the end of the name's line, like a task card's age.

**Architecture:** `folders_in` in `src/project.rs` already reads each folder's last-worked-on time to sort; it now also returns those times as a name → Unix-seconds map, which `Projects` carries next to `local` (unchanged `Vec<String>`). `Projects::age(row, now)` turns a Folder row's time into the card's age text through a new `task::ago(secs)` that `task::age` also calls, so there is one formatter. `draw_projects` in `src/panel/surface.rs` already gets the loaded `Projects` in `Mode::Projects { list, loaded }`; it passes each row's age to `row_card`, which already lays out the right-aligned, dimmed `card-age` label.

**Tech Stack:** Rust 2021, std only (`std::collections::HashMap`, `std::time`), GTK4 via the existing `row_card`.

**Spec:** Taskwarrior task `f0fad051-e3ce-434e-9d17-0f11c294ab9c` (its description and notes); read it with `task rc.json.array=on f0fad051-e3ce-434e-9d17-0f11c294ab9c export`.

## Global Constraints

- Use the task card's format and wording from `task::age`: `5m`, `3h`, `2d`, `4w`, rounded down; a time ahead of the clock reads `0m`. One formatter: `age` calls the new seconds helper.
- Keep `Projects.local` as `Vec<String>`; carry the times beside it as a name → seconds map with a lookup.
- A folder with no readable time shows no age.
- Both lists `draw_projects` draws get ages: Mod+Alt+W's open list and a card's Move to workspace. A marked row keeps its age.
- Out of scope: GitHub repo rows (no age), and ticking ages forward while the list stays open.
- Commits are Conventional Commits; this task's type is `feat`.

## What already holds, and needs no change

- `row_card(at, label, age: Option<&str>, class, on_click)` in `src/panel/surface.rs` already draws `age` as the right-aligned, dimmed `card-age` label; `draw_goto` uses it the same way.
- `Mode::Projects { list, loaded: Projects }` (`src/panel/state.rs:158`) holds the `Projects` both lists were built from: `open_projects` and `show_projects` both store it. So `draw_projects` needs no new state, only the `loaded` it is already handed.
- The marked state changes only the label's icon and the `marked` class, not the age argument, so a marked row keeps its age for free.

---

### Task 1: One age formatter, from seconds

**Files:**
- Modify: `src/task.rs` — `pub fn age` (around line 329) and a new `pub fn ago` beside it; a test in its `tests` module next to `ages_cut_over_at_whole_units` (around line 1545).

**Interfaces:**
- Consumes: nothing.
- Produces: `pub fn ago(secs: i64) -> String` in `crate::task` — how long `secs` seconds is as a card age; negative reads `0m`. `age(stamp, now)` keeps its signature and behaviour.

- [ ] **Step 1: Write the failing test**

Add to `src/task.rs`'s `tests` module, after `a_stamp_from_the_future_is_just_added`:

```rust
    /// Seconds read as a card's age, by the same cut-overs as `age`; a time
    /// ahead of the clock is just now.
    #[test]
    fn seconds_read_as_a_card_age() {
        assert_eq!(ago(0), "0m");
        assert_eq!(ago(3_600), "1h");
        assert_eq!(ago(2 * 86_400), "2d");
        assert_eq!(ago(8 * 86_400), "1w");
        assert_eq!(ago(-30), "0m");
    }
```

- [ ] **Step 2: Run it to make sure it fails**

Run: `cargo test --lib task::tests::seconds_read_as_a_card_age`
Expected: FAIL to compile, "cannot find function `ago`".

- [ ] **Step 3: Split the formatter out of `age`**

Replace `pub fn age` in `src/task.rs` with:

```rust
pub fn age(stamp: &str, now: i64) -> Option<String> {
    Some(ago(now - stamp_secs(stamp)?))
}

/// `secs` seconds as a card shows an age: `5m`, `3h`, `2d` or `4w`, rounded
/// down. Negative, a time ahead of the clock, is `0m`. [`age`] and the
/// project list's folder ages both read through it.
pub fn ago(secs: i64) -> String {
    let (n, unit) = match secs.max(0) {
        s if s < HOUR => (s / MINUTE, 'm'),
        s if s < DAY => (s / HOUR, 'h'),
        s if s < WEEK => (s / DAY, 'd'),
        s => (s / WEEK, 'w'),
    };
    format!("{n}{unit}")
}
```

Keep `age`'s existing doc comment above it unchanged.

- [ ] **Step 4: Run the task tests**

Run: `cargo test --lib task::tests`
Expected: PASS, including `ages_cut_over_at_whole_units`, `a_stamp_from_the_future_is_just_added`, `a_stamp_of_another_shape_has_no_age` and the new test.

- [ ] **Step 5: Commit**

```bash
git add src/task.rs
git commit -m "refactor(task): split the age formatter out to read seconds"
```

---

### Task 2: Keep each folder's time on `Projects`

**Files:**
- Modify: `src/project.rs` — `Projects` struct (around line 88), `Projects::load` (around line 137), a new `Projects::age` method, `list` (around line 294), `folders_in` (around line 306), `last_worked_on` (around line 325), the test `folders_come_most_recently_worked_on_first` (around line 414), the test helper `projects_of` (around line 562), and a new test after `rows_are_folders_then_uncloned_repos`.
- Modify: `src/panel/projects.rs` — test helper `projects` (around line 297).
- Modify: `src/main.rs:524` — the `project::list()` destructure.

**Interfaces:**
- Consumes: `crate::task::ago(secs: i64) -> String` from Task 1.
- Produces:
  - `Projects.worked: std::collections::HashMap<String, i64>` — each folder's last-worked-on time in Unix seconds; a folder with no readable time is absent.
  - `Projects::age(&self, row: &Row, now: i64) -> Option<String>` — a Folder row's age against `now` (Unix seconds); `None` for a Repo row or a folder with no time.
  - `project::list() -> Result<(std::path::PathBuf, Vec<String>, std::collections::HashMap<String, i64>)>`.
  - private `folders_in(dir) -> Result<(Vec<String>, HashMap<String, i64>)>` and `last_worked_on(dir) -> Option<i64>`.

- [ ] **Step 1: Write the failing tests**

In `src/project.rs`'s `tests` module, change the end of `folders_come_most_recently_worked_on_first` from

```rust
        assert_eq!(folders_in(&dir).unwrap(), vec!["zulu", "beta", "delta", "gamma"]);
```

to

```rust
        let (names, worked) = folders_in(&dir).unwrap();
        assert_eq!(names, vec!["zulu", "beta", "delta", "gamma"]);
        // The time each sorted by, kept for its age: zulu's commit, not its folder.
        assert_eq!(worked.get("zulu"), Some(&4_000));
        assert_eq!(worked.get("beta"), Some(&3_000));
        assert!(!worked.contains_key(".hidden"));
```

and update the doc comment above that test to end "…plain files left out; each folder's time kept".

Add `worked: Default::default(),` to the `Projects { … }` literal in `projects_of` (`src/project.rs`) and in `projects` (`src/panel/projects.rs`).

Add after `rows_are_folders_then_uncloned_repos`:

```rust
    /// A folder row reads its time as a card age; a folder with no readable
    /// time, and a repo, show none.
    #[test]
    fn a_folder_row_has_an_age_and_a_repo_none() {
        let mut p = projects_of(&["alpha", "beta"], &["convo"]);
        p.worked.insert("alpha".into(), 1_000);
        let now = 1_000 + 3 * 3_600;
        assert_eq!(p.age(&Row::Folder("alpha".into()), now).as_deref(), Some("3h"));
        assert_eq!(p.age(&Row::Folder("beta".into()), now), None);
        assert_eq!(p.age(&Row::Repo("convo".into()), now), None);
    }
```

- [ ] **Step 2: Run them to make sure they fail**

Run: `cargo test --lib project::`
Expected: FAIL to compile — no field `worked` on `Projects`, no method `age`, `folders_in` returns a `Vec`.

- [ ] **Step 3: Implement**

In `src/project.rs`, `last_worked_on` returns Unix seconds (a time before 1970 counts as unreadable; `None` still sorts below every time):

```rust
fn last_worked_on(dir: &std::path::Path) -> Option<i64> {
    [dir.to_path_buf(), dir.join(".git/index"), dir.join(".git/logs/HEAD")]
        .iter()
        .filter_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
        .max()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs() as i64)
}
```

Add to its doc comment: "In Unix seconds, for the list's ages."

`folders_in` keeps the times it sorted by:

```rust
fn folders_in(dir: &std::path::Path) -> Result<(Vec<String>, HashMap<String, i64>)> {
    anyhow::ensure!(dir.is_dir(), "No {} folder found.", dir.display());
    let mut folders: Vec<(Option<i64>, String)> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .map(|n| (last_worked_on(&dir.join(&n)), n))
        .collect();
    // Newest first; None sorts below every time, so unreadable folders go last.
    folders.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let worked = folders.iter().filter_map(|(t, n)| Some((n.clone(), (*t)?))).collect();
    Ok((folders.into_iter().map(|(_, n)| n).collect(), worked))
}
```

Add `use std::collections::HashMap;` beside `use anyhow::{Context, Result};` at the top of `src/project.rs`, and to `folders_in`'s doc comment: "With each folder's last-worked-on time, for its age."

`list`:

```rust
pub fn list() -> Result<(std::path::PathBuf, Vec<String>, HashMap<String, i64>)> {
    let dir = crate::dirs::Dirs::from_env()?.projects();
    let (names, worked) = folders_in(&dir)?;
    Ok((dir, names, worked))
}
```

and add "and when each was last worked on" to its first doc line.

`Projects` gets the field, after `remote`:

```rust
    /// When each folder in `local` was last worked on, in Unix seconds, for
    /// its age on the list. A folder with no readable time is not here.
    pub worked: HashMap<String, i64>,
```

`Projects::load`:

```rust
        let (dir, local, worked) = list()?;
        …
        Ok(Projects { dir, local, remote, worked })
```

`Projects::age`, after `rows`:

```rust
    /// How long ago `row` was worked on, as a task card shows its age, from
    /// `now` in Unix seconds. A repo row, or a folder with no readable time,
    /// has none.
    pub fn age(&self, row: &Row, now: i64) -> Option<String> {
        match row {
            Row::Folder(name) => Some(crate::task::ago(now - self.worked.get(name)?)),
            Row::Repo(_) => None,
        }
    }
```

In `src/main.rs:524`, change `let (_, names) = project::list()?;` to `let (_, names, _) = project::list()?;`.

- [ ] **Step 4: Run the tests**

Run: `cargo test --lib project::` then `cargo test --lib panel::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/project.rs src/panel/projects.rs src/main.rs
git commit -m "feat(project): keep when each folder was last worked on"
```

---

### Task 3: Draw the age on each folder row

**Files:**
- Modify: `src/panel/surface.rs` — `draw_projects` (around line 1028) and its call in the draw `match` (around line 968).
- Modify: `CONTEXT.md` — the **Project list** entry (around line 231).
- Modify: `README.md` — the "`Mod+Alt+W`, the project list" bullet (line 31).

**Interfaces:**
- Consumes: `Projects::age(&self, row: &Row, now: i64) -> Option<String>` from Task 2; `crate::task::now_secs() -> i64`. `surface.rs` does not import `Projects` yet: add `use crate::project::Projects;` beside `use super::projects::ProjectList;` (line 179).
- Produces: nothing new for other code.

This is GTK drawing with no unit-test seam; `draw_goto` beside it passes ages the same way. It is checked by building, by every suite in the container (`tests/container.sh`), and by looking at the panel.

- [ ] **Step 1: Pass `loaded` to `draw_projects`**

In the draw `match`, change

```rust
            Mode::Projects { list, .. } => self.draw_projects(list, hint.as_deref()),
```

to

```rust
            Mode::Projects { list, loaded } => self.draw_projects(list, loaded, hint.as_deref()),
```

- [ ] **Step 2: Give each row its age**

Change `draw_projects` to:

```rust
    fn draw_projects(self: &Rc<Self>, list: &ProjectList, loaded: &Projects, hint: Option<&str>) {
        self.clear_column();
        self.cards.borrow_mut().clear();
        self.column.append(&empty_line(&list.title()));
        let mut folders = Vec::new();
        let now = crate::task::now_secs();
        for (at, row) in list.shown().iter().enumerate() {
            let marked = list.is_marked(row);
            let age = loaded.age(row, now);
            let card = self.row_card(
                at,
                &ProjectList::label(row, marked),
                age.as_deref(),
                marked.then_some("marked"),
                PanelState::on_folder,
            );
            self.column.append(&card.0);
            folders.push(card);
        }
        *self.folders.borrow_mut() = folders;
        if let Some(text) = hint {
            self.column.append(&empty_line(text));
        }
    }
```

Add to its doc comment (or write one if it has none): "Each folder row shows how long ago it was worked on, as a task card shows its age."

- [ ] **Step 3: Build**

Run: `cargo build`
Expected: builds with no warnings about `loaded` or `Projects`.

- [ ] **Step 4: Update the docs**

In `CONTEXT.md`'s **Project list** entry, after "…its `.git/logs/HEAD`, ties in name order." insert:

```
Each folder row shows how long ago it was worked on, right-aligned and
dimmed, in a task card's age format (`5m`, `3h`, `2d`, `4w`); a marked row
keeps it, and a folder with no readable time and a GitHub repo show none.
The ages are read when the list opens and do not tick on while it stays.
```

(Rewrap the paragraph to the file's width.)

In `README.md` line 31, change the bullet to:

```
- It lists the `~/Projects` folders, most recently worked on first, each with how long ago (`3h`, `2d`), then your GitHub repos not cloned yet.
```

- [ ] **Step 5: Run every suite**

Run: `bash tests/container.sh`
Expected: exit 0; every suite that ran says PASS. It runs `tests/all.sh` in Docker against this checkout, uncommitted edits included, on a desktop of its own (about 8 minutes; the log is `target/container-tests/latest.log`). Do not run `tests/all.sh` or the e2e scripts directly on the desktop: they nest their niris on the user's own niri and borrow its workspaces. If Docker is unavailable, report that rather than falling back to a local run.

- [ ] **Step 6: Look at it**

Once the branch is installed, open the project list (Mod+Alt+W, or `niritasks project open`) and check: the top folder (this repo, just committed to) reads e.g. `niri-tasks … 0m` with the age right-aligned and dimmed; repo rows show no age; Tab-marking a row keeps its age; a card's Move to workspace list shows ages too.

- [ ] **Step 7: Commit**

```bash
git add src/panel/surface.rs CONTEXT.md README.md
git commit -m "feat(panel): show how long ago each project was worked on"
```
