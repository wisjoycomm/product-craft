<!-- product-craft skill reference -->
# Making our own product

Other people's software is a **reference**: something to learn from and match where we choose to. The
product is ours: we write the specs, the designs and the code, and we test it ourselves.

```
reference ──► spec + architecture ──► design ──► build ──► review ──► test ──► release ──► test it
(evidence)   (ours, both approved)   (FigCraft)  (code)   (another AI) (from the spec)   (as people get it)
```

## Where things live

Everything about the product lives in the project folder, so it moves with git and with the project:

| Path | Holds |
|---|---|
| `.docs/specs/<feature>.md` | One feature per file: what it does, where it came from, how faithful it must be |
| `.docs/specs/<feature>/*.md` | Its acceptance cases, one numbered line each, a file a group (buttons, rules, errors) |
| `.docs/art/<feature>.md` | Its art, animation and sound, apart from the spec: read and changed only for work on what is seen or heard |
| `.docs/architecture.md` | How the project is put together: its parts, which part may use which, and its libraries. The user approves it before any feature is built |
| `.docs/architecture-changes/<feature>.md` | A change to it that a feature's build asked for |
| `.docs/feature-status.md` | Where each feature stands (draft, needs_approval, approved, queued, building, blocked, built, failing, done, released), its last build, review and tests. Written from the specs' front matter: read it, change the specs, never edit it by hand. A failing feature is built again until it passes |
| `.docs/reviews/` | What another AI found in the docs, and in what each build changed |
| `.docs/references/<name>.md` | What was studied: name and version, where it came from, what was taken |
| `.docs/design/` | `.figcraft` files and the PNGs rendered from them |
| `.docs/tests/` | Test cases written from the specs, and the report of each run |
| `.docs/releases/<name>.md` | The record of a release: its commit, its features, and each file's size and SHA-256 |
| `releases/<name>/` | The release itself, as people get it. Git leaves it out |
| `investigation.cany/` | The evidence, findings and handoff from studying a reference |

What stays on one computer: the app's AI backends and keys, plugin paths (`config.toml`) and your
own agent's sessions. Write anything the next person needs into the files above, never only into
the chat.

## Writing a spec

1. Study the reference with the investigation loop in SKILL.md, and record the findings.
2. Draft the spec with these sections: **What it does**, **Source** (evidence ids `ev_…`, or "ours"),
   **Fidelity** (one of `ours`, `inspired`, `same as original`), **Acceptance cases** (steps, expected
   result, how it's checked).
3. Show the draft to the user. Save it only after they approve, and mark the open points with
   `core_unknown_add` instead of guessing.
4. A `same as original` spec needs at least one acceptance case that compares our build with the
   original, side by side.
5. A feature with screens lists its pictures under `## Reference images`, one per line:
   `- <path> (<kind>): <screen>`. Kind `original`: the original's screen, matched exactly (put the
   screenshots in `.docs/references/<feature>/`). Kind `layout`: our own layout, matched in places and
   sizes (a FigCraft render in `.docs/design/`). Kind `art`: our final art, which replaces the layout
   of the same screen. When the layout or the art changes, replace the picture at the same path or
   add the `art` line; the spec and its acceptance cases keep comparing against it. A screen with no
   picture is an open point for the user, never skipped. Many screens (a game) take one line naming
   their folder, each picture named by its screen: adding a picture to it changes no spec and needs
   no new approval.

## Keeping to the architecture

- No feature is built until the user approved `.docs/architecture.md` (`project_architecture_show` says
  where it stands). Only the user approves it, puts the approved one back or answers a change: an
  agent is refused (`no_permission`), so ask them with `core_person_ask`.
- Every build is held to it, whichever AI does the work: each code file belongs to one of its parts, a
  part uses only the parts its line allows, and the product ships only with the libraries it lists. A
  program checks this after each build. What it can't read it names, and the review looks at that.
- Look in the parts for what is there already before writing something new.
- When a feature can't be done inside it, don't work around it and don't edit the file. Write
  `.docs/architecture-changes/<feature>.md`: a title, why it's needed, and under `## Parts` and
  `## Libraries` only the lines to add or replace. Leave the app working and stop there. The user
  answers; the other features go on meanwhile.

## Taking from the original

- **Behaviour** (rules, flows, timings, layout) may match exactly: describe it in the spec, then write
  our own code from the spec. Never copy the original's code.
- **Original assets** (images, sounds, fonts, text) are an option that is **off by default**. When the
  user turns it on, load them at run time from the user's own copy of the original. Never commit them,
  bundle them in a release or paste them into a spec.
- Don't read GPL, LGPL or AGPL source.

## Designing with FigCraft

- `project_design_draw` has an AI draw the screens the specs name into
  `.docs/design/screens.figcraft`: a page per feature, a component per screen, and a **Flow** page with
  an arrow from what is pressed to the screen it leads to. Do it before the user approves the specs, so
  they see what they agree to. With `feature` it draws that one again and keeps its earlier page as
  "<title> (before)".
- Each screen's picture goes to `.docs/design/<feature>/`, which its spec then lists as a layout, with
  the places, sizes, colours and words of everything on it in `layout.md`. `.docs/design/style.md` is the
  look all screens share, and `.docs/design/flow.md` says what each thing that is pressed leads to.
  Build from these.
- The user changes the design in FigCraft; `project_design_export` then takes a feature's pictures
  again. A build never changes the pictures it is compared with.
