# Draw a Line After a Card's Last Action Icon Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The focused card's action row shows the same faint line after its last icon as between icons.

**Architecture:** One CSS rule in the panel's stylesheet string (`css()` in `src/panel/style.rs`). The action row's children are the buttons, then the hint label (`src/panel/surface.rs:1197`), so the last button is `button:nth-last-child(2)`; `button:last-child` never matches. The rule must come after the hover/press reset (`style.rs:166-167`), which sets `border: none`.

**Tech Stack:** Rust, GTK4 CSS, `cargo test` run through `tests/container.sh`.

**Spec:** Taskwarrior task cc769dce-095b-43fc-8699-8d39ffa601d9 (description and notes).

## Global Constraints

- Rule text, verbatim: `.task-panel .card-actions button:nth-last-child(2) { border-right: 1px solid {SEPARATOR}; }` (in the Rust format string, braces doubled).
- The line shows even when the hint is empty; no condition on the hint.
- Out of scope: the filter tabs' last tab, corner rounding, the hint label's own styling.
- Run tests with `bash tests/container.sh …`, never `tests/all.sh` on the desktop.

---

### Task 1: Line after the last action button

**Files:**
- Modify: `src/panel/style.rs:196-198` (rule and its comment)
- Test: `src/panel/style.rs` tests module, next to `a_line_parts_each_button_from_the_next` (~line 331)

**Interfaces:**
- Consumes: `css() -> String` (existing), `SEPARATOR = "rgba(255, 255, 255, 0.12)"`.
- Produces: nothing new.

- [ ] **Step 1: Write the failing test**

Add after `a_line_parts_each_button_from_the_next` in the `#[cfg(test)]` module of `src/panel/style.rs`:

```rust
    /// The hint label is the row's last child, so the last button is the
    /// second-last; it gets the same line on its right as between buttons.
    #[test]
    fn a_line_follows_the_last_button() {
        let css = css();
        let rule = ".card-actions button:nth-last-child(2) { border-right: 1px solid rgba(255, 255, 255, 0.12); }";
        let at = css.find(rule).expect("missing the line after the last button");
        let reset = css.find(".card-actions button:active").expect("missing the press reset");
        assert!(at > reset, "the press reset's `border: none` would win over the line");
    }
```

- [ ] **Step 2: Run it to make sure it fails**

Run: `bash tests/container.sh cargo test a_line_follows_the_last_button`
Expected: FAIL with "missing the line after the last button".

- [ ] **Step 3: Add the rule**

In `css()`, replace:

```
/* Only between buttons: a line along the card's own edge would part nothing.
   After the hover and press reset, which clears borders, so it stays put. */
.task-panel .card-actions button:not(:first-child) {{ border-left: 1px solid {SEPARATOR}; }}
```

with:

```
/* Between buttons, and after the last one to part it from the hint: none on
   the card's left edge, where it would part nothing. The hint is the row's
   last child, so the last button is the second-last. After the hover and
   press reset, which clears borders, so they stay put. */
.task-panel .card-actions button:not(:first-child) {{ border-left: 1px solid {SEPARATOR}; }}
.task-panel .card-actions button:nth-last-child(2) {{ border-right: 1px solid {SEPARATOR}; }}
```

- [ ] **Step 4: Run the style tests**

Run: `bash tests/container.sh cargo test panel::style`
Expected: PASS, including `a_line_follows_the_last_button`, `a_line_parts_each_button_from_the_next` and `the_action_row_rounds_off_with_the_card` (which forbids `button:last-child`, not `nth-last-child`).

- [ ] **Step 5: Commit**

```bash
git add src/panel/style.rs
git commit -m "fix(panel): draw a line after a card's last action icon

The hint label is the action row's last child, so no button matched
:last-child and the last icon had no right edge. Give the second-last
child the same separator line as between buttons.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

- [ ] **Step 6: Look at it**

Ask the user to check, once installed, that the open panel's focused card shows a faint line after its last icon (the task's "Done when"). This needs the real panel; it is not something the container can show.
