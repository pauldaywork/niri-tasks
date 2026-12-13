//! Project folders: the `~/Projects` list and the uncloned repos offered
//! beside it, its name normalisation, opening one on its own workspace with
//! its programs started, the list a task can move to, and moving it.
//!
//! A name typed on the project list that matches no folder becomes a
//! directory name, so it is normalised and then guarded. The re-check after
//! normalisation matters: typing "my project" may well have just become an
//! existing "my-project", in which case the list should open that rather than
//! fail to create it.

use anyhow::{Context, Result};
use std::collections::HashMap;

/// What to do with a name typed on the project list.
#[derive(Debug, PartialEq, Eq)]
pub enum Resolved {
    /// Matches a folder that already exists — open it.
    Existing(String),
    /// A new name, already normalised and validated — create it.
    Create(String),
    /// Nothing usable was typed.
    Nothing,
    /// Normalised into something that must not become a directory.
    Rejected(String),
}

/// Runs of whitespace become a single dash, so new folders never carry spaces
/// and stay painless to type at a shell prompt.
pub fn normalize(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Resolve a typed name against the list of existing project folders.
pub fn resolve(typed: &str, existing: &[String]) -> Resolved {
    let trimmed = typed.trim();
    if trimmed.is_empty() {
        return Resolved::Nothing;
    }

    // An exact match on what was typed is opened as-is, before any rewriting —
    // a folder that genuinely contains a space is still selectable.
    if existing.iter().any(|p| p == trimmed) {
        return Resolved::Existing(trimmed.to_string());
    }

    let normalized = normalize(trimmed);
    if normalized.is_empty() {
        return Resolved::Nothing;
    }

    // Re-check after normalising: "my project" may already exist as "my-project".
    if existing.contains(&normalized) {
        return Resolved::Existing(normalized);
    }

    // Guard the cases that would write outside ~/Projects, or make a folder the
    // list can never show again (it leaves dotfiles out).
    if normalized.contains('/') {
        return Resolved::Rejected(format!("Project name can't contain '/': {normalized}"));
    }
    if normalized.starts_with('.') {
        return Resolved::Rejected(format!("Project name can't start with '.': {normalized}"));
    }

    Resolved::Create(normalized)
}

/// The project folders offered as destinations when moving a task off this
/// workspace.
///
/// Every folder except the one the task is already on — a move to where it
/// already lives is not a move, and listing it only invites picking it. The
/// comparison is on the folded tag, not the folder name, because the tag is
/// what the task actually carries: the folder `niri-tasks` and the tag
/// `niri_tasks` are the same place.
pub fn move_destinations(names: &[String], current_tag: &str) -> Vec<String> {
    names
        .iter()
        .filter(|n| crate::tag::workspace_tag(n) != current_tag)
        .cloned()
        .collect()
}

/// The projects a name can mean, read once per use: the `~/Projects`
/// folders, and the account's GitHub repos not cloned yet, from the cache
/// `project open` refreshes. One value, so the panel's list, its hint and
/// `project open` all read the same two lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projects {
    /// `~/Projects`.
    pub dir: std::path::PathBuf,
    /// Its folders, most recently worked on first, dotfiles left out.
    pub local: Vec<String>,
    /// The repos worth offering: not a folder already, not a dotfile, in
    /// `gh`'s most-recently-pushed order.
    pub remote: Vec<String>,
    /// When each folder in `local` was last worked on, in Unix seconds, for
    /// its age on the list. A folder with no readable time is not here.
    pub worked: HashMap<String, i64>,
}

/// One row of the project list: a folder in `~/Projects`, or a GitHub repo
/// not cloned yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// A folder in `~/Projects`.
    Folder(String),
    /// A GitHub repo not cloned yet.
    Repo(String),
}

