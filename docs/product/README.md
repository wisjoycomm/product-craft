# Product Craft: how we make our own product

Product Craft started from Product Craft. Its tools that study other people's software stay, but now
that software is a **reference**, not the thing we rebuild. We design our own product, write our own
docs and test it ourselves.

```
reference ──► spec ──► design (FigCraft) ──► build ──► test ──► report
 (evidence)   (ours)     (.figcraft)         (Rust)    (cases from the spec)
```

## Folders

Create each one when it gets its first file.

| Path | Holds |
|---|---|
| `docs/product/specs/` | One file per feature: what it does, its acceptance cases, and the reference evidence it came from. |
| `docs/product/references/` | What we studied (an app, a game or a site): version, where it came from, what we took and how faithful each piece must be. |
| `docs/product/design/` | `.figcraft` files and the PNGs FigCraft renders from them. |
| `docs/product/tests/` | Test cases written from the specs, and the reports of each run. |

The in-app chat helps write specs and references. It reads the evidence and proposes text, and a
person approves it before it is saved.

## Taking from a reference

- **Behaviour** (rules, flows, timings, layout) can be matched exactly. Write it down as a spec, with
  the evidence that shows it, then write our code from that spec. Code is never copied.
- **Original assets** (images, sounds, fonts, text) are an option and are **off by default**. When the
  option is on, they load at run time from the person's own copy of the original. They are never
  committed to this repository or put in a release.
- Whatever we take from the original must match it. A spec that says "same as the original" needs
  an acceptance case that compares the two side by side.
- Every feature with screens lists the pictures they are compared with, under `## Reference images`
  in its spec: `- <path> (original|layout|art): <screen>`. A copy is compared with the original's
  screenshots; a product of our own with its layout (a FigCraft render) and, once there, its final
  art, which replaces the layout. Updating the layout or art means replacing the picture at the same
  path, so the spec keeps comparing against the current one. The Features tab and `docs/PLAN.md`
  show how many pictures each feature has and which are missing.

## FigCraft

[FigCraft](https://github.com/storytold/figcraft) is a separate app, so we do not depend on its crates.
We connect to it through its MCP server as a plugin:

```toml
# config.toml
[[plugins.mcp]]
id = "figcraft"
name = "FigCraft"
command = "figcraft-cli"
args = ["mcp", "--headless", "--automation-read-root", "D:/…/docs/product/design", "--automation-write-root", "D:/…/docs/product/design"]
clean_room = true   # it only edits our own designs, so it runs without Deep mode
```

Or add it with `product-craft-cli plugins-add`, then set `clean_room = true` by hand. Only
config.toml can set it, so an agent cannot give itself a way around Clean room. Then run
`product-craft-cli plugins-refresh --allow-run`. Its tools show up as `figcraft_*`, and each call
asks first unless you pass `--allow-run`. To get a
reference picture for a test, run `figcraft-cli render <file>.figcraft -o <file>.png --scale 2`.

## Which AI does the work

Each kind of work (planner, reviewer, frontend, backend, infra, tester) goes to the coding agent
chosen for it under **Who does what**, or suggested from its model. When that AI can't go on
(signed out, out of credit, its plan's allowance used up, rate limited past the retries, not
installed), the build, the study and the test carry on with the next coding agent available: the
fallback chain in Settings → AI first, then the other enabled ones. The feed says which AI took
over and why. An API backend (an endpoint such as a company gateway) chats in the app; studying
needs a coding agent, and is passed to one.

Claude Code and Codex reach a company gateway through their own settings
(`ANTHROPIC_BASE_URL` in Claude Code's `settings.json`, a `model_provider` in Codex's
`config.toml`). Claude Code on a gateway is billed to its key, so the project's spending limit
holds it.

## Testing like a tester

Each spec case has steps, an expected result and a way to check it. These tools already do the
checking:

| Check | Tools |
|---|---|
| A screen matches its design | `web_page_screenshot_take` / `native_window_capture` / `adb_screenshot_take`, then `web_pixels_compare` against the FigCraft PNG |
| The UI has the right controls and states | `runtime_ui_read`, `runtime_ui_walkthrough_record` |
| Behaviour matches the reference | `runtime_captures_compare`, `web_snapshots_compare` |
| An open question is answered | `core_unknown_add`, `core_unknown_verify` |

### Every run leaves a report and evidence

```
docs/product/tests/runs/<date-time>/
  report.md     pass / fail / unmeasured for each spec and case
  evidence/     the run's evidence bundle (core_evidence_export)
  shots/        our app, the FigCraft design, the original, and the difference
  logs/         build and test output, UI walkthroughs
```

For each case the report gives the spec and case, the steps taken, the expected and actual result,
the status, and the evidence: `ev_…` ids and the paths of its pictures and logs. A `same as
original` case shows our picture, the original's picture and how close they are. The run header
names the computer, OS, git commit and app version.

- **No evidence, no pass.** A case that could not be measured is `unmeasured` with its reason, never
  `pass`.
- Passes keep their evidence too, not only failures.
- Reports are committed with the project, so another computer or a reviewer sees the same run.

`project_feature_test` (the **Test** button on a built feature) writes this run to
`docs/tests/runs/<date-time>-<feature>/` for one feature, and a build that ends ready runs it by
itself. It checks the project's own tests and each reference picture against ours of the same
screen (saved by the build in `docs/tests/shots/<feature>/`), with a bar by kind: original 90%, art
85%, layout 70%. A built feature is `done` only when every case was checked and passed.

Each acceptance case is run by an AI tester (the **tester** work under Who does what; Claude Code
only), from outside as a person would: it starts or opens what was built, clicks through it and
takes pictures, with only the tools that do that (it can't read the code or change a file). It
writes its steps, what it saw and its evidence for each case; a case it passes without evidence
that's there is not counted as passed. With no such AI the cases are reported as not checked.
