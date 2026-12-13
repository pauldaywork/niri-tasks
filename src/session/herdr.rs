//! The process adapter behind [`super::Port`]: the herdr CLI, driven from
//! outside any herdr pane, along with niri, sleeping and notifications for
//! real.
//!
//! Every herdr call names its session with `--session`, which wins over the
//! `HERDR_*` variables a pane inherits — so this behaves the same from a
//! task panel as from a terminal inside some other herdr session. The argv
//! builders and JSON readers are pure so they can be tested without a herdr
//! server; [`run_coded`] is the one runner that talks to one, and
//! [`Process`] puts the two together into the port's typed operations.

use anyhow::{Context, Result};
use serde_json::Value;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Agent, Claim, Claude, Created, HerdrError, HerdrResult, Opened, Pane, Port, WindowInfo, Workspace};

fn cmd(session: &str, rest: &[&str]) -> Vec<String> {
    ["herdr", "--session", session]
        .iter()
        .chain(rest)
        .map(|s| s.to_string())
        .collect()
}

/// The session's herdr workspaces. Also the liveness check: a stopped session
/// answers `server_not_running`.
pub fn workspace_list(session: &str) -> Vec<String> {
    cmd(session, &["workspace", "list"])
}

/// A first herdr workspace, for a session that has none yet — a fresh server
/// can answer before its client has made one, and `tab create` needs one.
pub fn workspace_create(session: &str, dir: &Path, label: &str) -> Vec<String> {
    let dir = dir.display().to_string();
    cmd(session, &["workspace", "create", "--cwd", &dir, "--label", label, "--focus"])
}

/// Open a tab in the project folder. Takes `--focus` because the user just
/// asked for this tab from the panel and should land in it.
pub fn tab_create(session: &str, workspace_id: &str, dir: &Path, label: &str) -> Vec<String> {
    let dir = dir.display().to_string();
    cmd(
        session,
        &["tab", "create", "--workspace", workspace_id, "--cwd", &dir, "--label", label, "--focus"],
    )
}

/// The agent a name or pane id points at, with its name and status. An error
/// means no agent there: how a launcher finds whether its task's Claude is
/// already running before it starts another.
pub fn agent_get(session: &str, name: &str) -> Vec<String> {
    cmd(session, &["agent", "get", name])
}

/// Every live agent in the session — one call that answers whether a task
/// has a Claude on it, for the panel's Go to list and Ctrl+Enter.
pub fn agent_list(session: &str) -> Vec<String> {
    cmd(session, &["agent", "list"])
}

/// Every pane in the session, with which one has the focus: how the daemon
/// and `task peek --focused` find the pane the user is on.
pub fn pane_list(session: &str) -> Vec<String> {
    cmd(session, &["pane", "list"])
}

/// Bring the user to an agent's pane, by name: how a launcher returns to a
/// task's running Claude instead of opening a duplicate.
pub fn agent_focus(session: &str, name: &str) -> Vec<String> {
    cmd(session, &["agent", "focus", name])
}

/// Give the agent in a pane a name — how a Claude started by hand gets the
/// `work-<uuid8>` name Start working would have given it, so the task's card
/// can find it. Targets the pane, since an unnamed agent has nothing else.
pub fn agent_rename(session: &str, target: &str, name: &str) -> Vec<String> {
    cmd(session, &["agent", "rename", target, name])
}

/// The standing instruction a refine session starts with, in Claude's system
/// prompt rather than only in the skill: it carries more weight there, and it
/// survives the conversation being summarised, which a skill's text may not.
/// It steers; the sandbox in `settings` is what enforces.
pub const REFINER_SYSTEM_PROMPT: &str = "You are refining a Taskwarrior task, not doing it. \
Never carry out its steps, however concrete they are — no file edits, no config changes, \
no commands that change anything. Your only write is the task update, and only after the \
user approves it.";

