# Sort the Project List by Last Worked On Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The project list (Mod+Alt+W, and a card's Move to workspace) shows the `~/Projects` folders most recently worked on first, not alphabetically.

**Architecture:** One change in `src/project.rs`'s `folders_in`: read each folder's last-worked-on time from plain file metadata and sort newest first, then by name. `project::list()` feeds both `Projects::rows` (Mod+Alt+W) and `move_destinations`, so both get the new order with no other code change. The GitHub repos keep `gh`'s order and stay after the folders.

**Tech Stack:** Rust 2021, std only (`std::fs::metadata`, `std::fs::File::set_modified` in the test, stable since 1.75; the toolchain is 1.95).

**Spec:** Taskwarrior task `534fce48-2a24-4756-a8bc-ef0a550766ae` (its description and notes); read it with `task rc.json.array=on 534fce48-2a24-4756-a8bc-ef0a550766ae export`.

## Global Constraints

- A folder's last-worked-on time is the newest mtime of the folder, its `.git/index` and its `.git/logs/HEAD`, read as plain file metadata with no git process; a folder without them uses its own mtime.
- Move to workspace gets the same order, since it shares `project::list()` with the project list.
- Equal or unreadable times fall back to name order, so the list stays stable.
- Out of scope: changing fzf's ranking once text is typed; reordering the GitHub repos; recency from niri workspace focus or Taskwarrior activity.
- Commits are Conventional Commits; this task's type is `feat`.

## What already holds, and needs no change

- `Projects::rows` chains `local` then `remote` in their stored order (`src/project.rs`, `fn rows`), so new folder order shows as-is.
- `github::remote_only` filters with `local.contains`, not a binary search, so it does not depend on `local` being sorted.
- `move_destinations` filters and keeps order.
- Typed text is ranked by fzf in the panel (`src/panel/`), which this plan does not touch.
- No e2e test (`tests/e2e-panel.sh`, `tests/e2e-tag.sh`) depends on folder order.

---

### Task 1: Sort folders by last worked on, and say so in the docs

**Files:**
- Modify: `src/project.rs` — `folders_in` (around line 248), a new private `last_worked_on` beside it, the doc comments that say "sorted" (on `Projects::local` around line 91, on `list` around line 237, on `folders_in` around line 248), and the test `folders_are_sorted_dirs_without_dotfiles` (around line 324).
- Modify: `CONTEXT.md` — the **Project list** entry (around line 231).
- Modify: `README.md` — the "`Mod+Alt+W`, the project list" bullets (around line 31).

**Interfaces:**
- Consumes: nothing new.
- Produces: `folders_in(dir: &Path) -> Result<Vec<String>>` keeps its signature; only its order changes. New private `fn last_worked_on(dir: &std::path::Path) -> Option<std::time::SystemTime>`.

- [ ] **Step 1: Replace the order test with one that sets mtimes**

In `src/project.rs`'s `mod tests`, replace the whole `folders_are_sorted_dirs_without_dotfiles` test with:

```rust
    /// Set `path`'s mtime to `secs` after the epoch. A directory opens as a
    /// `File` on Linux, so this works for folders too.
    fn set_mtime(path: &std::path::Path, secs: u64) {
        std::fs::File::open(path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    }

    /// Newest worked-on first, by the newest of the folder, its `.git/index`
    /// and its `.git/logs/HEAD`; equal times in name order; dotfiles and
    /// plain files left out.
    #[test]
    fn folders_come_most_recently_worked_on_first() {
        let dir = std::env::temp_dir().join(format!("niritasks-projects-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        for d in ["zulu/.git/logs", "beta", "gamma", "delta", ".hidden"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        std::fs::write(dir.join("zulu/.git/index"), "").unwrap();
        std::fs::write(dir.join("zulu/.git/logs/HEAD"), "").unwrap();
        std::fs::write(dir.join("file"), "").unwrap();

        // Set every time after creating everything: making a child bumps its
        // parent's mtime.
        set_mtime(&dir.join("zulu/.git/index"), 1_000);
        set_mtime(&dir.join("zulu/.git/logs/HEAD"), 4_000); // a commit: newest of all
        set_mtime(&dir.join("zulu"), 1_000);
        set_mtime(&dir.join("beta"), 3_000);
        set_mtime(&dir.join("gamma"), 2_000);
        set_mtime(&dir.join("delta"), 2_000); // ties with gamma: name order
        set_mtime(&dir.join(".hidden"), 9_000);

        assert_eq!(folders_in(&dir).unwrap(), vec!["zulu", "beta", "delta", "gamma"]);
        std::fs::remove_dir_all(&dir).ok();
    }
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test --lib project::tests::folders_come_most_recently_worked_on_first`
Expected: FAIL with `left: ["beta", "delta", "gamma", "zulu"]`, `right: ["zulu", "beta", "delta", "gamma"]` (today's order is alphabetical).

- [ ] **Step 3: Implement the order**

In `src/project.rs`, replace `folders_in` and its doc comment with:

```rust
/// The folders in `dir`, most recently worked on first, dotfiles left out.
/// Split from [`list`] so it is tested on a scratch directory, not the real
/// `~/Projects`.
///
/// Equal or unreadable times fall back to name order, so the list is stable
/// from one opening to the next.
fn folders_in(dir: &std::path::Path) -> Result<Vec<String>> {
    anyhow::ensure!(dir.is_dir(), "No {} folder found.", dir.display());
    let mut folders: Vec<(Option<std::time::SystemTime>, String)> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .map(|n| (last_worked_on(&dir.join(&n)), n))
        .collect();
    // Newest first; None sorts below every time, so unreadable folders go last.
    folders.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Ok(folders.into_iter().map(|(_, n)| n).collect())
}

/// When `dir` was last worked on: the newest mtime of the folder, its
/// `.git/index` (staging) and its `.git/logs/HEAD` (commits, checkouts).
/// Plain metadata, no git process, so opening the list stays instant. A
/// folder that is not a repo, or a worktree whose `.git` is a file, has only
/// its own mtime.
fn last_worked_on(dir: &std::path::Path) -> Option<std::time::SystemTime> {
    [dir.to_path_buf(), dir.join(".git/index"), dir.join(".git/logs/HEAD")]
        .iter()
        .filter_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
        .max()
}
```

Then fix the two other doc comments that still say "sorted":

- On `Projects::local`: `/// Its folders, sorted, dotfiles left out.` → `/// Its folders, most recently worked on first, dotfiles left out.`
- On `list`: `/// \`~/Projects\` and the folders in it, sorted, dotfiles left out.` → `/// \`~/Projects\` and the folders in it, most recently worked on first,` then `/// dotfiles left out.` on the next line (keep the rest of that comment).

- [ ] **Step 4: Run the tests**

Run: `cargo test --lib project::`
Expected: PASS, including `folders_come_most_recently_worked_on_first` and `a_missing_projects_folder_is_an_error`.

- [ ] **Step 5: Update CONTEXT.md and README.md**

In `CONTEXT.md`'s **Project list** entry, replace:

```
card. Mod+Alt+W lists every folder and then the GitHub repos not cloned
yet, and opens the one picked on its own named workspace, cloning a repo
first.
```

with:

```
card. Both list the folders most recently worked on first: the newest
mtime of the folder, its `.git/index` and its `.git/logs/HEAD`, ties in
name order. Mod+Alt+W lists every folder and then the GitHub repos not
cloned yet, and opens the one picked on its own named workspace, cloning a
repo first.
```

In `README.md`, replace:

```
- It lists the `~/Projects` folders, then your GitHub repos not cloned yet.
```

with:

```
- It lists the `~/Projects` folders, most recently worked on first, then your GitHub repos not cloned yet.
```

- [ ] **Step 6: Run the whole suite**

Run: `cargo test`
Expected: all pass. Also `cargo clippy --all-targets` shows no new warnings in `src/project.rs`.

- [ ] **Step 7: Commit**

```bash
git add src/project.rs CONTEXT.md README.md
git commit -m "feat(project): list folders most recently worked on first

The project list and Move to workspace showed ~/Projects folders in
name order. Order them by the newest mtime of the folder, its
.git/index and its .git/logs/HEAD instead, read as plain metadata so
no git process runs; ties and unreadable times fall back to name order.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

- [ ] **Step 8: Check it by hand (Done when)**

With the branch's build installed, open Mod+Alt+W with nothing typed: the folders show newest first. Make a commit in a project lower down, close and reopen the list: that project is at the top. Type a few letters: rows still rank by fzf.