- FigCraft only has to be installed for this. As a plugin it also gives you its own tools
  (`figcraft_*`): the user adds it in Settings → Plugins, or with `plugins_add`, then
  `plugins_refresh`. Each call asks the user first unless they allowed it. Don't work around that.

## Review: another AI reads each build

Once a feature's build works, an AI other than its builder reads what it changed, against the spec
and the architecture, and writes `.docs/reviews/<feature>-build-<n>.md`. What has to be fixed goes
back to the builder, and only then is the feature `built`. `project_feature_review` does it again:
when nobody could read it, or after a fix by hand. Only the user can say that a change is fine as it
is.

## Testing: report and evidence

`project_feature_test` tests one feature and writes `.docs/tests/runs/<date-time>-<feature>/` with
`report.md`, `shots/` and `logs/`; a build that ends ready runs it by itself. It checks the project's
own tests, and each reference picture against ours of the same screen, which the build saves to
`.docs/tests/shots/<feature>/<the picture's name>`. Each acceptance case is run by an AI tester from
outside (only the tools that start, look at and click through the app); a pass needs evidence that's
there, else the case is not checked. A build that ends ready makes a feature `built`; only a test that
checked and passed every case makes it `done`, once its review passed too; a failed case makes it
`failing`. The user can say how their own try went (**I tried it** in the app); an agent can't say it
for them.

- For each case, record the spec and case, the steps, the expected and actual result, the status
  (`pass`, `fail` or `unmeasured`), and the evidence: `ev_…` ids plus picture and log paths.
- **No evidence, no pass.** If you couldn't measure a case, mark it `unmeasured` and say why. Never
  call it a pass.
- A `same as original` case shows our picture, the original's picture and how close they are.
- The run header names the computer, OS, git commit and app version. Keep evidence for passes too,
  and commit the run.

## Releasing: what people get

`done` means it works in development. People get a release, so that is tried as well:

1. `project_release_make` makes one from the features that passed. It's refused while something built
   hasn't passed its test, since people would get that too. A release with a key, a `.env` file or
   the original's own files in it isn't ready.
2. `project_feature_test` with `release: true` tests what the newest release holds, as people get it:
   the tester may start nothing else. An AI can't try a phone app: the user does, and says how it
   went.
3. A feature that passed there is `released`. Built again, it has to be released and tried again.

Nothing is uploaded or published. Giving a release to people is the user's step, never yours.

## Without the app: from a terminal or another agent

Everything above is a tool, so it works with no window, as a command (`product-craft-cli <tool>
--project <folder>`, add `--format text` to read it) or over `product-craft-cli mcp`:

1. `project-readiness-check` first. It lists what a build depends on, most needed first; put each
   `missing` item right, in order, before spending anything on a build.
2. `project-features-list` says where each feature stands; `project-study` writes and reviews specs.
   Only the user approves a spec or the architecture.
3. `rebuild - - --continue-in <folder> --feature <name>` builds one approved feature and stays
   until it is built, read by another AI and tested. `--unattended` answers questions with the
   first choice and refuses approvals. A build lives in the process that starts it, so the
   single commands `rebuild-start`, `project-feature-build` and `project-features-build-all` are
   refused there; over `mcp`, which stays open, they work.
4. `project-feature-test` tests a feature again, `project-feature-review` reads its build again.
   Then read `.docs/tests/runs/…/report.md` and `.docs/reviews/`.

A Unity project the user has open is compiled, played and tested in that editor, through the MCP
server its `.mcp.json` names. Never start a second Unity on it, and don't build a player to test.

## Building on a project

- **Edit in place** (a project already under way): work on the user's files, keep what works, change
  only what the request needs. Before the first change, check that the folder is a git repository
  with no uncommitted work, and ask the user to commit if it isn't.
- **Start from** (a fresh build): the old files are material to read. The app goes in `app/`, and
  the originals stay unchanged.
- **Take after something, later on**: `project_originals` adds a website, a program or a game's folder
  to a project at any time, and `project_study` then looks at it, brings the docs up to date with the
  code and writes a spec for each thing the project doesn't do yet. What it does already stays. An
  agent can add one, and ask for our own art; only the user takes one out.
- Build from the specs and designs, not from memory of the reference. When a spec and the reference
  disagree, the spec wins. If the spec looks wrong, ask the user.

## Working with others

- Use one git branch per person and per feature, and merge through pull requests. Specs, designs and
  code merge like any text.
- Evidence records are one file each, named by content, so they rarely conflict. `craft.json` and
  transcripts belong to one person's run: don't merge them by hand.
- Two people should never run a build in the same folder at the same time, least of all on a network
  share.
- Before handing over, write the handoff (`core_handoff_write`) and commit the specs, designs and
  tests that changed.

## Inside Orca

When `ORCA_TERMINAL_HANDLE` is set, run every study, build and test in a tab the person can watch,
not in your own shell. The builder, reviewer and tester run inside that one command, and what each
does is printed there.

1. `orca terminal create --worktree active --title "Build: <feature>" --command "product-craft-cli rebuild - - --continue-in . --feature <name>; echo PC-DONE" --json`
   (`Study: …` and `Test: …` for those). Keep the handle it returns.
2. `orca worktree set --worktree active --comment "<feature>: building" --json`, and again when the
   stage changes and with the result at the end.
3. Every few minutes, `orca terminal read --terminal <handle> --cursor <nextCursor> --json`. It has
   ended when a line is just `PC-DONE`. Leave the tab open for the person.

Use the Orca executable the `orca-cli` skill names. When Orca can't be reached, run the command
yourself as usual.