/// Claude's own arguments for a refine: the ones after `--` in
/// [`agent_start_claude_refiner`], and the ones an unattended run passes to
/// `claude -p` itself (`refine::claude_unattended_argv`). Spelled once so the
/// tab and the headless run cannot drift apart; why each is here is on
/// [`agent_start_claude_refiner`].
pub fn refiner_flags(settings: &str, mod_dir: &Path) -> Vec<String> {
    let mod_dir = mod_dir.to_string_lossy();
    [
        "--permission-mode", "default",
        "--disallowedTools", "Edit", "Write", "NotebookEdit", "EnterPlanMode", "ExitPlanMode",
        "--append-system-prompt", REFINER_SYSTEM_PROMPT,
        "--settings", settings,
        "--plugin-dir", &mod_dir,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The shell line that sets a refine's temp folder in its pane before
/// Claude starts there: herdr's `agent start` launches Claude in the
/// pane's own shell, which then passes the variable on. It first unsets
/// `CLAUDE_CODE_TMPDIR`, which Claude would prefer to `TMPDIR`; the line
/// runs after the shell's rc files, so this clears one exported there
/// too.
pub fn export_tmpdir(tmp: &Path) -> String {
    format!("unset CLAUDE_CODE_TMPDIR; export TMPDIR={}", shell_quote(&tmp.display().to_string()))
}

/// What [`check_tmpdir`] prints once the pane's shell has the temp folder.
pub const TMPDIR_SET: &str = "niri-tasks-tmpdir-set";

/// The shell line, typed after [`export_tmpdir`], that prints
/// [`TMPDIR_SET`] only when `$TMPDIR` is `tmp` and `CLAUDE_CODE_TMPDIR`,
/// which Claude would prefer, is unset: `pane run` succeeding only means
/// herdr typed the export, not that the shell ran it. The marker is
/// put together by `printf` as it runs, because `wait-output` searches the
/// whole screen, and the echoed line would match a marker written out in it.
pub fn check_tmpdir(tmp: &Path) -> String {
    let (head, tail) = TMPDIR_SET.split_at("niri-tasks".len());
    format!(
        "[ \"$TMPDIR\" = {} ] && [ -z \"${{CLAUDE_CODE_TMPDIR+x}}\" ] && printf '%s%s\\n' {head} {tail}",
        shell_quote(&tmp.display().to_string())
    )
}

/// `s` single-quoted for a POSIX shell, with any `'` in it closed, escaped
/// and reopened.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Claude as a named agent in `pane`, fenced in to refining a task rather
/// than doing it.
///
/// Not plan mode: approving a plan there means "go and implement it", and a
/// refined task's notes read exactly like a plan — so approval started the
/// task instead of saving it. The refine mod's write tool asks its own question instead, and the
/// file-editing tools are taken away so it cannot start the work either way.
/// `default` is explicit because the user's own default may be auto mode, whose
/// guard against starting the task is a classifier's judgement, not a rule.
///
/// What keeps it from prompting instead is `settings` (see
/// `refine::session_settings`): a Bash sandbox that stops commands writing
/// anywhere but the task database and their own temp folder, and allow
/// rules that state that fence (any Bash command, the Read tool anywhere
/// but secrets and hidden paths, the web), so nothing the sandbox permits
/// is asked about.
///
/// `mod_dir` is the refine mod (`refine::refine_mod_dir`), loaded for this
/// session only: it serves the one tool the skill writes the task with.
///
/// The timeout is doubled from herdr's 30s default: a cold Claude Code start
/// with hooks and plugins has been seen near 4s, and a slow disk should not
/// turn that into an error.
pub fn agent_start_claude_refiner(session: &str, name: &str, pane: &str, settings: &str, mod_dir: &Path) -> Vec<String> {
    let mut argv = cmd(
        session,
        &["agent", "start", name, "--kind", "claude", "--pane", pane, "--timeout", "60000", "--"],
    );
    argv.extend(refiner_flags(settings, mod_dir));
    argv
}

/// Claude as a named agent in `pane`, with no flags of ours but `settings`,
/// which hold only the task's status line: this session is meant to do the
/// work, so it runs in whatever mode the user runs Claude in.
pub fn agent_start_claude(session: &str, name: &str, pane: &str, settings: &str) -> Vec<String> {
    cmd(
        session,
        &["agent", "start", name, "--kind", "claude", "--pane", pane, "--timeout", "60000", "--", "--settings", settings],
    )
}

/// Wait for an agent to be ready for a prompt — for the user to answer what
/// it asked while starting, such as Claude's question whether to trust a
/// folder it has not seen. Ten minutes, since a person is the one being
/// waited on.
pub fn agent_wait_ready(session: &str, name: &str) -> Vec<String> {
    cmd(session, &["agent", "wait", name, "--until", "idle", "--timeout", "600000"])
}

/// A prompt herdr confirms Claude started on: `--wait` fails with
/// `agent_prompt_stalled` when no activity follows within five seconds — a
/// prompt swallowed by a Claude still finishing its start-up. The timeout only
/// bounds how long we watch it work; running past it means it arrived.
pub fn agent_prompt_confirmed(session: &str, name: &str, text: &str) -> Vec<String> {
    cmd(session, &["agent", "prompt", name, text, "--wait", "--timeout", "15000"])
}

/// herdr's error code out of its stderr JSON — `agent_prompt_stalled`,
/// `timeout` and the like — for callers that act on which error it was.
pub fn error_code(stderr: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(stderr)
        .ok()
        .and_then(|v| v["error"]["code"].as_str().map(str::to_string))
}

/// Run one herdr command and return its JSON, or herdr's failure with its
/// code and message: `Ok(Err((code, message)))`. Only failing to run herdr at
/// all is an `Err`.
///
/// herdr writes server errors as JSON on stderr with exit status 1, so a
/// failure carries herdr's own message rather than a bare status. A success
/// with no JSON on stdout is `Null`, not an error: only the callers that read
/// ids need a body, and they say so when it is missing.
pub fn run_coded(argv: &[String]) -> Result<std::result::Result<Value, (Option<String>, String)>> {
    let out = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .with_context(|| format!("could not run `{}` — is herdr installed?", argv[0]))?;
    if !out.status.success() {
        return Ok(Err((error_code(&out.stderr), error_message(&out.stderr))));
    }
    Ok(Ok(serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)))
}

/// An agent's lifecycle state from an `agent get` response: `idle`,
/// `working`, `blocked`, `done` or `unknown`.
pub fn agent_status(got: &Value) -> Option<String> {
    got["result"]["agent"]["agent_status"].as_str().map(str::to_string)
}

/// An agent's name from an `agent get` response, or `None` for one nobody
/// has named — a Claude started by hand rather than by `agent start`.
pub fn agent_name_of(got: &Value) -> Option<String> {
    got["result"]["agent"]["name"].as_str().map(str::to_string)
}

/// The names of the named agents in an `agent list` response. Unnamed ones
/// are left out: a task's agent is found by name.
pub fn agent_names(list: &Value) -> Vec<String> {
    list["result"]["agents"]
        .as_array()
        .map(|agents| agents.iter().filter_map(|a| a["name"].as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Every pane in a `pane list` response, in herdr's order. A pane with no
/// id is left out: nothing else can be asked about it.
pub fn panes(list: &Value) -> Vec<Pane> {
    list["result"]["panes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some(Pane {
                id: p["pane_id"].as_str()?.to_string(),
                focused: p["focused"].as_bool().unwrap_or(false),
                cwd: p["foreground_cwd"].as_str().or(p["cwd"].as_str()).map(PathBuf::from),
            })
        })
        .collect()
}

/// Open an existing git worktree as its own herdr workspace, grouped under
/// the repository's — the same registration the herdr-worktrunk plugin does
/// after worktrunk has made the checkout, so a worktree opened from a task
/// sits in the sidebar exactly like one opened from the plugin.
pub fn worktree_open(session: &str, repo: &Path, path: &Path, label: &str) -> Vec<String> {
    let repo = repo.display().to_string();
    let path = path.display().to_string();
    cmd(
        session,
        &["worktree", "open", "--cwd", &repo, "--path", &path, "--label", label, "--focus", "--json"],
    )
}

/// Type a command into a pane's shell and run it. How a step that needs a
/// terminal — worktrunk asking to approve a repo's hooks — gets one.
pub fn pane_run(session: &str, pane: &str, command: &str) -> Vec<String> {
    cmd(session, &["pane", "run", pane, command])
}

/// Wait up to `timeout` for `text` to show in a pane's recent output,
/// including what is there already. A miss fails with herdr's `timeout`.
pub fn pane_wait_output(session: &str, pane: &str, text: &str, timeout: Duration) -> Vec<String> {
    let ms = timeout.as_millis().to_string();
    cmd(session, &["pane", "wait-output", "--match", text, "--timeout", &ms, pane])
}

/// Give a pane a manual label, which herdr draws in the pane's border — on a
/// lone pane too with `ui.pane_borders = "always"`. How a task's Claude pane
/// says which task it is on. (`report-metadata --title` sets the pane's
/// terminal title instead, which no border shows.)
pub fn pane_rename(session: &str, pane: &str, label: &str) -> Vec<String> {
    cmd(session, &["pane", "rename", pane, label])
}

/// The source niri-tasks reports pane metadata under, so its tokens are its
/// own to set and clear.
pub const METADATA_SOURCE: &str = "niri-tasks";

/// Report display-only tokens on a pane, which a sidebar row can show as
/// `$name`. They stay until the pane closes.
pub fn pane_report_metadata(session: &str, pane: &str, tokens: &[(String, String)]) -> Vec<String> {
    let mut argv = cmd(session, &["pane", "report-metadata", pane, "--source", METADATA_SOURCE]);
    for (name, value) in tokens {
        argv.push("--token".to_string());
        argv.push(format!("{name}={value}"));
    }
    argv
}

/// herdr's error message out of its stderr, or the stderr itself when it is
/// not herdr's JSON (a usage error, say).
pub fn error_message(stderr: &[u8]) -> String {
    serde_json::from_slice::<Value>(stderr)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
        .unwrap_or_else(|| String::from_utf8_lossy(stderr).trim().to_string())
}

/// The new pane in a `tab create` or `workspace create` response.
pub fn root_pane_id(created: &Value) -> Option<String> {
    created["result"]["root_pane"]["pane_id"]
        .as_str()
        .map(str::to_string)
}

/// The workspace a `worktree open` response opened (or found already open) —
/// read so another tab can be opened in it.
pub fn opened_workspace_id(opened: &Value) -> Option<String> {
    opened["result"]["workspace"]["workspace_id"]
        .as_str()
        .map(str::to_string)
}

/// The tab a `tab create` or `workspace create` response made — read so a tab
/// can be closed again if starting Claude in it fails.
pub fn created_tab_id(created: &Value) -> Option<String> {
    created["result"]["tab"]["tab_id"].as_str().map(str::to_string)
}

/// Close a tab. Used, best-effort, to clean up a bare-shell tab left behind
/// when `agent start` fails in it — so a retry does not pile another one up
/// beside it.
pub fn tab_close(session: &str, tab_id: &str) -> Vec<String> {
    cmd(session, &["tab", "close", tab_id])
}

/// Every workspace in a `workspace list` response, id and label, in herdr's
/// order. A workspace missing either is left out: neither half is any use
/// without the other.
pub fn workspaces(list: &Value) -> Vec<Workspace> {
    list["result"]["workspaces"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| {
            Some(Workspace { id: w["workspace_id"].as_str()?.to_string(), label: w["label"].as_str()?.to_string() })
        })
        .collect()
}

/// The adapter that runs herdr, asks niri, sleeps and notifies for real.
pub(crate) struct Process;

impl Process {
    /// Run `argv` and read its JSON with `read`; herdr's refusal comes back as
    /// the inner `Err`. The outer one is failing to run herdr, or `read`
    /// finding the answer lacks an id the caller needs.
    fn call<T>(&self, argv: &[String], read: impl FnOnce(&Value) -> Result<T>) -> HerdrResult<T> {
        match run_coded(argv)? {
            Ok(value) => Ok(Ok(read(&value)?)),
            Err((code, message)) => Ok(Err(HerdrError { code, message })),
        }
    }
}

impl Port for Process {
    fn workspace_list(&self, s: &str) -> HerdrResult<Vec<Workspace>> {
        self.call(&workspace_list(s), |v| Ok(workspaces(v)))
    }
    fn workspace_create(&self, s: &str, dir: &Path, label: &str) -> HerdrResult<Created> {
        self.call(&workspace_create(s, dir, label), created)
    }
    fn tab_create(&self, s: &str, workspace: &str, dir: &Path, label: &str) -> HerdrResult<Created> {
        self.call(&tab_create(s, workspace, dir, label), created)
    }
    fn tab_close(&self, s: &str, tab: &str) -> HerdrResult<()> {
        self.call(&tab_close(s, tab), |_| Ok(()))
    }
    fn worktree_open(&self, s: &str, repo: &Path, path: &Path, label: &str) -> HerdrResult<Opened> {
        self.call(&worktree_open(s, repo, path, label), |v| {
            Ok(Opened {
                workspace: opened_workspace_id(v).context("herdr did not say which workspace it opened")?,
                pane: root_pane_id(v),
            })
        })
    }
    fn pane_run(&self, s: &str, pane: &str, command: &str) -> HerdrResult<()> {
        self.call(&pane_run(s, pane, command), |_| Ok(()))
    }
    fn pane_wait_output(&self, s: &str, pane: &str, text: &str, timeout: Duration) -> HerdrResult<()> {
        self.call(&pane_wait_output(s, pane, text, timeout), |_| Ok(()))
    }
    fn pane_rename(&self, s: &str, pane: &str, label: &str) -> HerdrResult<()> {
        self.call(&pane_rename(s, pane, label), |_| Ok(()))
    }
    fn pane_report_metadata(&self, s: &str, pane: &str, tokens: &[(String, String)]) -> HerdrResult<()> {
        self.call(&pane_report_metadata(s, pane, tokens), |_| Ok(()))
    }
    fn pane_list(&self, s: &str) -> HerdrResult<Vec<Pane>> {
        self.call(&pane_list(s), |v| Ok(panes(v)))
    }
    fn agent_get(&self, s: &str, target: &str) -> HerdrResult<Agent> {
        self.call(&agent_get(s, target), |v| Ok(Agent { name: agent_name_of(v), status: agent_status(v) }))
    }
    fn agent_list(&self, s: &str) -> HerdrResult<Vec<String>> {
        self.call(&agent_list(s), |v| Ok(agent_names(v)))
    }
    fn agent_focus(&self, s: &str, name: &str) -> HerdrResult<()> {
        self.call(&agent_focus(s, name), |_| Ok(()))
    }
    fn agent_rename(&self, s: &str, target: &str, name: &str) -> HerdrResult<()> {
        self.call(&agent_rename(s, target, name), |_| Ok(()))
    }
    fn agent_start(&self, s: &str, name: &str, pane: &str, claude: &Claude) -> HerdrResult<()> {
        let argv = match claude {
            Claude::Refiner { settings, mod_dir, .. } => agent_start_claude_refiner(s, name, pane, settings, mod_dir),
            Claude::Worker { settings } => agent_start_claude(s, name, pane, settings),
        };
        self.call(&argv, |_| Ok(()))
    }
    fn agent_wait_ready(&self, s: &str, name: &str) -> HerdrResult<()> {
        self.call(&agent_wait_ready(s, name), |_| Ok(()))
    }
    fn agent_prompt(&self, s: &str, name: &str, text: &str) -> HerdrResult<()> {
        self.call(&agent_prompt_confirmed(s, name, text), |_| Ok(()))
    }
    fn windows(&self) -> Result<Vec<WindowInfo>> {
        Ok(crate::niri::windows()?
            .into_iter()
            .map(|w| WindowInfo { id: w.id, app_id: w.app_id, title: w.title })
            .collect())
    }
    fn focus_window(&self, id: u64) -> Result<()> {
        crate::niri::focus_window(id)
    }
    fn spawn(&self, command: Vec<String>) -> Result<()> {
        crate::niri::spawn(command)
    }
    fn sleep(&self, d: Duration) {
        std::thread::sleep(d)
    }
    fn notify(&self, text: &str) {
        crate::notify::tasks(text)
    }
    fn herdr_installed(&self) -> bool {
        crate::programs::on_path(crate::programs::SESSION_MANAGER)
    }
    fn claim(&self, session: &str) -> Result<Claim> {
        let waiting = || self.notify(CLAIM_WAITING);
        Ok(Claim::new(claim_in(&claims_dir(), session, CLAIM_WAIT, CLAIM_POLL, waiting)?))
    }
    fn task_lock(&self, lock: super::TaskLock, task: &str, wait: Duration) -> Result<Option<Claim>> {
        Ok(task_lock_in(&claims_dir(), lock, task, wait, CLAIM_POLL)?.map(Claim::new))
    }
}

/// How long a launch waits for another one in the same session to finish
/// starting its Claude. A healthy one is done well inside this: up to 10s for
/// a stopped session to come up, and herdr's own 60s timeout on `agent
/// start`. What outlasts it is a start waiting on the user (a folder-trust
/// question, which can wait ten minutes) or something hung; failing then,
/// with a reason, beats a press of Refine that silently never does anything.
/// A holder that dies gives the lock up with its file, so a crash never
/// leaves anyone waiting this long.
const CLAIM_WAIT: Duration = Duration::from_secs(120);

/// How often a waiting launch tries the lock again.
const CLAIM_POLL: Duration = Duration::from_millis(100);

/// Where the claims' and setup locks' files live:
/// `$XDG_RUNTIME_DIR/niri-tasks`, which is per-user and per-boot, else the
/// temp folder, as the daemon's socket does.
fn claims_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("niri-tasks")
}