impl Row {
    /// The name a pick spawns, bare: `project open` tells a repo from a
    /// folder by [`Projects::choice`], not by how the row read.
    pub fn name(&self) -> &str {
        match self {
            Row::Folder(name) | Row::Repo(name) => name,
        }
    }
}

/// What `project open` does with a name, and so what Enter on the project
/// list will do with what is typed: one decision for the hint and the act.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// A folder that exists: open its workspace.
    Open(String),
    /// A new name, normalised and allowed: make the folder, then open it.
    Create(String),
    /// A GitHub repo not cloned yet: clone it, then open it.
    Clone(String),
    /// Normalised into something that must not become a directory.
    Rejected(String),
    /// Nothing usable was typed.
    Nothing,
}

impl Projects {
    /// Read `~/Projects` and the GitHub cache. The cache missing is an empty
    /// repo list, never an error: the list works without GitHub.
    pub fn load() -> Result<Projects> {
        let (dir, local, worked) = list()?;
        let cached = crate::github::cache_path()
            .map(|cache| crate::github::read_cache(&cache))
            .unwrap_or_default();
        let remote = crate::github::remote_only(&cached, &local);
        Ok(Projects { dir, local, remote, worked })
    }

    /// How long ago `row` was worked on, as a task card shows its age, from
    /// `now` in Unix seconds. A repo row, or a folder with no readable time,
    /// has none.
    pub fn age(&self, row: &Row, now: i64) -> Option<String> {
        match row {
            Row::Folder(name) => Some(crate::task::ago(now - self.worked.get(name)?)),
            Row::Repo(_) => None,
        }
    }

    /// The project list Mod+Alt+W shows: the folders, then the repos.
    pub fn rows(&self) -> Vec<Row> {
        self.local
            .iter()
            .cloned()
            .map(Row::Folder)
            .chain(self.remote.iter().cloned().map(Row::Repo))
            .collect()
    }

    /// The folders a task on `current_tag` can move to: every folder but the
    /// one it is on. Never a repo: a repo is not a workspace until it is
    /// cloned.
    pub fn move_destinations(&self, current_tag: &str) -> Vec<Row> {
        move_destinations(&self.local, current_tag).into_iter().map(Row::Folder).collect()
    }

    /// What `typed` means, a picked row's name or text: [`resolve`] against
    /// the folders, then a creatable name that is one of the repos clones
    /// instead, because an empty folder shadowing your own repo is never
    /// what you want.
    pub fn choice(&self, typed: &str) -> Choice {
        match resolve(typed, &self.local) {
            Resolved::Existing(name) => Choice::Open(name),
            Resolved::Create(name) if self.remote.contains(&name) => Choice::Clone(name),
            Resolved::Create(name) => Choice::Create(name),
            Resolved::Nothing => Choice::Nothing,
            Resolved::Rejected(why) => Choice::Rejected(why),
        }
    }

