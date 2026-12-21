//! niritasks — workspace-scoped Taskwarrior for niri.
//!
//! Every task is tagged with the name of the workspace it was created on, so
//! "my tasks" always means "the tasks for the project I'm looking at". Which
//! tasks you see is decided purely by the niri workspace name, which
//! `niritasks project open` sets to the folder name; ~/Projects is read only to offer
//! folders to pick from — opening one, or moving a task to another.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use niri_tasks::{
    actions::{Action, TaskState}, backup, branch_tests, dirs, docs, github, ipc, link, niri, notify, open, programs, project, refine, session, speak, status_line, task,
    text, work, workspace::Workspace,
};

#[derive(Parser)]
#[command(name = "niritasks", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the focused workspace's task tag, or exit 1 if it has none
    ///
    /// From a terminal, a script or anything that runs for more than a
    /// moment, pass --session: the user switches workspace while it runs,
    /// and the focused answer moves with them.
    Tag {
        /// Take the workspace from this terminal's herdr session, or failing
        /// that its ~/Projects folder, rather than from whatever is focused.
        /// For anything long-running: focus moves, the terminal's own workspace
        /// does not.
        #[arg(long)]
        session: bool,
    },

    /// Taskwarrior operations scoped to the focused workspace
    #[command(subcommand)]
    Task(TaskCommand),

    /// Project folder operations
    #[command(subcommand)]
    Project(ProjectCommand),

    /// Save every task, whatever its status, and the refine reports to one archive, before a reinstall
    ///
    /// The archive holds tasks.json (what import reads), a copy of
    /// taskchampion.sqlite3 to restore by hand if that fails, and the reviews
    /// folder. Report notes whose file is gone are listed, and backed up
    /// without it. Push every task worktree branch first: their Plan: and
    /// Spec: files live only there.
    Export {
        /// Where to write it; by default ~/niri-tasks-backup-<YYYYMMDD-HHMM>.tar.gz
        path: Option<PathBuf>,
    },

    /// Put an export's tasks and refine reports back, after a reinstall
    ///
    /// Refused when the task store already holds tasks, unless --force: an
    /// older backup would replace newer edits. Report files already in the
    /// reviews folder are kept.
    Import {
        /// The .tar.gz niritasks export wrote
        archive: PathBuf,
        /// Import into a store that already holds tasks; a task in both takes the backup's copy
        #[arg(long)]
        force: bool,
    },

    /// Open a terminal in the focused workspace's ~/Projects folder (Mod+Return)
    Terminal,

    /// Internal: run the task panels and the task-box server (long-running; the niri-tasks systemd user unit starts it)
    Daemon,
}

#[derive(Subcommand)]
enum TaskCommand {
    /// Slide out the task panel and work its tasks with the keyboard (Mod+Alt+Ctrl+T)
    ///
    /// With a task, the focus starts on its card, as herdr's task-docs.panel
    /// opens it from the task's pane; a task with no card on the focused
    /// workspace's panel opens it on the first card, with a notification.
    Panel {
        /// The task's uuid, or its first 8 characters, as in a
        /// `task/<slug>-<uuid8>` branch
        uuid: Option<String>,
    },
    /// Peek at a task's card on the edge of its workspace's task panel, as herdr's focused pane does
    ///
    /// What herdr's task-docs plugin runs, as --focused, when a pane, tab or
    /// workspace is selected, so only from a pane of a named herdr session:
    /// the peek is that session's workspace's. Tucked away, the panel shows
    /// that card alone, whole, with its notes and buttons, sliding out under
    /// the pointer without taking the keyboard. A task not pending on that
    /// workspace shows nothing, as --clear does. Exit 1 with no daemon, an
    /// unknown task, or outside a named herdr session.
    Peek {
        /// The task's uuid, or its first 8 characters, as in a
        /// `task/<slug>-<uuid8>` branch
        #[arg(required_unless_present_any = ["clear", "focused"], conflicts_with_all = ["clear", "focused"])]
        uuid: Option<String>,
        /// Peek at nothing: the focused pane runs no task
        #[arg(long, conflicts_with = "focused")]
        clear: bool,
        /// Peek at the task of the session's focused pane, found from its
        /// agent's name or its folder's branch, as the daemon does on a
        /// workspace switch; at nothing when it is on no task
        #[arg(long)]
        focused: bool,
    },
    /// Move a task to a state, as a card's Stop, Waiting, Complete and Remove do
    ///
    /// The same states, code and notification as the card's buttons, for
    /// scripts and for finishing a task's worktree. Use it rather than `task
    /// <uuid> done`, `start` or `stop`: `active` also links the herdr pane it
    /// runs in to the task, and every change sends the buttons' notification.
    Status {
        /// The task's uuid, or its first 8 characters, as in a
        /// `task/<slug>-<uuid8>` branch
        uuid: String,
        /// Where to move it; `stopped` also brings back a waiting task
        state: task::Status,
        /// Confirm `deleted`, which a card's Remove asks about and a script cannot be asked
        #[arg(long)]
        yes: bool,
    },
    /// Move a task to another project's workspace, as its card's Move to workspace does
    ///
    /// The folder is one of ~/Projects' folders, other than this workspace's;
    /// the task trades this workspace's tag for the folder's. In a pane of a
    /// named herdr session this workspace is the session's, else the focused
    /// one.
    Move {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// The ~/Projects folder to move it to, as named there
        folder: String,
    },
    /// Add a task to this workspace, or open the task box with no text
    ///
    /// In a pane of a named herdr session the task goes to the session's
    /// workspace, so a task an agent files stays put when you switch
    /// workspace; anywhere else, as from a keybind, to the focused one.
    ///
    /// The text is word-split, so taskwarrior reads its own attributes in it:
    /// `niritasks task add ship it due:friday` sets a due date. With no text
    /// it opens the task box, a window, instead.
    Add {
        /// Then refine it straight away with Claude, as the box's Add & refine
        /// does; with no text, the box opens with that as its default (Mod+Alt+Shift+T)
        #[arg(long)]
        refine: bool,
        /// The description, taskwarrior attributes and all; leave it out for the task box
        text: Vec<String>,
    },
    /// Print a task's description
    GetText {
        /// The task's uuid, or its first 8 characters
        uuid: String,
    },
    /// Replace a task's description, or open the task box on it with no text
    ///
    /// The text is not word-split: it becomes the description as typed, so a
    /// `due:friday` in it stays literal. With no text it opens the task box,
    /// a window, on the task's description and notes.
    Edit {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// The new description, kept literal; leave it out for the task box
        text: Vec<String>,
    },
    /// Print a task's notes, one per line: its date, two spaces, its text
    GetNotes {
        /// The task's uuid, or its first 8 characters
        uuid: String,
    },
    /// Attach a note to a task, or open the task box on a new note with no text
    ///
    /// The text is not word-split, so a `due:friday` in it stays literal.
    /// With no text it opens the task box, a window, with the cursor in a new
    /// empty note.
    Note {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// The note, kept literal; leave it out for the task box
        text: Vec<String>,
    },