/// What a launch that has to wait for another says, once, so that a press
/// of Refine that waits does not look like one that did nothing.
const CLAIM_WAITING: &str = "Waiting for another launch in this session to start its Claude…";

/// Take `session`'s claim: an exclusive lock on `session-<name>.lock` in
/// `dir` (see [`lock_in`]), calling `waiting` once, the first time it is
/// found held; an error that says why once `wait` has passed.
pub(crate) fn claim_in(
    dir: &Path,
    session: &str,
    wait: Duration,
    poll: Duration,
    waiting: impl FnOnce(),
) -> Result<File> {
    // Through herdr's own naming rule, so a name from the environment can
    // never carry a `/` out of the folder; a name herdr accepts is unchanged.
    let name = format!("session-{}.lock", super::herdr_session_name(session));
    lock_in(dir, &name, wait, poll, waiting)?.with_context(|| {
        format!(
            "Another Refine or Start working in herdr session {session} has still not started its \
             Claude after {}s; it may be waiting for an answer in its tab. Try again once it has.",
            wait.as_secs()
        )
    })
}

/// Try `task`'s `lock`, which a setup or tests tab holds for its whole
/// life: an exclusive lock on `task-<uuid8>.<name>.lock` in `dir` (see
/// [`lock_in`]), `setup` or `tests`, or None when it is still held once
/// `wait` has passed. A zero `wait` tries once, which is how a launch looks
/// to see whether it is held.
pub(crate) fn task_lock_in(dir: &Path, lock: super::TaskLock, task: &str, wait: Duration, poll: Duration) -> Result<Option<File>> {
    // Through herdr's naming rule as a session's name is, so a task that is
    // not a uuid can never carry a `/` out of the folder.
    let name = format!("task-{}.{}.lock", super::herdr_session_name(&crate::names::uuid8(task)), lock.name());
    lock_in(dir, &name, wait, poll, || ())
}