    /// Open what `choice` names: make the folder or clone the repo first,
    /// then back to the project's workspace if it has one, else the last
    /// workspace on the focused output, named for it, with its programs
    /// started. Nothing for [`Choice::Nothing`]; [`Choice::Rejected`] is the
    /// error it carries. With `settle`, it waits for the programs it started
    /// to show their windows, so the next project opened cannot take them.
    pub fn open(&self, choice: Choice, settle: bool) -> Result<()> {
        let name = match choice {
            Choice::Nothing => return Ok(()),
            Choice::Rejected(why) => anyhow::bail!(why),
            Choice::Open(name) => name,
            Choice::Create(name) => {
                std::fs::create_dir(self.dir.join(&name))
                    .with_context(|| format!("Could not create {}/{name}", self.dir.display()))?;
                crate::notify::project(&format!("Created {}/{name}", self.dir.display()));
                name
            }
            Choice::Clone(name) => {
                // The clone blocks this command, not the compositor; the
                // notifications are what says it started and finished.
                crate::notify::project(&format!("Cloning {name}…"));
                crate::github::clone(&name, &self.dir.join(&name))?;
                crate::notify::project(&format!("Cloned {}/{name}", self.dir.display()));
                name
            }
        };
        let dir = self.dir.join(&name);

        let all = crate::niri::workspaces()?;
        if let Some(ws) = crate::niri::find_workspace_by_name(&all, &name) {
            // Already opened once: go back to its workspace rather than end
            // up with two sharing a name. Re-picking means "take me back",
            // not "another terminal", so start things only if it is empty.
            let id = ws.id;
            crate::niri::focus_workspace(niri_ipc::WorkspaceReferenceArg::Name(name.clone()))?;
            if crate::niri::window_count(id)? == 0 {
                let started = start(&dir, &name)?;
                if settle {
                    self::settle(&name, started)?;
                }
            }
        } else {
            let focused = all.iter().find(|w| w.is_focused).context("no focused workspace")?;
            let output = focused.output.clone().unwrap_or_default();
            let last = crate::niri::last_workspace_idx(&all, &output).context("no workspaces on output")?;
            crate::niri::focus_workspace(niri_ipc::WorkspaceReferenceArg::Index(last))?;
            crate::niri::set_workspace_name(&name, None)?;
            let started = start(&dir, &name)?;
            if settle {
                self::settle(&name, started)?;
            }
        }
        Ok(())
    }

    /// Open each of `names` in turn, as Enter on marked rows asks, ending on
    /// the last one's workspace. Each but the last settles before the next
    /// opens. Stops at the first that fails, whose error it returns.
    pub fn open_all(&self, names: &[String]) -> Result<()> {
        for (i, name) in names.iter().enumerate() {
            self.open(self.choice(name), i + 1 < names.len())?;
        }
        Ok(())
    }
}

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

/// `~/Projects` and the folders in it, most recently worked on first,
/// dotfiles left out, and when each was last worked on.
///
/// Shared by the project list and a card's Move to workspace, so the two
/// always offer the same set: a project you can open is a project you can
/// move a task to.
pub fn list() -> Result<(std::path::PathBuf, Vec<String>, HashMap<String, i64>)> {
    let dir = crate::dirs::Dirs::from_env()?.projects();
    let (names, worked) = folders_in(&dir)?;
    Ok((dir, names, worked))
}

/// The folders in `dir`, most recently worked on first, dotfiles left out.
/// Split from [`list`] so it is tested on a scratch directory, not the real
/// `~/Projects`.
///
/// Equal or unreadable times fall back to name order, so the list is stable
/// from one opening to the next. With each folder's last-worked-on time, for
/// its age.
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

/// When `dir` was last worked on: the newest mtime of the folder, its
/// `.git/index` (staging) and its `.git/logs/HEAD` (commits, checkouts).
/// Plain metadata, no git process, so opening the list stays instant. A
/// folder that is not a repo, or a worktree whose `.git` is a file, has only
/// its own mtime. In Unix seconds, for the list's ages.
fn last_worked_on(dir: &std::path::Path) -> Option<i64> {
    [dir.to_path_buf(), dir.join(".git/index"), dir.join(".git/logs/HEAD")]
        .iter()
        .filter_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
        .max()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs() as i64)
}

/// The tag a task on `current_tag` takes moving to `folder`: the folder's
/// own, folded as opening that project folds it. Refused for a folder not
/// among [`move_destinations`] — the one it is already on, or one that is not
/// there — because a task on a tag no workspace produces is invisible to
/// every list.
pub fn destination(names: &[String], current_tag: &str, folder: &str) -> Result<String> {
    anyhow::ensure!(
        move_destinations(names, current_tag).iter().any(|n| n == folder),
        "'{folder}' is not a ~/Projects folder this task can move to."
    );
    let tag = crate::tag::workspace_tag(folder);
    anyhow::ensure!(!tag.is_empty(), "'{folder}' has no usable tag characters.");
    Ok(tag)
}