    /// Read a task's description and notes aloud; run again to stop
    ///
    /// Claude (Haiku) rewrites the task for listening and a local Kokoro
    /// server speaks it, started in docker if it is not running. It plays in
    /// the background, so this returns at once; run while anything is being
    /// spoken, it stops that instead.
    Speak {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// Internal: speak in this process — the background process `task
        /// speak` starts
        #[arg(long)]
        here: bool,
    },
    /// Internal: print a task's status line, `#id · description · state ·
    /// branch`, for the Claude Code sessions Refine and Start working start
    ///
    /// Claude Code runs it on each refresh, through the launch settings
    /// those sessions get. It reads Claude Code's JSON on stdin for the
    /// folder whose branch it shows, and it never fails: a task it cannot
    /// read prints a line saying so.
    StatusLine {
        /// The task's uuid
        uuid: String,
    },

    /// Mark a task up next, or clear the mark from one already up next
    ///
    /// Up next is Taskwarrior's own `+next` tag: the task's card turns yellow
    /// and sits under the active tasks, and its urgency rises by 15, which
    /// lifts it in `task next`. Nothing else about the task changes.
    UpNext {
        /// The task's uuid, or its first 8 characters
        uuid: String,
    },

    /// Work a task up into a plan with Claude, in a new tab of the workspace's herdr session
    ///
    /// The workspace is this herdr session's in a herdr pane, else the
    /// focused one, as for task add, task start and task session. With
    /// --unattended there is no tab: Claude runs headless in the project
    /// folder, plans the task asking nothing, then builds and links its
    /// report, as the task box's Add & all does; the task carries
    /// +processing meanwhile and a notification says when it is done, or
    /// which step failed and where its log is.
    Refine {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// Interview first, via the `grilling` skill, rather than drafting straight away
        #[arg(long, conflicts_with = "unattended")]
        grill: bool,
        /// Plan and report in the background with no questions, no tab and no browser:
        /// what the task box's Add & all runs
        #[arg(long)]
        unattended: bool,
    },
    /// Open the report of a planned task's plan, or have Claude build it in a new tab of the workspace's herdr session
    ///
    /// On a task whose notes link a report as `Report: <path>`, opens that
    /// file in the browser, whatever the task's status. Otherwise, or with
    /// --fresh, Claude builds the HTML report of the plan the task already
    /// holds, as a refine's "Show me a report first" does, opens it in the
    /// browser and links it from the task's notes, without refining again;
    /// that is refused for a task that is not pending or not tagged planned:
    /// refine it first. A linked file that is gone is built afresh, and the
    /// notification says so. The workspace is this herdr session's in a
    /// herdr pane, else the focused one. Refused while the task is being
    /// planned in the background (+processing).
    ///
    /// With --branch, the same for the task's branch report, `Branch
    /// report: <path>`: opened if linked, else Claude explains what the
    /// task's worktree branch has changed since it left the default branch,
    /// opens the report and links it; refused for a task with no worktree
    /// or a deleted one. Any status but deleted; no plan needed. When the
    /// worktree has a test command (git config `niri-tasks.test`, else
    /// `NIRITASKS_HEADLESS=1 bash tests/all.sh`), a tab of its own runs it
    /// first, outside Claude's sandbox, its log and results in the reviews
    /// folder, and Claude reports on that run; else Claude runs what tests
    /// it can itself.
    Report {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// Build a new report even when the task's notes link one
        #[arg(long)]
        fresh: bool,
        /// The report of what the task's worktree branch has changed, not of its plan
        #[arg(long)]
        branch: bool,
        /// Internal: the tests tab's step, run inside the tab `task report
        /// --branch` opens: run the tests, start Claude on them, close the tab
        #[arg(long, requires_all = ["branch", "workspace"])]
        here: bool,
        /// Internal: the workspace the task belongs to (only with --here,
        /// which runs inside herdr where niri's focus says nothing about it)
        #[arg(long, requires = "here")]
        workspace: Option<String>,
    },
    /// List a task's documents, one per line: a label, a tab, the path
    ///
    /// What herdr's task-docs plugin lists to open in plannotator-tui beside
    /// the task's Claude. First the reports its notes link, newest first:
    /// each one's Markdown twin, or its HTML when it was made before twins.
    /// Then any Markdown file a note names by absolute path (or ~/), a
    /// handoff for one, newest note first. Then, with --notes-dir, its
    /// description and notes, written there as task-<uuid8>.md. Then the Markdown plans in the project's
    /// docs/superpowers/plans and in ~/.claude/plans changed since the task
    /// was added, newest first.
    Docs {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// The project folder whose docs/superpowers/plans to look in; this folder when left out
        #[arg(long)]
        project: Option<PathBuf>,
        /// Write the task's description and notes into this folder as Markdown, and list that file
        #[arg(long)]
        notes_dir: Option<PathBuf>,
    },
    /// Start working on a task in its own git worktree, with Claude planning and then building it
    ///
    /// Opens a herdr tab that makes the worktree (branch
    /// `task/<slug>-<uuid8>`) and starts Claude in it. Run again on the same
    /// task, it goes back to both. The workspace is this herdr session's in a
    /// herdr pane, else the focused one. Refused while the task is being
    /// planned in the background (+processing).
    Start {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// Stop once the plan is saved, for you to approve, rather than
        /// building it straight away. Does nothing on a task whose Claude
        /// is still working
        #[arg(long)]
        review_plan: bool,
        /// Internal: the setup step, run inside the tab `task start` opens:
        /// make the worktree, open it, start Claude, close the tab
        #[arg(long, requires = "workspace")]
        here: bool,
        /// Internal: the workspace the task belongs to (only with --here,
        /// which runs inside herdr where niri's focus says nothing about it)
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Go to the Claude working on a task, in the workspace's herdr session
    ///
    /// Bare, its working Claude (`work-<uuid8>`), else its refine
    /// (`task-<uuid8>`); --work or --refine goes to that one alone, and fails
    /// when it is not running. The workspace is this herdr session's in a
    /// herdr pane, else the focused one.
    Session {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// Its working Claude alone, the one Start working started: the Go to list's Go to work session
        #[arg(long, conflicts_with = "refine")]
        work: bool,
        /// Its refine Claude alone, the one Refine started: the Go to list's Go to refine session
        #[arg(long)]
        refine: bool,
    },
    /// Open a task's design spec, implementation plan, worktree or project in VS Code
    ///
    /// spec and plan open the file a `Spec: <path>` or `Plan: <path>` note
    /// links, in a VS Code instance of its own, apart from the user's
    /// windows and never with xdg-open; the path is the repository's
    /// (`docs/superpowers/plans/<file>.md`), read in the task's worktree
    /// while it has one, else in the workspace's ~/Projects folder. worktree
    /// opens a terminal in the task's worktree; editor opens VS Code on it,
    /// else on the project folder. Anything missing is an error. What the
    /// task panel's Go to list runs. The workspace is this herdr session's
    /// in a herdr pane, else the focused one.
    Open {
        /// The task's uuid, or its first 8 characters
        uuid: String,
        /// What to open: spec, plan, worktree or editor
        what: open::Target,
    },
    /// Open a report the refine mod has just written, in a new browser window on this workspace
    ///
    /// What the refine session runs once it has written a report: a new
    /// window of the default browser, moved to this herdr session's
    /// workspace (else the focused one) however the user has moved since.
    /// A Markdown report opens in VS Code instead, as a Markdown document a
    /// task links does.
    OpenReport {
        /// The report's file
        path: std::path::PathBuf,
    },
}

#[derive(Subcommand)]
enum ProjectCommand {
    /// Show the task panel's project list (Mod+Alt+W); with names, put each project on its own named workspace, in turn
    Open {
        /// ~/Projects folders, GitHub repos as the list shows them, or new names to make folders of
        names: Vec<String>,
    },
}

fn main() {
    if let Err(e) = run() {
        // Errors here are things the caller needs to act on ("name this
        // workspace first"), and who the caller is decides where they have to
        // land: a keybind has no terminal to read stderr, while a script or an
        // agent never sees a desktop notification. So both — see notify::error.
        notify::error(&e.to_string());
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    dispatch(Cli::parse())
}

/// Run one parsed command line.
fn dispatch(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Tag { session } => {
            let ws = if session { Workspace::of_session()? } else { Workspace::focused()? };
            print!("{}", ws.tag());
        }
        Command::Task(c) => return task_command(c),
        Command::Project(ProjectCommand::Open { names }) => return project_open(names),
        Command::Export { path } => return backup_export(path),
        Command::Import { archive, force } => return backup_import(&archive, force),
        Command::Terminal => return terminal(),
        Command::Daemon => return niri_tasks::daemon::run(),
    }
    Ok(())
}

/// `niritasks export`: the archive and its task count on stdout, and any
/// report notes whose file is gone or outside the reviews folder on stderr,
/// as a warning.
fn backup_export(path: Option<PathBuf>) -> Result<()> {
    let dirs = dirs::Dirs::from_env()?;
    let path = match path {
        Some(p) => p,
        None => backup::default_archive(&dirs, &backup::local_stamp()?),
    };
    let done = backup::export(&dirs, &path)?;
    println!("Backed up {} tasks to {}", done.tasks, done.archive.display());
    if !done.missing.is_empty() {
        let n = done.missing.len();
        eprintln!(
            "{n} report {} the backup cannot carry (file gone, or outside the reviews folder):",
            if n == 1 { "note names a file" } else { "notes name files" }
        );
        for m in &done.missing {
            eprintln!("  {}", m.line());
        }
    }
    Ok(())
}

/// `niritasks import`: how many tasks came back, and how many report files.
fn backup_import(archive: &Path, force: bool) -> Result<()> {
    let done = backup::import(&dirs::Dirs::from_env()?, archive, force)?;
    println!(
        "Imported {} tasks; restored {} report files, kept {} already there",
        done.tasks, done.reports, done.kept
    );
    Ok(())
}

/// `task report <uuid> --branch`: open the task's branch report if linked
/// and there, else have Claude explain its worktree branch.
fn explain_branch(t: &task::Task, fresh: bool) -> Result<()> {
    let dirs = dirs::Dirs::from_env()?;
    let mut gone = None;
    if !fresh {
        if let Some(path) = t.branch_report_path() {
            let file = refine::report_file(path, &dirs);
            if file.is_file() {
                open::open_document(&file, Workspace::of_caller()?.name())?;
                notify::tasks(&format!("Opened the branch report: {}", t.description));
                return Ok(());
            }
            gone = Some(path.to_string());
        }
    }
    let workspace = Workspace::of_caller()?;
    anyhow::ensure!(t.status != "deleted", "A deleted task has no branch to explain.");
    let worktree = work::worktree_path(&workspace, &t.uuid)
        .context("This task has no worktree, so no branch to explain. Get started on it first.")?;
    let base = work::default_branch(&workspace.folder(&dirs))?;
    if gone.is_some() {
        notify::tasks(&format!("Branch report file gone, building a fresh one: {}", t.description));
    }
    refine::explain_branch(&workspace, t, &refine::Branch { worktree, base, tests: None })
}

fn task_command(cmd: TaskCommand) -> Result<()> {
    match cmd {
        // The daemon draws the panel; with none, say so. A uuid8 is resolved
        // here, since the panel's cards carry full uuids.
        TaskCommand::Panel { uuid } => {
            let uuid = match uuid {
                Some(u) => Some(task::get(&u)?.context("task not found")?.uuid),
                None => None,
            };
            ipc::send(&ipc::Request::Panel(uuid))?
        }

        // The session's workspace, never the focused one or the folder's:
        // herdr runs the hook in its server, in the plugin's folder, and the
        // user may be looking anywhere. A uuid8 is resolved here, as for the
        // panel; --focused asks the session for its focused pane's task,
        // the same lookup the daemon makes on a workspace switch.
        TaskCommand::Peek { uuid, clear: _, focused } => {
            let pane = session::current_pane().context(
                "task peek is for a pane of a named herdr session, whose workspace it peeks on; this is not one.",
            )?;
            let tag = Workspace::of_session()?.tag().to_string();
            let uuid = if focused {
                link::focused_task(&session::Session::named(&pane.session))?
            } else {
                match uuid {
                    Some(u) => Some(task::get(&u)?.context("task not found")?.uuid),
                    None => None,
                }
            };
            ipc::send(&ipc::Request::Peek { tag, uuid })?
        }

        TaskCommand::Status { uuid, state, yes } => {
            anyhow::ensure!(
                yes || state != task::Status::Deleted,
                "Deleting a task needs --yes, Remove's confirmation."
            );
            let t = task::get(&uuid)?.context("task not found")?;
            apply_status(&t, state)?;
        }

        TaskCommand::Move { uuid, folder } => {
            // From a herdr pane, the session's workspace, as for task add;
            // the panel's spawn has focused its own monitor first.
            let tag = Workspace::of_caller()?.tag().to_string();
            let t = task::get(&uuid)?.context("task not found")?;
            let (_, names, _) = project::list()?;
            let to = project::move_task(&t, &tag, &folder, &names)?;
            notify::tasks(&format!("Moved to +{to}: {}", t.description));
        }

        // With no text, ask the daemon for the box. With text, add straight
        // away — which is what makes `niritasks task add ship it due:friday`
        // work from a shell.
        // The binding is `and_refine` because `refine` is the module, imported
        // at the top of this file.
        TaskCommand::Add { text: words, refine: and_refine } => {
            // The box is a keybind's, so the daemon files what it adds under
            // the focused workspace and reports its own refusal; this process
            // only asks, and resolving a tag here would be one the box ignores.
            if words.is_empty() {
                return ipc::send(&ipc::Request::Add { refine: and_refine });
            }
            // With text, the caller's workspace: from a herdr pane, the
            // session's, so an agent filing a task does not follow the user's
            // focus to another workspace; anywhere else, the focused one.
            let tag = Workspace::of_caller()?.tag().to_string();
            let description = text::collapse_whitespace(&words.join(" "));

            if description.is_empty() {
                return Ok(());
            }
            let uuid = task::add(&tag, &text::add_args(&description))?;
            notify::tasks(&format!("Added to +{tag}: {description}"));
            if let (true, Some(uuid)) = (and_refine, uuid) {
                refine::spawn_quick(&uuid);
            }
        }

        TaskCommand::GetText { uuid } => {
            let t = task::get(&uuid)?.context("task not found")?;
            println!("{}", t.description);
        }

        TaskCommand::Edit { uuid, text: words } => {
            if words.is_empty() {
                return ipc::send(&ipc::Request::Edit(uuid));
            }
            let description = text::collapse_whitespace(&words.join(" "));
            if description.is_empty() {
                return Ok(());
            }
            task::modify_description(&uuid, &description)?;
        }

        TaskCommand::GetNotes { uuid } => {
            let t = task::get(&uuid)?.context("task not found")?;
            for a in &t.annotations {
                println!("{}", a.line());
            }
        }

        TaskCommand::Note { uuid, text: words } => {
            if words.is_empty() {
                return ipc::send(&ipc::Request::Note(uuid));
            }
            let note = text::collapse_whitespace(&words.join(" "));
            if note.is_empty() {
                return Ok(());
            }
            task::annotate(&uuid, &note)?;
        }

        TaskCommand::Speak { uuid, here } => {
            if here {
                return speak::run(&uuid);
            }
            // The uuid as found, not as typed, so the background process
            // looks up the same task the press was on.
            let t = task::get(&uuid)?.with_context(|| format!("No task {uuid}."))?;
            speak::toggle(&t.uuid, &t.description)?;
        }

        // Claude Code runs this on every refresh: never an error, so never
        // main's desktop notification.
        TaskCommand::StatusLine { uuid } => status_line::run(&uuid),

        TaskCommand::UpNext { uuid } => {
            // The uuid as found, not as typed, and its tags, which say which
            // way to toggle.
            let t = task::get(&uuid)?.context("task not found")?;
            task::set_up_next(&t.uuid, !t.is_up_next())?;
            // The words that were picked, as Update status notifies its state.
            notify::tasks(&format!("{}: {}", Action::UpNext.label(TaskState::of(&t, false, &[])), t.description));
        }

        TaskCommand::Start { uuid, review_plan, here, workspace } => {
            if here {
                // clap's `requires` guarantees it; the context is for the type.
                let workspace = workspace.context("--here needs --workspace")?;
                return work::set_up_here(&workspace, &uuid, review_plan);
            }
            // From a herdr pane, the session's workspace, as for task add: an
            // agent's Start must not open in whatever workspace has the focus.
            let workspace = Workspace::of_caller()?;
            let t = task::get(&uuid)?.context("task not found")?;
            anyhow::ensure!(t.status == "pending", "Only a pending task can be started.");
            // Its plan is still being written: the worktree's Claude would
            // read half a plan.
            anyhow::ensure!(!t.is_processing(), "{}", task::PROCESSING_REFUSAL);
            work::launch(&workspace, &t, review_plan)?;
        }

        TaskCommand::Refine { uuid, grill, unattended } => {
            // The same refusal every entry point makes: a task refined on an
            // unnamed workspace would have no session, or project folder, to
            // run in.
            let workspace = Workspace::of_caller()?;
            let t = task::get(&uuid)?.context("task not found")?;
            // task::get is unfiltered by status; a completed or deleted task
            // has nothing left to work up into a plan.
            anyhow::ensure!(t.status == "pending", "Only a pending task can be refined.");
            // A second run on the task, or a tab opened over one, would race
            // the first for the write.
            anyhow::ensure!(!t.is_processing(), "{}", task::PROCESSING_REFUSAL);
            if unattended {
                return refine::run_unattended(&workspace, &t);
            }
            let mode = if grill { refine::Mode::Grill } else { refine::Mode::Quick };
            refine::launch(&workspace, &t, mode)?;
        }

        TaskCommand::Report { uuid, fresh, branch, here, workspace } => {
            if here {
                // clap's `requires` guarantees it; the context is for the type.
                let workspace = workspace.context("--here needs --workspace")?;
                return branch_tests::run_here(&workspace, &uuid);
            }
            let t = task::get(&uuid)?.context("task not found")?;
            // Its plan is still being written, and the second run will link
            // a report itself.
            anyhow::ensure!(!t.is_processing(), "{}", task::PROCESSING_REFUSAL);
            if branch {
                return explain_branch(&t, fresh);
            }
            // Opening what is already written needs no session and no
            // pending or planned check: the report is a file, and reading it
            // is harmless on any task. Building one needs both.
            let mut gone = None;
            if !fresh {
                if let Some(path) = t.report_path() {
                    // A note typed by hand may say `~/...` or just the file's
                    // name in the reviews folder.
                    let file = refine::report_file(path, &dirs::Dirs::from_env()?);
                    if file.is_file() {
                        open::open_document(&file, Workspace::of_caller()?.name())?;
                        notify::tasks(&format!("Opened the report: {}", t.description));
                        return Ok(());
                    }
                    gone = Some(path.to_string());
                }
            }
            let workspace = Workspace::of_caller()?;
            anyhow::ensure!(t.status == "pending", "Only a pending task can be reported on.");
            // An unplanned task has no plan to report on: the card offers
            // Refine, or Grill me in its Go to list, and a script gets the
            // same refusal.
            anyhow::ensure!(t.is_planned(), "Only a planned task has a plan to report on. Refine it first.");
            if gone.is_some() {
                notify::tasks(&format!("Report file gone, building a fresh one: {}", t.description));
            }
            refine::launch(&workspace, &t, refine::Mode::Report)?;
        }

        TaskCommand::Docs { uuid, project, notes_dir } => {
            let t = task::get(&uuid)?.with_context(|| format!("No task {uuid}."))?;
            let dirs = dirs::Dirs::from_env()?;
            let project = match project {
                Some(p) => p,
                None => std::env::current_dir().context("could not read this folder")?,
            };
            let notes = notes_dir.map(|d| docs::write_notes(&d, &t)).transpose()?;
            for doc in docs::list(&t, &dirs, &project, notes.as_deref()) {
                println!("{}", doc.line());
            }
        }

        // `refine_only`, because `refine` is the module, imported at the top
        // of this file.
        TaskCommand::Session { uuid, work, refine: refine_only } => {
            let workspace = Workspace::of_caller()?;
            // The uuid as found, not as typed: the agent's name is made from
            // its first eight characters, and a typed task number has none of
            // them.
            let t = task::get(&uuid)?.context("task not found")?;
            let which = match (work, refine_only) {
                (true, _) => link::Which::Work,
                (_, true) => link::Which::Refine,
                _ => link::Which::Either,
            };
            link::go_to(&workspace, &t.uuid, which)?;
        }

        TaskCommand::Open { uuid, what } => {
            let workspace = Workspace::of_caller()?;
            let t = task::get(&uuid)?.context("task not found")?;
            open::open(&workspace, &t, what)?;
        }

        TaskCommand::OpenReport { path } => {
            anyhow::ensure!(path.is_file(), "The report is not there: {}", path.display());
            open::open_document(&path, Workspace::of_caller()?.name())?;
        }
    }
    Ok(())
}

/// Move a task and say so. The one place it is done, so a task completed from
/// a script looks exactly like one completed from its card.
///
/// Marking a task active from inside a herdr pane also names that pane's
/// agent after the task and labels the pane with it (see
/// `link::link_current_pane`): that is how a Claude started by hand becomes
/// findable from the task's card. Best effort — the task is active either
/// way, so a refused rename is only reported.
fn apply_status(t: &task::Task, status: task::Status) -> Result<()> {
    task::set_status(&t.uuid, status)?;
    if status == task::Status::Active {
        if let Err(e) = link::link_current_pane(t) {
            eprintln!("{e:#}");
        }
    }
    notify::tasks(&format!("{}: {}", status.label(), t.description));
    Ok(())
}

/// `project open`: with no name, the daemon's project list, which runs this
/// again with the row picked; with one, open that project.
///
/// The GitHub rows come from a cache, refreshed here for the *next* open so
/// the list never waits on the network. Here and not in the daemon: the
/// refresh is a child never waited on, which init reaps once this process
/// exits, and which the daemon would keep as a zombie.
fn project_open(names: Vec<String>) -> Result<()> {
    if names.is_empty() {
        if let Some(cache) = github::cache_path() {
            github::spawn_refresh(&cache);
        }
        return ipc::send(&ipc::Request::Projects);
    }
    project::Projects::load()?.open_all(&names)
}

/// A terminal in the focused workspace's project folder.
///
/// Run directly rather than through niri's spawn, so a failure — no ghostty,
/// D-Bus refusing the window — comes back here and is reported, instead of
/// the key doing nothing. The window still lands on the focused workspace:
/// the running ghostty makes it, and niri places new windows by focus.
fn terminal() -> Result<()> {
    let dirs = dirs::Dirs::from_env()?;
    let workspace = niri::focused_workspace_name()?.unwrap_or_default();
    let dir = dirs.start_dir(&workspace);

    let cmd = programs::terminal_command(&dir);
    let status = std::process::Command::new(&cmd[0])
        .args(&cmd[1..])
        .status()
        .with_context(|| format!("could not run {}", cmd[0]))?;
    anyhow::ensure!(status.success(), "{} failed to open a window ({status})", cmd.join(" "));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// The Go to list's Planning doc, Design spec, Open worktree folder and
    /// Open in VS Code run these; a script can too. Only these four, and
    /// one is required.
    #[test]
    fn opening_a_tasks_documents_worktree_or_editor_is_a_command() {
        for what in ["spec", "plan", "worktree", "editor"] {
            assert!(Cli::try_parse_from(["niritasks", "task", "open", "c53b6e3d", what]).is_ok(), "{what}");
        }
        assert!(Cli::try_parse_from(["niritasks", "task", "open", "c53b6e3d", "report"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "task", "open", "c53b6e3d"]).is_err());
    }

    /// The tests tab's own command parses, as `branch_tests::here_command`
    /// builds it; `--here` is a branch report's alone, and needs its
    /// workspace.
    #[test]
    fn the_tests_tab_runs_a_branch_report_here() {
        let line = branch_tests::here_command("niritasks", "my project", "c53b6e3d");
        assert_eq!(line, "'niritasks' task report 'c53b6e3d' --branch --here --workspace 'my project'");
        let args = ["niritasks", "task", "report", "c53b6e3d", "--branch", "--here", "--workspace", "my project"];
        assert!(Cli::try_parse_from(args).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "report", "c53b6e3d", "--here", "--workspace", "a"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "task", "report", "c53b6e3d", "--branch", "--here"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "task", "report", "c53b6e3d", "--branch", "--workspace", "a"]).is_err());
    }

    /// A workspace gets its name by opening a project on it, so there is no
    /// naming one freely; workspace 1's startup name is the daemon's job.
    #[test]
    fn workspaces_are_named_only_by_opening_a_project() {
        assert!(Cli::try_parse_from(["niritasks", "workspace", "rename"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "workspace", "new"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "workspace", "default"]).is_err());
    }

    /// The panel shows active tasks; nothing reads them off the CLI.
    #[test]
    fn task_active_is_no_command() {
        assert!(Cli::try_parse_from(["niritasks", "task", "active"]).is_err());
    }

    /// herdr's focus hooks run `task peek --focused`; a task or `--clear`
    /// peeks by hand. Exactly one of the three.
    #[test]
    fn peeking_takes_a_task_clear_or_focused() {
        assert!(Cli::try_parse_from(["niritasks", "task", "peek", "c53b6e3d"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "peek", "--clear"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "peek", "--focused"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "peek"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "task", "peek", "c53b6e3d", "--clear"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "task", "peek", "c53b6e3d", "--focused"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "task", "peek", "--clear", "--focused"]).is_err());
    }

    /// The old picker and menu are gone: the task panel does what they did.
    #[test]
    fn the_picker_and_the_menu_are_no_commands() {
        assert!(Cli::try_parse_from(["niritasks", "task", "list"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "task", "list", "--dry-run"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "task", "menu", "c53b6e3d"]).is_err());
    }

    /// A card's Move to workspace runs this, with the folder picked on the
    /// project list; a folder is required.
    #[test]
    fn moving_a_task_is_a_command() {
        assert!(Cli::try_parse_from(["niritasks", "task", "move", "c53b6e3d", "alpha"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "move", "c53b6e3d"]).is_err());
    }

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

    /// The panel offers to make `~/Projects/-foo`, so a name that starts
    /// with a dash has to reach `project open` as a name, not as a flag.
    #[test]
    fn opening_a_dashed_name_is_not_a_flag() {
        let mut argv = vec!["niritasks".to_string()];
        argv.extend(project::open_args(&["-foo".to_string()]));
        assert!(Cli::try_parse_from(&argv).is_ok(), "{argv:?}");
    }

    /// The action row runs a task action as its own `niritasks` words, so each
    /// has to be a command the real CLI accepts. Otherwise a typo shows up as
    /// a click that does nothing.
    #[test]
    fn every_task_action_is_a_command_the_cli_accepts() {
        for action in Action::ALL {
            // Go to… runs nothing itself; its list's rows are checked in
            // every_go_to_row_is_a_command_the_cli_accepts.
            if action == Action::GoTo {
                continue;
            }
            let mut argv = vec!["niritasks".to_string()];
            argv.extend(action.args("c53b6e3d"));
            // Move's words stop short of the folder the project list picks.
            if action == Action::Move {
                argv.push("alpha".to_string());
            }
            if let Err(e) = Cli::try_parse_from(&argv) {
                panic!("{} runs {argv:?}, which the CLI rejects: {e}", action.label(TaskState::default()));
            }
        }
    }

    /// Go to… and its list's sessions run these; a script can too. One
    /// Claude or the other, never both flags.
    #[test]
    fn going_to_a_tasks_session_is_a_command() {
        assert!(Cli::try_parse_from(["niritasks", "task", "session", "c53b6e3d"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "session", "c53b6e3d", "--work"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "session", "c53b6e3d", "--refine"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "session", "c53b6e3d", "--work", "--refine"]).is_err());
    }

    /// A card's Go to list runs `task report <uuid>`; `--fresh` is how a script,
    /// or a person, gets a second report on a task that already has one.
    #[test]
    fn a_fresh_report_is_a_flag_on_task_report() {
        assert!(Cli::try_parse_from(["niritasks", "task", "report", "c53b6e3d"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "report", "c53b6e3d", "--fresh"]).is_ok());
    }

    #[test]
    fn a_report_can_be_of_the_branch() {
        assert!(Cli::try_parse_from(["niritasks", "task", "report", "c53b6e3d", "--branch"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "report", "c53b6e3d", "--branch", "--fresh"]).is_ok());
    }

    /// herdr's task-docs plugin runs this to list a task's documents.
    #[test]
    fn listing_a_tasks_documents_is_a_command() {
        assert!(Cli::try_parse_from(["niritasks", "task", "docs", "c53b6e3d"]).is_ok());
        assert!(Cli::try_parse_from([
            "niritasks", "task", "docs", "c53b6e3d", "--project", "/p", "--notes-dir", "/s"
        ])
        .is_ok());
    }

    /// Add & all starts this in the background, so it has to be a command
    /// the CLI accepts; and a run with no one to answer cannot grill.
    #[test]
    fn the_unattended_refine_is_a_command_the_cli_accepts_and_never_grills() {
        let argv = refine::unattended_command("niritasks", "c53b6e3d");
        assert!(Cli::try_parse_from(&argv).is_ok(), "{argv:?}");
        assert!(Cli::try_parse_from(["niritasks", "task", "refine", "c53b6e3d", "--grill", "--unattended"]).is_err());
        assert!(Cli::try_parse_from(["niritasks", "task", "refine", "c53b6e3d", "--unattended", "--grill"]).is_err());
    }

    /// The Go to list's Read aloud runs this.
    #[test]
    fn speaking_a_task_is_a_command() {
        assert!(Cli::try_parse_from(["niritasks", "task", "speak", "c53b6e3d"]).is_ok());
    }

    #[test]
    fn status_line_takes_a_uuid() {
        assert!(Cli::try_parse_from(["niritasks", "task", "status-line", "7b4f4c5c"]).is_ok());
        assert!(Cli::try_parse_from(["niritasks", "task", "status-line"]).is_err());
    }

    /// `task speak` starts the speech in the background with these
    /// arguments, so they have to be ones the CLI accepts, or a press would
    /// start a process that only prints usage.
    #[test]
    fn the_background_speech_is_a_command_the_cli_accepts() {
        let mut argv = vec!["niritasks".to_string()];
        argv.extend(niri_tasks::speak::worker_args("c53b6e3d"));
        if let Err(e) = Cli::try_parse_from(&argv) {
            panic!("speak starts {argv:?}, which the CLI rejects: {e}");
        }
    }

    /// Every subcommand a person can run, as the words that run it ("task
    /// get-text"), with the command itself. Groups like `task` are walked
    /// into rather than listed: on their own they only print help.
    fn leaf_commands() -> Vec<(String, clap::Command)> {
        fn walk(prefix: &str, cmd: &clap::Command, out: &mut Vec<(String, clap::Command)>) {
            for sub in cmd.get_subcommands().filter(|s| s.get_name() != "help") {
                let path = if prefix.is_empty() {
                    sub.get_name().to_string()
                } else {
                    format!("{prefix} {}", sub.get_name())
                };
                if sub.has_subcommands() {
                    walk(&path, sub, out);
                } else {
                    out.push((path, sub.clone()));
                }
            }
        }
        let mut out = Vec::new();
        walk("", &Cli::command(), &mut out);
        out
    }

    /// The arguments a person passes, not the --help and --version clap adds.
    fn own_args(cmd: &clap::Command) -> impl Iterator<Item = &clap::Arg> {
        cmd.get_arguments()
            .filter(|a| !matches!(a.get_id().as_str(), "help" | "version"))
    }

    /// `niritasks <cmd> --help` is the first reference a script or an agent
    /// reaches for, so nothing in it may come out blank: not a subcommand,
    /// and not a bare `<UUID>` with nothing beside it.
    #[test]
    fn every_subcommand_and_argument_has_help() {
        let mut blank = Vec::new();
        for (path, cmd) in leaf_commands() {
            if cmd.get_about().is_none() {
                blank.push(path.clone());
            }
            for arg in own_args(&cmd) {
                if arg.get_help().is_none() {
                    blank.push(format!("{path} <{}>", arg.get_id()));
                }
            }
        }
        assert!(blank.is_empty(), "no --help text for: {blank:?}");
    }

    /// A file at the repo root, read when the test runs. A missing file
    /// is one failing test, where include_str! would stop every test from
    /// compiling.
    fn repo_file(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {name}: {e}"))
    }

    /// Whether `line` runs `niritasks <path>` as a whole command, so that
    /// `niritasks task get` would not count for `task get-text`.
    fn mentions(line: &str, path: &str) -> bool {
        let needle = format!("niritasks {path}");
        line.match_indices(&needle).any(|(i, _)| {
            line[i + needle.len()..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_alphanumeric() || c == '-'))
        })
    }

    /// Every subcommand, and every flag, that no line in `lines` shows being
    /// run. A subcommand counts once some line runs it. A flag counts once
    /// some line runs its subcommand with that flag, so it is documented in
    /// use and not only named in passing.
    /// Long flags only: a short-only flag or a positional is not checked
    /// here (positionals are covered by the `--help` test).
    fn undocumented(lines: &[&str]) -> Vec<String> {
        let mut missing = Vec::new();
        for (path, cmd) in leaf_commands() {
            let runs: Vec<&str> = lines.iter().copied().filter(|l| mentions(l, &path)).collect();
            if runs.is_empty() {
                missing.push(path);
                continue;
            }
            for long in own_args(&cmd).filter_map(|a| a.get_long()) {
                let flag = format!("--{long}");
                if !runs.iter().any(|l| l.contains(&flag)) {
                    missing.push(format!("{path} {flag}"));
                }
            }
        }
        missing
    }

    /// The README's Commands block is where a person looks to find out what
    /// the CLI can do. It had already fallen behind the CLI once (get-text,
    /// get-notes and daemon were all missing), so it is checked against clap.
    #[test]
    fn readme_commands_block_runs_every_subcommand_and_flag() {
        let readme = repo_file("README.md");
        let after = readme
            .split_once("\n## Commands\n")
            .expect("README has a ## Commands section")
            .1;
        let block = after
            .split_once("```\n")
            .expect("a fenced block under ## Commands")
            .1
            .split_once("```")
            .expect("the fenced block is closed")
            .0;
        let missing = undocumented(&block.lines().collect::<Vec<_>>());
        assert!(missing.is_empty(), "README's Commands block never runs: {missing:?}");
    }

    /// llms.txt is where an agent learns the CLI, so it is held to the same
    /// check as README: every subcommand and flag shown being run.
    #[test]
    fn llms_txt_runs_every_subcommand_and_flag() {
        let llms = repo_file("llms.txt");
        let missing = undocumented(&llms.lines().collect::<Vec<_>>());
        assert!(missing.is_empty(), "llms.txt never runs: {missing:?}");
    }

    /// The llmstxt.org shape: an H1 name first, a blockquote summary next, and
    /// the link-list sections ending with `## Optional`, the one an agent
    /// short of context may skip.
    #[test]
    fn llms_txt_has_the_llmstxt_shape() {
        let llms = repo_file("llms.txt");
        let mut lines = llms.lines().filter(|l| !l.trim().is_empty());
        assert!(lines.next().is_some_and(|l| l.starts_with("# ")), "llms.txt starts with an H1");
        assert!(lines.next().is_some_and(|l| l.starts_with("> ")), "a blockquote follows the H1");
        let h2s: Vec<&str> = llms.lines().filter(|l| l.starts_with("## ")).collect();
        assert_eq!(h2s.last(), Some(&"## Optional"), "the last section is ## Optional");
        assert!(
            !llms.lines().any(|l| l.starts_with("### ")),
            "llms.txt has no H3s: the free section allows no headings, the H2s are link lists"
        );
    }

    /// Every row of the panel's Go to list runs its own `niritasks` words,
    /// so each has to be a command the real CLI accepts.
    #[test]
    fn every_go_to_row_is_a_command_the_cli_accepts() {
        use niri_tasks::panel::goto::Item;
        for item in Item::ALL {
            let mut argv = vec!["niritasks".to_string()];
            argv.extend(item.args("c53b6e3d"));
            if let Err(e) = Cli::try_parse_from(&argv) {
                panic!("{item:?} runs {argv:?}, which the CLI rejects: {e}");
            }
        }
    }
}