/// [`task_lock_in`] for the setup lock, as its tests take it.
#[cfg(test)]
pub(crate) fn setup_lock_in(dir: &Path, task: &str, wait: Duration, poll: Duration) -> Result<Option<File>> {
    task_lock_in(dir, super::TaskLock::Setup, task, wait, poll)
}

/// An exclusive `flock` on `name` in `dir`, tried every `poll` until it is
/// had or `wait` has passed, calling `waiting` once, the first time it is
/// found held: the open, locked file, or None when it is still held at the
/// end. The lock goes with the returned file, when it is closed or this
/// process exits.
///
/// `flock` and not a lock file's mere existence, because the kernel drops it
/// with a holder that crashes: nothing stale is ever left to clean up. Tried
/// rather than blocked on, so the wait has an end.
///
/// It reads the clock and sleeps for real (`Instant`, `thread::sleep`)
/// rather than through the port's `sleep`, a conscious exception to the
/// design's Q16: this is the process adapter's own lock, under the port
/// rather than above it, and its tests race it on real threads in real time.
fn lock_in(dir: &Path, name: &str, wait: Duration, poll: Duration, waiting: impl FnOnce()) -> Result<Option<File>> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("could not make {}", dir.display()))?;
    let path = dir.join(name);
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("could not open {}", path.display()))?;
    let deadline = Instant::now() + wait;
    let mut waiting = Some(waiting);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                if let Some(say) = waiting.take() {
                    say();
                }
                std::thread::sleep(poll)
            }
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("could not lock {}", path.display()));
            }
        }
    }
}

