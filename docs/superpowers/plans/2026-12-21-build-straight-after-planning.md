# Build Straight After Planning Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Get started plans the task and then builds it with subagents, asking nothing; a new `--review-plan` flag, and a Go to… row "Get started with review", stop after the plan for approval.

**Architecture:** `plan_prompt` in `src/work.rs` gains a `review: bool` and ends with one of two sentences: build straight away with `superpowers:subagent-driven-development`, or stop and wait for approval. The bool comes from a new `--review-plan` flag on `niritasks task start`, threaded `main.rs` → `work::launch` → the setup tab's `task start --here` command → `set_up_here` → `set_up` → `start_working` → `plan_prompt`. The panel's Go to list (`src/panel/goto.rs`) gets an `Item::StartReview` running `task start <uuid> --review-plan`.

**Tech Stack:** Rust (clap, the crate's own panel code), Markdown docs.

**Spec:** Taskwarrior task `1dab6719-29f6-4be0-9874-dbb369eef99f` (read it with `task rc.json.array=on 1dab6719-29f6-4be0-9874-dbb369eef99f export`; its description and notes are the spec).

## Global Constraints

- Default (no flag): no stop. Once the plan is saved and linked, Claude goes straight to `superpowers:subagent-driven-development` without offering a choice.
- The opt-in is a CLI flag, `--review-plan` on `niritasks task start` — not a tag.
- With the flag: Claude stops once the plan is saved and linked, says the plan is ready for review, and waits for approval before building.
- On a task already started (Back to worktree, its Claude still live) the flag does nothing.
- Go to row: `Item::StartReview`, label exactly `Get started with review`, right after `Start` in `Item::ALL`, `Group::Work`, its own glyph, args `["task","start",uuid,"--review-plan"]`.
- `StartReview` shows only when: on the list, no work Claude live (`!has_work`), and not active.
- No new notification; no keyboard shortcut or action-row button; the superpowers skills are not changed.
- Tests run via `bash tests/container.sh`, never `tests/all.sh` on the desktop. `cargo test --lib <filter>` is fine locally for the red/green loop.

---

## File Structure

- `src/work.rs` — `plan_prompt(uuid, review)`, and the `review` bool threaded through `launch`, `set_up_here`, `set_up`, `start_working`; its unit test.
- `src/main.rs` — `--review-plan` on `TaskCommand::Start`, passed to `work::launch` / `work::set_up_here`.
- `tests/typed_task_number.rs` — integration check that the flag reaches the setup command and the prompt.
- `src/panel/goto.rs` — `Item::StartReview` and its tests.
- `README.md`, `CONTEXT.md` — document the flag, the new default and the row.

---

### Task 1: `--review-plan` reaches the plan prompt; the default builds straight away

**Files:**
- Modify: `src/work.rs:70-88` (`plan_prompt` and its doc comment), `src/work.rs:224-255` (`launch`), `src/work.rs:296-309` (`start_working`), `src/work.rs:337-345` (`set_up_here`), `src/work.rs:373-398` (`set_up`), test at `src/work.rs:463-469`
- Modify: `src/main.rs:310-328` (`Start` variant), `src/main.rs:614-629` (its dispatch)
- Test: `tests/typed_task_number.rs:212-235`
- Docs: `README.md:111-113`, `README.md:638-641`

**Interfaces:**
- Produces: `pub fn plan_prompt(uuid: &str, review: bool) -> String`; `pub fn launch(ws: &Workspace, t: &task::Task, review: bool) -> Result<()>`; `pub fn set_up_here(workspace: &str, uuid: &str, review: bool) -> Result<()>`; CLI `niritasks task start <uuid> [--review-plan]` (Task 2's Go to row runs it).

- [ ] **Step 1: Write the failing unit test**

In `src/work.rs`, in `the_branch_is_named_after_the_task`, replace the `plan_prompt` assertion with:

```rust
        let plan = "/superpowers:writing-plans Plan Taskwarrior task u-1. Read it with `task rc.json.array=on u-1 export`; its description and notes are the spec. Once the plan is saved, link it from the task with `niritasks task note u-1 \"Plan: <path relative to the repo root>\"`, and any spec you write with `niritasks task note u-1 \"Spec: <path relative to the repo root>\"`; never raw `task annotate`.";
        assert_eq!(
            plan_prompt("u-1", false),
            format!("{plan} Then build it straight away with superpowers:subagent-driven-development, without offering a choice of how to execute it.")
        );
        assert_eq!(
            plan_prompt("u-1", true),
            format!("{plan} Then stop: say the plan is ready for review, and wait for approval before building it with superpowers:subagent-driven-development.")
        );
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test --lib the_branch_is_named_after_the_task`
Expected: compile error — `plan_prompt` takes 1 argument but 2 were supplied.

- [ ] **Step 3: Give `plan_prompt` the bool**

Replace `plan_prompt` and append to its doc comment:

```rust
/// … (keep the existing doc comment, then add:)
/// Then it builds the plan with subagents, asked nothing — the skill's
/// subagent-or-inline question is answered here — or, with `review`
/// (`task start --review-plan`), stops for the user to approve the plan.
pub fn plan_prompt(uuid: &str, review: bool) -> String {
    let then = if review {
        "Then stop: say the plan is ready for review, and wait for approval before building it with superpowers:subagent-driven-development."
    } else {
        "Then build it straight away with superpowers:subagent-driven-development, without offering a choice of how to execute it."
    };
    format!(
        "/superpowers:writing-plans Plan Taskwarrior task {uuid}. Read it with \
         `task rc.json.array=on {uuid} export`; its description and notes are the spec. \
         Once the plan is saved, link it from the task with \
         `niritasks task note {uuid} \"Plan: <path relative to the repo root>\"`, \
         and any spec you write with \
         `niritasks task note {uuid} \"Spec: <path relative to the repo root>\"`; \
         never raw `task annotate`. {then}"
    )
}
```

- [ ] **Step 4: Thread `review` through `src/work.rs`**

`start_working` — add the parameter and pass it on:

```rust
fn start_working(session: &Session, claim: Claim, name: &str, pane: &str, t: &task::Task, review: bool) -> Result<()> {
    // …unchanged…
    start_and_prompt(session, claim, name, pane, &claude, &pane_name, &plan_prompt(&t.uuid, review))?;
    task::set_active(&t.uuid)
}
```

`launch` — signature `pub fn launch(ws: &Workspace, t: &task::Task, review: bool) -> Result<()>`. Add to its doc comment: `` `review` is `--review-plan`, handed on to the setup tab or to a fresh Claude in an existing worktree; it does nothing when the task's Claude is still live. `` In the worktree-outlived-its-Claude branch: `return start_working(&session, claim, &name, &tab.pane, t, review);`. The setup command becomes:

```rust
    let command = format!(
        "{} task start --here --workspace {} {}{}",
        sh_quote(&exe.display().to_string()),
        sh_quote(ws.name()),
        sh_quote(&t.uuid),
        if review { " --review-plan" } else { "" }
    );
```

`set_up_here` — `pub fn set_up_here(workspace: &str, uuid: &str, review: bool) -> Result<()>`, calling `set_up(&ws, uuid, review)`.

`set_up` — `fn set_up(ws: &Workspace, uuid: &str, review: bool) -> Result<()>`, ending `start_working(&session, claim, &name, &pane, &t, review)`.

- [ ] **Step 5: Add the flag in `src/main.rs`**

In `TaskCommand::Start`, after `uuid`:

```rust
        /// Stop once the plan is saved, for you to approve, rather than
        /// building it straight away. Does nothing on a task whose Claude
        /// is still working
        #[arg(long)]
        review_plan: bool,
```

Change the variant's doc comment line `/// Start working on a task in its own git worktree, with Claude planning it` to `/// Start working on a task in its own git worktree, with Claude planning and then building it`.

Dispatch:

```rust
        TaskCommand::Start { uuid, review_plan, here, workspace } => {
            if here {
                let workspace = workspace.context("--here needs --workspace")?;
                return work::set_up_here(&workspace, &uuid, review_plan);
            }
            // …unchanged…
            work::launch(&workspace, &t, review_plan)?;
        }
```

(keep the existing comments in that arm).

- [ ] **Step 6: Run the unit test to see it pass**

Run: `cargo test --lib the_branch_is_named_after_the_task`
Expected: PASS. Also `cargo build` succeeds with no warnings.

- [ ] **Step 7: Extend the integration test**

In `tests/typed_task_number.rs`, after the `--here names the branch and the agent after the uuid` block's prompt assertion, add an assertion that the default prompt builds, then two new blocks:

```rust
    assert!(calls.contains("Then build it straight away with superpowers:subagent-driven-development"), "{calls}");

    // ---- --review-plan reaches the setup tab's command ------------------
    let out = s.niritasks(&["task", "start", "1", "--review-plan"], &home, "", NO_WORKTREES);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let calls = s.take(&s.herdr_log());
    assert!(calls.contains(&format!("--here --workspace 'alpha' '{}' --review-plan", s.uuid)), "{calls}");

    // ---- and from there the prompt, which stops for review --------------
    let out = s.niritasks(&["task", "start", "1", "--here", "--workspace", "alpha", "--review-plan"], &home, "", NO_WORKTREES);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    s.take(&s.wt_log());
    let calls = s.take(&s.herdr_log());
    assert!(calls.contains("Then stop: say the plan is ready for review"), "{calls}");
```

The earlier `--here` run has exited, so its setup lock is gone, and `launch` does not refuse an active task; with `NO_WORKTREES` it opens a setup tab as the earlier block did.

- [ ] **Step 8: Document the flag in README.md**

Replace the **Start working** bullet (`README.md:111-113`) with:

```markdown
- **Start working**: Claude plans the task first and links the plan it saves
  as a `Plan: docs/superpowers/plans/<file>.md` note, then builds it with
  subagents, asking nothing. To approve the plan first, use Go to… → **Get
  started with review**. An active task is already being worked.
```

In the CLI block, after the `niritasks task start <uuid>` two lines, add:

```
niritasks task start <uuid> --review-plan
                                   # the same, but Claude stops once the plan is saved, for you to approve
```

and change `#   with Claude planning it; picked again, back to both` to `#   with Claude planning then building it; picked again, back to both`.

- [ ] **Step 9: Run the suites**

Run: `bash tests/container.sh`
Expected: all pass (including `typed_task_number` and `every_go_to_row_is_a_command_the_cli_accepts`).

- [ ] **Step 10: Commit**

```bash
git add src/work.rs src/main.rs tests/typed_task_number.rs README.md
git commit -m "feat(work): build straight after planning, --review-plan to stop" -m "Get started no longer asks subagent-or-inline: the plan prompt tells
Claude to build with subagents once the plan is linked. --review-plan
on task start stops after the plan for approval instead."
```

(End the message with the `Co-Authored-By` attribution line.)

---

### Task 2: Go to… row "Get started with review"

**Files:**
- Modify: `src/panel/goto.rs` (enum `Item` ~line 70, `ALL` ~157, `applies` ~172, `label` ~202, `group` ~226, `icon` ~243, `args` ~265, tests ~375–600)
- Docs: `README.md:181-183`, `README.md:216`, `CONTEXT.md:255-272`

**Interfaces:**
- Consumes: CLI `niritasks task start <uuid> --review-plan` from Task 1 (`main.rs`'s `every_go_to_row_is_a_command_the_cli_accepts` checks it parses).
- Produces: `Item::StartReview`.

- [ ] **Step 1: Write the failing tests**

In `src/panel/goto.rs` tests, add:

```rust
    /// Get started with review only where a fresh start is possible: on the
    /// list, no work Claude live, and not already started, where the flag
    /// would do nothing.
    #[test]
    fn start_with_review_only_where_a_fresh_start_is() {
        assert!(Item::of(on_list(), Found::default()).contains(&StartReview));
        for no in [
            TaskState { active: true, ..on_list() },
            TaskState { has_work: true, ..on_list() },
            TaskState { waiting: true, ..on_list() },
            TaskState { finished: true, ..on_list() },
        ] {
            assert!(!Item::of(no, Found::default()).contains(&StartReview), "{no:?}");
        }
        assert_eq!(StartReview.label(on_list(), Found::default()), "Get started with review");
        assert_eq!(StartReview.group(), Group::Work);
        assert_eq!(StartReview.args("u"), ["task", "start", "u", "--review-plan"]);
    }
```

and update the existing expectations — StartReview sits right after Start wherever a plain on-list task shows:

- `a_plain_task_on_the_list_can_be_refined_started_or_read`: `vec![Refine, Grill, Start, StartReview, ReadAloud]`
- `reports_generate_on_a_planned_task_and_open_once_linked`: `vec![Refine, Grill, Start, StartReview, Report, ReadAloud]`, `vec![Refine, Grill, Start, StartReview, Report, OpenReport, ReadAloud]`, `vec![Refine, Grill, Start, StartReview, OpenReport, ReadAloud]`
- `everything_on_the_list_shows_every_row_in_order`: filter out `[Refine, Grill, Start, StartReview]` (`everything()` has a live work Claude)
- `a_live_work_claude_shows_its_session_in_place_of_start`: add `assert!(!Item::of(started, Found::default()).contains(&StartReview));`
- `a_live_refine_claude_shows_its_session_in_place_of_refine`: `vec![Refine, Grill, Start, StartReview, Report, ReadAloud]` and `vec![Start, StartReview, Report, RefineSession, ReadAloud]`
- `a_worktree_can_have_its_branch_explained_and_opened`: `vec![Refine, Grill, Start, StartReview, Explain, Worktree, ReadAloud]`
- `each_row_runs_its_command`: add `assert_eq!(run(StartReview), vec!["task", "start", u, "--review-plan"]);`
- `the_title_names_the_button_and_the_task_and_rows_wear_their_icon`: `[Refine, Grill, Start, StartReview, Report, ReadAloud]`
- `rows_are_coloured_by_their_group`: add `assert_eq!(Start.group(), StartReview.group());`

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --lib panel::goto`
Expected: compile error — no variant `StartReview`.

- [ ] **Step 3: Add the variant**

```rust
    /// Its worktree and a Claude to plan it; back to both once started.
    Start,
    /// Start, with Claude stopping once the plan is saved, for approval.
    StartReview,
```

`ALL` becomes `[Item; 15]` with `StartReview` after `Start`:

```rust
    pub const ALL: [Item; 15] = [
        Refine, Grill, Start, StartReview, Report, Explain, OpenReport, BranchReport, Plan, Spec, RefineSession, WorkSession, Worktree, Editor, ReadAloud,
    ];
```

`applies` (add a clause to its doc comment: `Get started with review only where a fresh start is, not on an active task, where its flag would do nothing;`):

```rust
            StartReview => on_list && !state.has_work && !state.active,
```

`label`: `StartReview => "Get started with review",`

`group`: `Start | StartReview => Group::Work,` (and the `Group::Work` doc comment: `Get started, Get started with review or Back to worktree: Start's green.`)

`icon` (and add `eye (Get started with review)` to its doc comment's list): `StartReview => "\u{f06e}",`

`args`: `StartReview => &["task", "start", uuid, "--review-plan"],`

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test --lib panel::`
Expected: PASS, including `every_row_has_its_own_icon_and_words` and the `panel::state` Go to tests (their card is active, so the row doesn't show there). Then `cargo test --bin niritasks every_go_to_row_is_a_command_the_cli_accepts` — PASS.

- [ ] **Step 5: Document the row**

README Go to table, after the **Get started** row:

```markdown
| **Get started with review** | as Get started, but not once started: Claude stops once the plan is saved, for you to approve (`task start --review-plan`) |
```

README colour table: `| green | Get started, Get started with review |`.

CONTEXT.md **Go to list** entry: in the row list, `me, Get started or Back to worktree, Generate or Regenerate report, Explain` becomes `me, Get started or Back to worktree, Get started with review, Generate or Regenerate report, Explain` (rewrap the paragraph to ~76 columns as the file does), and `Get started green` becomes `Get started and Get started with review green`. After `starting, reports built and sessions on a task on the list,` add `Get started with review only before the task is started,`.

- [ ] **Step 6: Run the suites**

Run: `bash tests/container.sh`
Expected: all pass.

- [ ] **Step 7: Commit**

```bash
git add src/panel/goto.rs README.md CONTEXT.md
git commit -m "feat(panel): add Get started with review to the Go to list" -m "Runs task start --review-plan, so Claude stops after the plan for
approval. Shown only before the task is started, where the flag acts."
```

(End the message with the `Co-Authored-By` attribution line.)
