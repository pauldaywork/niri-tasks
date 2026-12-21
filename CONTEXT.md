# niri-tasks

Workspace-scoped Taskwarrior for niri: a workspace's name decides which tasks
belong to it. The vocabulary below exists because "the workspace", "the tag"
and "what's on screen" are easy to blur, and each surface this tool draws has
been called several things.

## Language

### Scoping

**Workspace tag**:
The Taskwarrior tag derived from a niri workspace's name — lowercased, with
every run of other characters collapsed to `_`. An unnamed workspace has none.
In the code, `workspace::Workspace` is a named workspace whose name folds to a
usable tag, built once per command by the focused, session or caller policy;
`dirs::Dirs` is where its folder, and the home, data and cache folders, come
from.
_Avoid_: project, label, context (Taskwarrior has its own contexts)

**Focused workspace**:
The one workspace, across all monitors, that has keyboard focus. Keybinds file
tasks under its workspace tag.
_Avoid_: current workspace (ambiguous with active)

**Active workspace**:
The workspace a given monitor is showing. Every monitor has one; only one of
them is also the focused workspace.
_Avoid_: visible workspace, current workspace

**Session**:
The herdr session a workspace's project terminal attaches to: one per
workspace, where that workspace's agents and terminals run. Refine, Start
working and the Go to list's sessions each open a task's tab or agent in it.
Refine and Start working (and a hand-started Claude marking its task active)
also label that agent's pane with the task, `Refine #61 · …` or `Work #61 · …`,
in its border. A pane inside a session knows which one it is in without asking
what is focused.
In the code, `session::Session` opens a workspace's session and finds or
starts the Claude in it, and `Session::named` knows a session by name alone,
for the pane link and the panel's agent list. Nothing outside the `session`
module talks to herdr.
_Avoid_: project (the project list's word), terminal (the window showing it), herdr
workspace (a session has several of those)

**Active task**:
A started pending task on a workspace tag. A tag can have several at once,
one per agent working a task in its own worktree; making one active leaves the
others alone.
_Avoid_: current task, in-progress task

**Planned task**:
A pending task the `refine-task` skill has worked up into a plan — a sharper
description and a consolidated set of notes — marked with the `+planned` tag
and a filled dot on its task card.
_Avoid_: ready (Taskwarrior's `+READY` means something else), refined, groomed

**Refine report**:
HTML slides explaining a task's plan — what changes, what needs the reader's
judgement, diagrams, the files and the checks — made by a refine session when
the user chooses Show me a report first, or by a Report session from a planned
task card's Generate report, in its Go to list, on the plan the task already
holds. It is saved under the reviews folder, with a Markdown twin,
`<report>.md`, beside it: the slides are built from the twin, and herdr's
task-docs plugin opens it in plannotator-tui. It is linked from the task's
notes as `Report: <path>`; once linked, the card's dot becomes the report
icon, its Go to list's Open report opens it, and
`niritasks task report <uuid> --fresh` builds another.
_Avoid_: plan report, explainer

**Branch report**:
An HTML deck, with its Markdown twin, of what a task's worktree branch has
changed so far, how it works and how it is tested, built by an Explain
branch session (the `report-branch` skill) from the branch's commits and diff
against its merge-base with the default branch, and the test suite as it
ran before that session (see Tests before the report). It shares the
refine report's renderer and styles, in its own slide order: hot spots,
the commit story, a changes map, the test suite, the new tests and plan
vs done. Linked from the task's notes as `Branch report: <path>`, never
`Report:`, so the plan's report stays the task's report; the Go to
list's Branch report opens it, and
`niritasks task report <uuid> --branch --fresh` builds another.
_Avoid_: diff report, review report

**Tests before the report**:
The run Explain branch makes first, in a `Tests:` tab in the task's worktree,
so the branch session's sandbox never has to stop a suite. The command is the
project's `git config niri-tasks.test '<command>'`, run with `sh -c`; without
one, `tests/all.sh` with `NIRITASKS_HEADLESS=1` (this repo's, which skips the
e2e suites), else nothing runs and the session runs what it can itself. It runs
as you, outside the sandbox, and its log and a results file
(`branch-<uuid8>-<stamp>-tests.{log,json}`, in the reviews folder) are passed
to `report-branch` as its third argument, which reads them and runs no suite.
A failing run does not stop the report; it is what the report describes.
_Avoid_: pre-flight, CI run

**Plan note**:
A `Plan: docs/superpowers/plans/<file>.md` note on a task worked through Start
working, linking the implementation plan the `writing-plans` skill saved, the
way a refine report is linked by `Report: <path>`; a spec, when one is written,
is linked the same way as `Spec: docs/superpowers/specs/<file>.md`. The path is
repo-relative, so it holds once the worktree is gone. The worktree's Claude
adds it when it saves the plan, and `finish-worktree` adds any the branch added
that the task doesn't yet carry. Added with `niritasks task note`, never raw
`task annotate`.
_Avoid_: plan link, plan annotation

**Up next task**:
A pending task marked as the one to do next, with Taskwarrior's own `+next`
tag, from Up next on its action row. Its task card is
yellow and sits directly under the active tasks, above any priority, unless
it is active itself (green) or waiting; the tag adds urgency, so `task next` lifts it too. Up next again takes the mark off.
_Avoid_: priority, starred, pinned

**Processing task**:
A pending task an unattended refine — `niritasks task refine <uuid>
--unattended`, the task box's Add & all — is planning, marked with the
`+processing` tag from before its first Claude run until the run ends,
however it ends. Its task card is dimmed, with an hourglass, and has no
action row, its hint reading Planning in the background; Refine, Report and
Start working refuse it at the CLI too. A tag a killed run left is cleared
with `task <uuid8> modify -processing`.
_Avoid_: busy, locked, running (an active task is the one being worked)

### On screen

**Task panel**:
The task cards on a monitor's right edge, for that monitor's active
workspace. Tucked away it shows one card at most, the peek, which slides out
when hovered; Mod+Alt+Ctrl+T hands it the keyboard, which moves it to the
middle of the screen with every pending task of the workspace under its filter
tabs, until the keyboard is given back.
_Avoid_: pill, overlay, widget, sidebar, drawer

**Task card**:
One task in the task panel, drawn like a notification: a status icon, its
whole description wrapped and, at its right end, how long ago the task was
added (5m, 3h, 2d, 4w), above its action row while it has focus, or always
on the peek. The cards run
active, then up next, then by Taskwarrior priority, newest first, with blocked
tasks under the rest. A finished task's card, on the Finished tab alone, is
dimmed, carries a check, and counts its age from when the task was finished.
A processing task's card is dimmed too, carries an hourglass, and has no
action row.
While the task panel has the keyboard, Enter or a click on a card's body shows,
dimmed under its description, the task's id and uuid on one line (`#48 ·
<uuid>`, the uuid alone on a finished task, which has no id) and then its
notes, one per note, until a second press, a press on another card's body
(one card shows its notes at a time) or the keyboard is given back.
Showing them moves the focus to that card's body, its action row and hint
with it; hiding them leaves the focus where it is. The id line and notes
together grow to about twelve lines (`NOTES_MAX_PX`), past which they scroll
inside that height by wheel, touchpad or scrollbar.
The peek's card shows its id line and notes all the time, and a click on its
body changes nothing.
_Avoid_: row (the action row is part of a card), item, block

**Task action**:
One thing that can be done to a task — Go to…, Back to list, Start working,
Refine, Edit, Up next, Complete, Move to workspace, Stop, Waiting or Remove —
with its words, its icon and the `niritasks` command it runs; Go to… runs
none, opening the task's Go to list. Up next reads as the step it takes: Not
up next on a task already up next. Which ones a task gets goes by its state:
a processing task gets none, a waiting task gets only Go to…, Back to list,
Edit, Complete, Move to workspace and Remove, a finished one only Go to…,
Back to list, Edit and Remove, and Back to list reopens a finished one. The
action row shows them, all but Refine, which the Go to list has and
Ctrl+Enter runs.
_Avoid_: command (the CLI's word), button, verb

**Action row**:
The buttons along the focused task card's bottom edge while the task panel has
the keyboard, and along the peek's card always; the other cards hide theirs —
Go to… first, then Start working,
Edit, Up next, Complete, Move to workspace, Stop, Waiting and Remove,
an active task getting Stop in place of Start working, a waiting task getting
just Go to…, Back to list, Edit, Complete, Move to workspace and Remove, and a
finished one just Go to…, Back to list, Edit and Remove, and a card being
planned in the background (a processing one) getting no row at all — each
running its task action's `niritasks` command, Go to… opening the Go to list.
On the peek they are clicked while herdr keeps the keyboard; Go to… and Move
to workspace, whose lists the keyboard drives, take it on that card first.
Enter or a click on the card's body shows or hides the task's id, uuid and
notes instead (see Task card).
After the buttons, dimmed, the hint names the keys that change from card to
card: the focused button's, or on the card's body, `Space: view
notes` or `Space: hide notes`; and what Ctrl+Enter does to the task: Refine
until it has a plan, then Start working, and Go to session (its Claude) once
it is being worked with a live Claude. The keys every card shares, Enter or
Space and Ctrl+Delete, are on a line under the list instead.
_Avoid_: toolbar, button bar, quick actions

**Filter tab**:
One of the tabs above the task cards while the task panel has the keyboard —
All, Active, Planned, To refine, Waiting and Finished — narrowing the cards to
the tasks it names, and shown only while it has any, All apart. A filter, not a
status: a started task is under Active and neither Planned nor To refine, To
refine is every unstarted task that is not a planned task, and a waiting task is
under Waiting alone. Finished lists the workspace's last 12 completed tasks, the
most recently finished first, and a finished task is under it alone. The Waiting
tab alone has Clear all (Ctrl+Shift+Delete), on a strip under the tab bar, which
deletes every task under it on a second press, as Remove does one. The Ideas tab
after them is not one.
_Avoid_: tab alone (Tab is also a key), category, view, status

**Ideas tab**:
The last tab above the task cards while the task panel has the keyboard,
after Finished and always shown: in place of the cards, one large text area,
the workspace's notepad for ideas that are not tasks yet, kept per workspace
tag in `$XDG_DATA_HOME/niri-tasks/ideas/<tag>.md`. Not a filter tab: it shows
no cards, and while it is picked every key is typing but Escape, which goes
back to the task list on the tab picked before it, keeping the keyboard, and
Ctrl+[ and Ctrl+], which switch tab. 7 picks it, as ] does from the last
filter tab. Saved a second after typing stops, and again on leaving it or
giving the keyboard back.
_Avoid_: notes (a note row is a task's), scratchpad, memo

**Peek**:
What the task panel shows on its monitor's edge while tucked away: the one
card of the task herdr's focused pane runs, found by the pane's agent name or
its branch as herdr's task-docs plugin finds it, drawn whole (its id line,
notes and action row), with only its left 30px showing until the pointer
slides it out. herdr's task-docs plugin sets it with `niritasks task peek
--focused` as a pane, a tab or a workspace is selected, and the daemon asks
the same of each shown workspace's herdr session itself whenever a monitor
switches workspace, and when it starts; it keeps it per workspace tag.
Nothing shows when that pane runs no task, the session is not running, or the
task is not pending on that workspace. It never takes the keyboard itself.
_Avoid_: sliver, handle, tab, hover card

**Project list**:
What the task panel shows in place of the task cards for picking a
`~/Projects` folder, drawn like task cards under a line saying what it is
for, with a text field above them that narrows them to fzf's matches as you
type. Up and Down move the highlight and Enter or a click picks. Move to
workspace lists every folder but the task's own workspace's, and moves the
task there; Escape clears the text, then goes back to the cards on the same
card. Both list the folders most recently worked on first: the newest mtime
of the folder, its `.git/index` and its `.git/logs/HEAD`, ties in name
order. Each folder row shows how long ago it was worked on, right-aligned
and dimmed, in a task card's age format (`5m`, `3h`, `2d`, `4w`); a marked
row keeps it, and a folder with no readable time and a GitHub repo show
none. Each folder's time is read when the list opens; its age is worked out
again whenever the list redraws, but does not tick on by itself. Mod+Alt+W
lists every folder and then the GitHub repos not cloned yet, and opens the
one picked on its own named workspace, cloning a repo first. On that list
Tab marks the highlighted row, shown with a check and a tint, and moves
down; Enter or a click then opens every marked row in turn. When nothing
matches, the line under the title says what Enter will do with the text,
opening, making or cloning, decided by the same rule `project open` acts
on. It shows with no task and on an unnamed workspace, and Escape clears
the text, then closes the panel.
_Avoid_: picker, menu, folder list

**Go to list**:
What the task panel shows in place of the task cards when a card's Go to… is
pressed: what else can be done with that task and where it can be gone to,
drawn like task cards under a line naming it — Refine or Redo refine, Grill
me, Get started or Back to worktree, Get started with review, Generate or
Regenerate report, Explain branch, Open report, Branch report, Planning doc, Design spec, Go to refine
session, Go to work session, Open worktree folder, Open in VS Code, and Read
aloud or Stop reading aloud — each row only when it applies: refining,
starting, reports built and sessions on a task on the list, Get started
with review only before the task is started, Explain branch
whenever the task has a worktree (Back to worktree giving way to Go to work
session while that Claude runs), the documents when its notes link them
(`Report:`, `Plan:`, `Spec:`), the worktree when it has one, VS Code when
installed, reading aloud always. Each document's row shows how old it is at
its right end, dimmed as a card's age is: from the note linking it, else the
file's last change; worked out as the list is drawn, never saved. Rows of a
kind share a colour: a Claude on the plan (Refine, Grill me, Generate
report, Explain branch) mauve, Get started and Get started with review
green, a running Claude blue, the documents (Open report, Branch report, Planning doc, Design spec) yellow,
the worktree and VS Code sapphire, Read aloud pink. No text field: Up and
Down move the highlight, Enter or a click runs the row's `niritasks` command and gives the keyboard
back (Read aloud keeps it), and Escape goes back to the card. A `Spec:` or
`Plan:` path is the repository's, read in the task's worktree while it has
one, else the workspace's `~/Projects` folder. Every Markdown document a
task links opens in a VS Code instance of its own, never the user's VS Code
or xdg-open; a refine report's HTML opens in a new browser window, moved to
the task's workspace. In the code, `panel::goto`.
_Avoid_: menu, popup, jump list

**Mode**:
Which of four screens the task panel is showing while it has the keyboard:
Tasks (the task cards under their filter tabs), Ideas (the notepad),
Projects (the project list) or GoTo (a card's Go to list). Without the
keyboard it is always on Tasks. In
the code, `PanelState::mode`.
_Avoid_: view, screen (in code), state

**Choice**:
What `project open` does with a name, and so what Enter on the project list
will do with what is typed: open a folder that exists, make a new one, clone
a GitHub repo not cloned yet, refuse it, or nothing. One function decides it
(`Projects::choice`), for the panel's hint and the CLI alike; a name that is
one of your repos and not a folder clones.
_Avoid_: resolution, selection, pick (the act of choosing a row)

**Task box**:
The GTK window for adding a task or editing one — its description and its
note rows. Edit and Note open the same box. When adding, two more buttons:
Add & refine (Ctrl+Shift+Enter) adds the task and refines it straight away
in a herdr tab, and Add & all, with no key, adds it and plans and reports it
unattended in the background (see Processing task); Mod+Alt+Shift+T opens
the box with Add & refine as the default.
Only one is ever open: asking for another brings the open one forward.
One a task card's Edit opened hands the keyboard back to that task panel as
it closes, on the same tab and card.
_Avoid_: dialog, prompt

**Note row**:
One note in the task box: its text, wrapping and editable in place, its date,
and an × to delete it.
_Avoid_: line, annotation (Taskwarrior's word for what a note row is saved as)