/// `tab create` and `workspace create` both answer with the pane they made
/// and the tab it is in.
fn created(v: &Value) -> Result<Created> {
    Ok(Created { pane: root_pane_id(v).context("herdr did not say which pane it made")?, tab: created_tab_id(v) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// A scratch folder of this test's own, so no real runtime folder is
    /// touched and parallel tests never share a lock file.
    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("niritasks-claim-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// The real lock, raced from two threads, each opening the file itself:
    /// `flock` conflicts between separate opens even within one process, as
    /// it does between two `niritasks task refine` processes. The second
    /// claim is had only once the first is dropped.
    #[test]
    fn a_second_claim_waits_for_the_first_to_go() {
        let dir = scratch("race");
        let session = format!("race-test-{}", std::process::id());
        let first = claim_in(&dir, &session, Duration::from_secs(5), Duration::from_millis(10), || ()).unwrap();
        let (dir2, session2) = (dir.clone(), session.clone());
        let second = std::thread::spawn(move || {
            let held = claim_in(&dir2, &session2, Duration::from_secs(5), Duration::from_millis(10), || ()).unwrap();
            (Instant::now(), held)
        });
        std::thread::sleep(Duration::from_millis(300));
        assert!(!second.is_finished(), "the second claim must wait while the first is held");
        let released = Instant::now();
        drop(first);
        let (had, _held) = second.join().unwrap();
        assert!(had >= released, "the second claim was had before the first went");
        assert!(dir.join(format!("session-{session}.lock")).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A claim held past the wait is an error that says why, after the wait
    /// and not before it, and the lock is free again for whoever comes next
    /// once its holder goes.
    #[test]
    fn a_claim_held_too_long_is_given_up_on() {
        let dir = scratch("timeout");
        let session = format!("race-test-{}", std::process::id());
        let first = claim_in(&dir, &session, Duration::from_secs(5), Duration::from_millis(10), || ()).unwrap();
        let (dir2, session2) = (dir.clone(), session.clone());
        let started = Instant::now();
        let err = std::thread::spawn(move || {
            claim_in(&dir2, &session2, Duration::from_millis(200), Duration::from_millis(10), || ()).map(drop)
        })
        .join()
        .unwrap()
        .unwrap_err()
        .to_string();
        assert!(started.elapsed() >= Duration::from_millis(200), "gave up early");
        assert!(err.contains("has still not started its Claude"), "{err}");
        drop(first);
        claim_in(&dir, &session, Duration::from_millis(200), Duration::from_millis(10), || ()).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A launch that has to wait says so once, however many times it tries
    /// the lock, and one that does not wait says nothing.
    #[test]
    fn a_waiting_claim_says_so_once() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let dir = scratch("notice");
        let session = format!("race-test-{}", std::process::id());
        let said = AtomicU32::new(0);
        let first = claim_in(&dir, &session, Duration::from_secs(5), Duration::from_millis(10), || {
            said.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        assert_eq!(said.load(Ordering::SeqCst), 0, "a free lock is taken without a word");
        // About twenty tries in 200ms, all of them refused.
        let _ = claim_in(&dir, &session, Duration::from_millis(200), Duration::from_millis(10), || {
            said.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(said.load(Ordering::SeqCst), 1);
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A name herdr would refuse is folded by herdr's own rule, so it can
    /// never reach outside the claims' folder.
    #[test]
    fn a_claims_file_stays_in_its_folder() {
        let dir = scratch("name");
        let held = claim_in(&dir, "../escape", Duration::from_millis(100), Duration::from_millis(10), || ()).unwrap();
        assert!(dir.join("session-.._escape.lock").is_file());
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A setup lock is one holder's at a time; a zero wait tries once and
    /// does not wait; another task's is its own; and it is free again once
    /// its holder goes, as when a setup tab's process ends.
    #[test]
    fn a_setup_lock_is_exclusive_and_gone_with_its_holder() {
        let dir = scratch("setup");
        let task = "7cd9fd3a-d27b-4387-8249-aaf0d6785f90";
        let poll = Duration::from_millis(10);
        let first = setup_lock_in(&dir, task, Duration::ZERO, poll).unwrap().expect("a free lock is had");
        assert!(dir.join("task-7cd9fd3a.setup.lock").is_file());
        let started = Instant::now();
        assert!(setup_lock_in(&dir, task, Duration::ZERO, poll).unwrap().is_none(), "held by the first");
        assert!(started.elapsed() < Duration::from_millis(100), "a zero wait does not wait");
        assert!(setup_lock_in(&dir, "11111111-0000", Duration::ZERO, poll).unwrap().is_some());
        drop(first);
        // A wait, not one try: a child another test is spawning holds a copy
        // of the lock's descriptor until its exec, so the flock can outlive
        // the drop by a moment.
        let wait = Duration::from_secs(5);
        assert!(setup_lock_in(&dir, task, wait, poll).unwrap().is_some(), "free once its holder goes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A task's tests lock is a file of its own beside its setup lock, so
    /// a branch's test run and Start working's setup never shut each other
    /// out.
    #[test]
    fn a_tests_lock_is_apart_from_the_setup_lock() {
        let dir = scratch("tests");
        let task = "7cd9fd3a-d27b-4387-8249-aaf0d6785f90";
        let poll = Duration::from_millis(10);
        let setup = task_lock_in(&dir, super::super::TaskLock::Setup, task, Duration::ZERO, poll).unwrap();
        assert!(setup.is_some());
        let tests = task_lock_in(&dir, super::super::TaskLock::Tests, task, Duration::ZERO, poll).unwrap();
        assert!(tests.is_some(), "free while the setup lock is held");
        assert!(dir.join("task-7cd9fd3a.tests.lock").is_file());
        assert!(task_lock_in(&dir, super::super::TaskLock::Tests, task, Duration::ZERO, poll).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A setup tab that waits briefly gets the lock once a launch's quick
    /// look at it lets go.
    #[test]
    fn a_setup_lock_waited_for_is_had_once_let_go() {
        let dir = scratch("setup-wait");
        let task = "7cd9fd3a-0000";
        let first = setup_lock_in(&dir, task, Duration::ZERO, Duration::from_millis(10)).unwrap().unwrap();
        let dir2 = dir.clone();
        let second = std::thread::spawn(move || {
            setup_lock_in(&dir2, task, Duration::from_secs(5), Duration::from_millis(10)).unwrap().is_some()
        });
        std::thread::sleep(Duration::from_millis(100));
        drop(first);
        assert!(second.join().unwrap(), "the waiting tab got the lock");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A task that is not a uuid is folded by herdr's naming rule, so its
    /// lock file never reaches outside the claims' folder.
    #[test]
    fn a_setup_lock_file_stays_in_its_folder() {
        let dir = scratch("setup-name");
        let held = setup_lock_in(&dir, "../escape", Duration::ZERO, Duration::from_millis(10)).unwrap();
        assert!(held.is_some());
        assert!(dir.join("task-.._escap.setup.lock").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_call_names_its_session() {
        assert_eq!(workspace_list("alpha"), vec!["herdr", "--session", "alpha", "workspace", "list"]);
    }

    #[test]
    fn a_tab_opens_in_the_project_folder_and_takes_focus() {
        assert_eq!(
            tab_create("alpha", "w1", Path::new("/home/x/Projects/alpha"), "Refine: fix it"),
            vec![
                "herdr", "--session", "alpha", "tab", "create", "--workspace", "w1",
                "--cwd", "/home/x/Projects/alpha", "--label", "Refine: fix it", "--focus",
            ]
        );
    }

    #[test]
    fn a_workspace_is_created_when_the_session_has_none() {
        assert_eq!(
            workspace_create("alpha", Path::new("/p"), "Refine: x"),
            vec!["herdr", "--session", "alpha", "workspace", "create", "--cwd", "/p", "--label", "Refine: x", "--focus"]
        );
    }

    /// Claude's own arguments go after `--`, which is how herdr tells them
    /// from its own. No plan mode, and no tools that edit files: see
    /// [`agent_start_claude_refiner`] for why. The mod comes in by folder.
    #[test]
    fn claude_starts_unable_to_edit_files_or_plan() {
        assert_eq!(
            agent_start_claude_refiner("alpha", "task-0123abcd", "w1:p3", "{\"sandbox\":{}}", Path::new("/m/refine-mod")),
            vec![
                "herdr", "--session", "alpha", "agent", "start", "task-0123abcd",
                "--kind", "claude", "--pane", "w1:p3", "--timeout", "60000",
                "--", "--permission-mode", "default",
                "--disallowedTools", "Edit", "Write", "NotebookEdit", "EnterPlanMode", "ExitPlanMode",
                "--append-system-prompt", REFINER_SYSTEM_PROMPT,
                "--settings", "{\"sandbox\":{}}",
                "--plugin-dir", "/m/refine-mod",
            ]
        );
    }

    /// The tab's Claude arguments are one list, the ones after `--`, which
    /// an unattended run passes to `claude -p` itself, so the two fences
    /// cannot drift apart.
    #[test]
    fn the_refiner_flags_are_the_tabs_arguments_after_the_dashes() {
        let flags = refiner_flags("{\"sandbox\":{}}", Path::new("/m/refine-mod"));
        let argv = agent_start_claude_refiner("alpha", "task-0123abcd", "w1:p3", "{\"sandbox\":{}}", Path::new("/m/refine-mod"));
        let at = argv.iter().position(|a| a == "--").expect("herdr's --");
        assert_eq!(argv[at + 1..], flags[..]);
        assert_eq!(flags[..2], ["--permission-mode", "default"]);
        assert!(!flags.contains(&"plan".to_string()) && !flags.contains(&"auto".to_string()));
    }

    /// A refine's temp folder is exported in its pane's shell, quoted so a
    /// `'` in the path cannot end the string early, after unsetting any
    /// `CLAUDE_CODE_TMPDIR` the shell has, which Claude would prefer.
    #[test]
    fn the_temp_folder_is_exported_quoted() {
        assert_eq!(
            export_tmpdir(Path::new("/home/x/.cache/niri-tasks/refine-tmp/d9f76b94")),
            "unset CLAUDE_CODE_TMPDIR; export TMPDIR='/home/x/.cache/niri-tasks/refine-tmp/d9f76b94'"
        );
        assert_eq!(export_tmpdir(Path::new("/c/a'b/t")), "unset CLAUDE_CODE_TMPDIR; export TMPDIR='/c/a'\\''b/t'");
    }

    /// The check prints the marker only when `$TMPDIR` is the folder and
    /// `CLAUDE_CODE_TMPDIR` is unset, even to empty, and the line typed
    /// never holds the marker itself: herdr's `wait-output` searches the
    /// pane's screen, the echoed command included.
    #[test]
    fn the_temp_folder_check_prints_its_marker_only_when_set() {
        let tmp = Path::new("/c/a'b/t");
        let line = check_tmpdir(tmp);
        assert!(!line.contains(TMPDIR_SET), "{line}");
        let run = |tmpdir: Option<&str>, claude_tmpdir: Option<&str>| {
            let mut sh = std::process::Command::new("sh");
            sh.args(["-c", &line]).env_remove("TMPDIR").env_remove("CLAUDE_CODE_TMPDIR");
            if let Some(t) = tmpdir {
                sh.env("TMPDIR", t);
            }
            if let Some(t) = claude_tmpdir {
                sh.env("CLAUDE_CODE_TMPDIR", t);
            }
            String::from_utf8(sh.output().unwrap().stdout).unwrap()
        };
        assert_eq!(run(Some("/c/a'b/t"), None), format!("{TMPDIR_SET}\n"));
        assert_eq!(run(Some("/tmp"), None), "");
        assert_eq!(run(None, None), "");
        assert_eq!(run(Some("/c/a'b/t"), Some("/tmp")), "");
        assert_eq!(run(Some("/c/a'b/t"), Some("")), "");
    }

    #[test]
    fn waiting_for_pane_output_matches_text_with_a_timeout() {
        assert_eq!(
            pane_wait_output("alpha", "w1:p4", TMPDIR_SET, Duration::from_secs(10)),
            vec![
                "herdr", "--session", "alpha", "pane", "wait-output", "--match", "niri-tasks-tmpdir-set",
                "--timeout", "10000", "w1:p4",
            ]
        );
    }

    #[test]
    fn a_worktree_opens_as_its_own_focused_workspace() {
        assert_eq!(
            worktree_open("alpha", Path::new("/p/alpha"), Path::new("/w/alpha/task-x-1234abcd"), "task/x-1234abcd"),
            vec![
                "herdr", "--session", "alpha", "worktree", "open", "--cwd", "/p/alpha",
                "--path", "/w/alpha/task-x-1234abcd", "--label", "task/x-1234abcd", "--focus", "--json",
            ]
        );
    }

    /// The working Claude runs as the user runs Claude: the only flag of
    /// ours is its status line, in settings of its own.
    #[test]
    fn a_working_claude_starts_with_only_its_status_line() {
        assert_eq!(
            agent_start_claude("alpha", "work-1234abcd", "w2:p1", r#"{"statusLine":{}}"#),
            vec![
                "herdr", "--session", "alpha", "agent", "start", "work-1234abcd",
                "--kind", "claude", "--pane", "w2:p1", "--timeout", "60000", "--",
                "--settings", r#"{"statusLine":{}}"#,
            ]
        );
    }

    /// Waiting on the user to answer whatever Claude asked at startup: ten
    /// minutes, and only `idle` counts as ready.
    #[test]
    fn waiting_for_an_agent_is_until_idle_with_a_long_timeout() {
        assert_eq!(
            agent_wait_ready("alpha", "work-1234abcd"),
            vec!["herdr", "--session", "alpha", "agent", "wait", "work-1234abcd", "--until", "idle", "--timeout", "600000"]
        );
    }

    /// `--wait` makes herdr confirm Claude actually started on the prompt;
    /// the short timeout only bounds how long we watch it work.
    #[test]
    fn a_confirmed_prompt_waits_briefly() {
        assert_eq!(
            agent_prompt_confirmed("alpha", "work-1", "go"),
            vec!["herdr", "--session", "alpha", "agent", "prompt", "work-1", "go", "--wait", "--timeout", "15000"]
        );
    }

    /// herdr puts a machine-readable code beside the message on stderr.
    #[test]
    fn a_herdr_error_code_is_read_from_stderr() {
        let stderr = br#"{"id":"cli:agent:prompt","error":{"code":"agent_prompt_stalled","message":"no activity"}}"#;
        assert_eq!(error_code(stderr).as_deref(), Some("agent_prompt_stalled"));
        assert_eq!(error_code(b"usage: herdr"), None);
    }

    /// Shape from herdr 0.9.1's `agent get`.
    #[test]
    fn an_agents_status_is_read_from_agent_get() {
        let v: Value = serde_json::from_str(r#"{"result":{"agent":{"agent_status":"blocked","name":"work-1"}}}"#).unwrap();
        assert_eq!(agent_status(&v).as_deref(), Some("blocked"));
        assert_eq!(agent_status(&Value::Null), None);
    }

    #[test]
    fn a_command_is_run_in_a_pane_by_id() {
        assert_eq!(
            pane_run("alpha", "w1:p4", "echo hi"),
            vec!["herdr", "--session", "alpha", "pane", "run", "w1:p4", "echo hi"]
        );
    }

    #[test]
    fn a_pane_is_labelled_by_its_manual_name() {
        assert_eq!(
            pane_rename("alpha", "w2:p1", "Work #61 · fix the peek"),
            vec!["herdr", "--session", "alpha", "pane", "rename", "w2:p1", "Work #61 · fix the peek"]
        );
    }

    /// One report, under niri-tasks' own source, so nothing another reporter
    /// sets is touched.
    #[test]
    fn a_panes_task_tokens_are_reported_under_niri_tasks() {
        let tokens = vec![("task_id".to_string(), "61".to_string()), ("task".to_string(), "fix = peek".to_string())];
        assert_eq!(
            pane_report_metadata("alpha", "w2:p1", &tokens),
            vec![
                "herdr", "--session", "alpha", "pane", "report-metadata", "w2:p1", "--source", "niri-tasks",
                "--token", "task_id=61", "--token", "task=fix = peek",
            ]
        );
    }

    /// Shape from herdr 0.9.1's `worktree open --json`.
    #[test]
    fn an_opened_worktrees_workspace_is_read_from_the_response() {
        let v: Value = serde_json::from_str(
            r#"{"result":{"already_open":false,"root_pane":{"pane_id":"w2:p1"},"workspace":{"workspace_id":"w2"}}}"#,
        )
        .unwrap();
        assert_eq!(opened_workspace_id(&v).as_deref(), Some("w2"));
        assert_eq!(root_pane_id(&v).as_deref(), Some("w2:p1"));
    }

    /// The standing instruction says the three things that matter: refine,
    /// never do; the one write; and only once the user approves.
    #[test]
    fn the_standing_instruction_forbids_doing_the_task() {
        assert!(REFINER_SYSTEM_PROMPT.contains("not doing it"));
        assert!(REFINER_SYSTEM_PROMPT.contains("Never carry out"));
        assert!(REFINER_SYSTEM_PROMPT.contains("only write is the task update"));
        assert!(REFINER_SYSTEM_PROMPT.contains("approves"));
    }

    #[test]
    fn agent_lookups_go_by_name() {
        assert_eq!(agent_get("a", "task-1"), vec!["herdr", "--session", "a", "agent", "get", "task-1"]);
        assert_eq!(agent_focus("a", "task-1"), vec!["herdr", "--session", "a", "agent", "focus", "task-1"]);
    }

    /// Shapes copied from herdr 0.9.1's real responses.
    #[test]
    fn ids_are_read_from_herdr_responses() {
        let list: Value = serde_json::from_str(
            r#"{"id":"cli:workspace:list","result":{"type":"workspace_list","workspaces":[{"workspace_id":"w1","label":"hansard"}]}}"#,
        ).unwrap();
        assert_eq!(workspaces(&list), vec![Workspace { id: "w1".into(), label: "hansard".into() }]);

        let empty: Value = serde_json::from_str(
            r#"{"id":"cli:workspace:list","result":{"type":"workspace_list","workspaces":[]}}"#,
        ).unwrap();
        assert!(workspaces(&empty).is_empty());

        let created: Value = serde_json::from_str(
            r#"{"id":"cli:tab:create","result":{"root_pane":{"pane_id":"w1:p2","tab_id":"w1:t2"},"tab":{"tab_id":"w1:t2"},"type":"tab_created"}}"#,
        ).unwrap();
        assert_eq!(root_pane_id(&created).as_deref(), Some("w1:p2"));
    }

    #[test]
    fn a_tab_is_closed_by_id() {
        assert_eq!(
            tab_close("alpha", "w1:t2"),
            vec!["herdr", "--session", "alpha", "tab", "close", "w1:t2"]
        );
    }

    /// Shapes copied from herdr 0.9.1's real responses, like `ids_are_read_…` above.
    #[test]
    fn workspaces_and_tab_id_are_read_from_herdr_responses() {
        let list: Value = serde_json::from_str(
            r#"{"id":"cli:workspace:list","result":{"type":"workspace_list","workspaces":[{"workspace_id":"w1","label":"niri-tasks","focused":false},{"workspace_id":"wF","label":"task/fix-it-6a970973","focused":true}]}}"#,
        ).unwrap();
        let labels: Vec<String> = workspaces(&list).into_iter().map(|w| w.label).collect();
        assert_eq!(labels, vec!["niri-tasks", "task/fix-it-6a970973"]);

        let created: Value = serde_json::from_str(
            r#"{"id":"cli:tab:create","result":{"root_pane":{"pane_id":"w1:p2","tab_id":"w1:t2"},"tab":{"tab_id":"w1:t2"},"type":"tab_created"}}"#,
        ).unwrap();
        assert_eq!(created_tab_id(&created).as_deref(), Some("w1:t2"));
    }

    #[test]
    fn server_errors_are_read_from_the_json_herdr_writes_to_stderr() {
        let stderr = br#"{"id":"cli:agent:get","error":{"code":"agent_not_found","message":"agent target task-nope not found"}}"#;
        assert_eq!(error_message(stderr), "agent target task-nope not found");
        assert_eq!(error_message(b"usage: herdr ...\n"), "usage: herdr ...", "non-JSON passes through");
    }

    /// By pane id, which is what a process inside the pane knows itself by.
    #[test]
    fn an_agent_is_renamed_by_its_pane() {
        assert_eq!(
            agent_rename("alpha", "w1:p2", "work-1234abcd"),
            vec!["herdr", "--session", "alpha", "agent", "rename", "w1:p2", "work-1234abcd"]
        );
    }

    /// Shape from herdr 0.9.1's `agent get`. A Claude started by hand, which
    /// nobody has named, has no `name` at all.
    #[test]
    fn an_agents_name_is_read_from_agent_get() {
        let named: Value =
            serde_json::from_str(r#"{"result":{"agent":{"agent":"claude","name":"work-1","pane_id":"w7:p1"}}}"#).unwrap();
        assert_eq!(agent_name_of(&named).as_deref(), Some("work-1"));
        let unnamed: Value =
            serde_json::from_str(r#"{"result":{"agent":{"agent":"claude","pane_id":"w7:p1"}}}"#).unwrap();
        assert_eq!(agent_name_of(&unnamed), None);
    }

    #[test]
    fn agents_are_listed_per_session() {
        assert_eq!(agent_list("alpha"), vec!["herdr", "--session", "alpha", "agent", "list"]);
    }

    /// Shape from herdr 0.9.1's `agent list`. An unnamed agent is skipped:
    /// nothing can be looked up by a name it does not have.
    #[test]
    fn agent_names_are_read_from_agent_list() {
        let list: Value = serde_json::from_str(
            r#"{"id":"cli:agent:list","result":{"agents":[
                {"agent":"claude","name":"task-6b57114f","pane_id":"w1:pD"},
                {"agent":"claude","pane_id":"w1:p3"},
                {"agent":"claude","name":"work-c53b6e3d","pane_id":"w6:p1"}
            ],"type":"agent_list"}}"#,
        )
        .unwrap();
        assert_eq!(agent_names(&list), vec!["task-6b57114f", "work-c53b6e3d"]);
        assert!(agent_names(&Value::Null).is_empty());
    }

    #[test]
    fn workspaces_read_id_and_label_in_order() {
        let list: Value = serde_json::from_str(
            r#"{"result":{"workspaces":[{"workspace_id":"w1","label":"alpha"},{"workspace_id":"w2","label":"task/x"}]}}"#,
        )
        .unwrap();
        assert_eq!(
            workspaces(&list),
            vec![
                Workspace { id: "w1".into(), label: "alpha".into() },
                Workspace { id: "w2".into(), label: "task/x".into() },
            ]
        );
        assert!(workspaces(&Value::Null).is_empty());
    }

    #[test]
    fn panes_are_listed_per_session() {
        assert_eq!(pane_list("alpha"), vec!["herdr", "--session", "alpha", "pane", "list"]);
    }

    /// Shape from herdr 0.9.3's `pane list`. The folder is the foreground
    /// process's, where a shell has cd'd to, else the one the pane started
    /// in; a pane with no id is left out.
    #[test]
    fn panes_are_read_from_pane_list() {
        let list: Value = serde_json::from_str(
            r#"{"id":"cli:pane:list","result":{"panes":[
                {"agent":"claude","cwd":"/a","focused":false,"foreground_cwd":"/a/sub","pane_id":"w1:p2A","tab_id":"w1:t1H","workspace_id":"w1"},
                {"agent_status":"unknown","cwd":"/b","focused":true,"pane_id":"w2B:p2","tab_id":"w2B:t1","workspace_id":"w2B"},
                {"cwd":"/c","focused":false}
            ]}}"#,
        )
        .unwrap();
        assert_eq!(
            panes(&list),
            vec![
                Pane { id: "w1:p2A".into(), focused: false, cwd: Some("/a/sub".into()) },
                Pane { id: "w2B:p2".into(), focused: true, cwd: Some("/b".into()) },
            ]
        );
        assert!(panes(&Value::Null).is_empty());
    }
}