/// Move `task` off `current_tag` onto `folder`'s workspace, and say which tag
/// it now carries. `names` are the `~/Projects` folders, from [`list`].
/// Refused for a task not on `current_tag`: dropping a tag it lacks would
/// leave it on two workspaces.
pub fn move_task(task: &crate::task::Task, current_tag: &str, folder: &str, names: &[String]) -> Result<String> {
    anyhow::ensure!(
        task.tags.iter().any(|t| t == current_tag),
        "That task is not on +{current_tag}, so it cannot move off it."
    );
    let to = destination(names, current_tag, folder)?;
    crate::task::move_to_tag(&task.uuid, current_tag, &to)?;
    Ok(to)
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn projects() -> Vec<String> {
        ["niri-tasks", "alp-theme", "keystone"].iter().map(|s| s.to_string()).collect()
    }

    /// A folder on the list moves the task to its folded tag, the one opening
    /// that project gives its workspace.
    #[test]
    fn a_destination_is_the_folders_tag() {
        assert_eq!(destination(&projects(), "niri_tasks", "alp-theme").unwrap(), "alp_theme");
    }

    /// The folder the task is already on is no move, and a folder that is not
    /// there would put the task on a tag no workspace shows.
    #[test]
    fn a_destination_off_the_list_is_refused() {
        assert!(destination(&projects(), "niri_tasks", "niri-tasks").is_err());
        assert!(destination(&projects(), "niri_tasks", "nowhere").is_err());
    }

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
    /// plain files left out; each folder's time kept.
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

        let (names, worked) = folders_in(&dir).unwrap();
        assert_eq!(names, vec!["zulu", "beta", "delta", "gamma"]);
        // The time each sorted by, kept for its age: zulu's commit, not its folder.
        assert_eq!(worked.get("zulu"), Some(&4_000));
        assert_eq!(worked.get("beta"), Some(&3_000));
        assert!(!worked.contains_key(".hidden"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_missing_projects_folder_is_an_error() {
        assert!(folders_in(std::path::Path::new("/nonexistent/Projects")).is_err());
    }

    fn existing() -> Vec<String> {
        ["alpha", "my-project", "with space"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn whitespace_runs_become_a_single_dash() {
        assert_eq!(normalize("my project"), "my-project");
        assert_eq!(normalize("a   b   c"), "a-b-c");
        assert_eq!(normalize("  padded  "), "padded");
        assert_eq!(normalize("tabs\tand spaces"), "tabs-and-spaces");
    }

    #[test]
    fn exact_match_opens_existing() {
        assert_eq!(
            resolve("alpha", &existing()),
            Resolved::Existing("alpha".into())
        );
    }

    /// A folder that really does contain a space stays selectable — it is
    /// matched before normalisation would rewrite it.
    #[test]
    fn existing_folder_with_a_space_is_matched_before_rewriting() {
        assert_eq!(
            resolve("with space", &existing()),
            Resolved::Existing("with space".into())
        );
    }

    /// The re-check: typing the spaced form of an existing dashed folder opens
    /// it rather than trying to create a duplicate.
    #[test]
    fn normalizing_can_land_on_an_existing_folder() {
        assert_eq!(
            resolve("my project", &existing()),
            Resolved::Existing("my-project".into())
        );
    }

    #[test]
    fn genuinely_new_names_are_created_normalized() {
        assert_eq!(
            resolve("brand new thing", &existing()),
            Resolved::Create("brand-new-thing".into())
        );
    }

    #[test]
    fn empty_input_does_nothing() {
        assert_eq!(resolve("", &existing()), Resolved::Nothing);
        assert_eq!(resolve("   ", &existing()), Resolved::Nothing);
    }

    #[test]
    fn rejects_names_that_would_escape_the_projects_dir() {
        assert!(matches!(
            resolve("../etc", &existing()),
            Resolved::Rejected(_)
        ));
        assert!(matches!(
            resolve("a/b", &existing()),
            Resolved::Rejected(_)
        ));
    }

    #[test]
    fn rejects_dotfiles_the_picker_could_never_show_again() {
        assert!(matches!(
            resolve(".hidden", &existing()),
            Resolved::Rejected(_)
        ));
    }

    /// The folder you are already on is not offered — and it is recognised by
    /// its tag, so the dashed folder name and the underscored tag it folds to
    /// count as the same place.
    #[test]
    fn destinations_leave_out_the_workspace_you_are_on() {
        let names: Vec<String> = ["niri-tasks", "alp-theme", "keystone"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        assert_eq!(
            move_destinations(&names, "niri_tasks"),
            vec!["alp-theme".to_string(), "keystone".to_string()]
        );
    }

    /// A tag that matches no folder — a workspace named for something that is
    /// not a project — filters nothing out, rather than silently dropping one.
    #[test]
    fn an_unrelated_tag_keeps_every_destination() {
        let names: Vec<String> = ["alpha", "beta"].iter().map(|s| s.to_string()).collect();
        assert_eq!(move_destinations(&names, "scratch").len(), 2);
    }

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

    fn projects_of(local: &[&str], remote: &[&str]) -> Projects {
        Projects {
            dir: std::path::PathBuf::from("/home/x/Projects"),
            local: local.iter().map(|s| s.to_string()).collect(),
            remote: remote.iter().map(|s| s.to_string()).collect(),
            worked: Default::default(),
        }
    }

    /// The list Mod+Alt+W shows: the folders in their order, then the repos.
    #[test]
    fn rows_are_folders_then_uncloned_repos() {
        let p = projects_of(&["alpha", "hansard"], &["convo"]);
        assert_eq!(
            p.rows(),
            vec![Row::Folder("alpha".into()), Row::Folder("hansard".into()), Row::Repo("convo".into())]
        );
        assert_eq!(p.rows()[2].name(), "convo");
    }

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

    /// A task can move to a folder, never to a repo that is not one yet, and
    /// never to the folder it is already on.
    #[test]
    fn move_destinations_are_other_folders_only() {
        let p = projects_of(&["alpha", "niri-tasks"], &["convo"]);
        assert_eq!(p.move_destinations("niri_tasks"), vec![Row::Folder("alpha".into())]);
    }

    #[test]
    fn a_folder_name_opens_it() {
        assert_eq!(projects_of(&["alpha"], &[]).choice("alpha"), Choice::Open("alpha".into()));
    }

    #[test]
    fn a_new_name_makes_a_folder() {
        assert_eq!(projects_of(&["alpha"], &["convo"]).choice("brand new thing"), Choice::Create("brand-new-thing".into()));
    }

    #[test]
    fn a_repo_name_clones_it() {
        assert_eq!(projects_of(&["alpha"], &["convo"]).choice("convo"), Choice::Clone("convo".into()));
    }

    /// The case the panel's hint got wrong: "my repo" normalises to a repo
    /// name, so Enter clones, and the hint has to say so.
    #[test]
    fn a_spaced_variant_of_a_repo_name_clones_it() {
        assert_eq!(projects_of(&["alpha"], &["my-repo"]).choice("my repo"), Choice::Clone("my-repo".into()));
    }

    #[test]
    fn a_local_folder_wins_over_a_same_named_repo() {
        assert_eq!(projects_of(&["alpha"], &["alpha"]).choice("alpha"), Choice::Open("alpha".into()));
    }

    #[test]
    fn nothing_and_rejections_pass_through() {
        assert_eq!(projects_of(&[], &[]).choice("  "), Choice::Nothing);
        assert!(matches!(projects_of(&[], &[]).choice("../etc"), Choice::Rejected(_)));
        assert!(matches!(projects_of(&[], &[]).choice(".hidden"), Choice::Rejected(_)));
    }
}
