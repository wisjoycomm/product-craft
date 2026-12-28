# Product Craft: how we make our own product

Product Craft started from Product Craft. Its tools that study other people's software stay, but now
that software is a **reference**, not the thing we rebuild. We design our own product, write our own
docs and test it ourselves.

```
reference ──► spec + architecture ──► design (FigCraft) ──► build ──► review ──► test ──► release ──► test it
 (evidence)   (ours, both approved)     (.figcraft)         (Rust)  (another AI)  (from the spec)  (as people get it)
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

## Starting a project

Every project starts on one screen, **Make something**: the folder it goes in, what it should be like
(any number of websites, programs, phone apps or game folders, or none), and how near it should be:

- **The same**: it works like the original and looks like it. The original's own art is only ever
  loaded from the person's copy when ours runs.
- **My own art**: it works like the original, with pictures, models and sounds made for it or free to
  use.

The first original is the main one, which our version is compared with; the others are looked at too.
What kind of thing it is (an app, a website, a game) is seen from the originals and the folder.
**Start** then runs the study, which writes the docs, and nothing is built before the person approved
them.

A project that is already under way can take after something too, or stop doing so: **What should it be
like?** in its side panel, or the `project_originals` tool. The next study looks at what was added,
brings the docs up to date with the code and plans what the project doesn't do yet. What it does
already stays as it is.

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
  path, so the spec keeps comparing against the current one. The Features tab and `.docs/feature-status.md`
  show how many pictures each feature has and which are missing.

## FigCraft

[FigCraft](https://github.com/storytold/figcraft) is a separate app, so we do not depend on its crates.
When it is installed, its command line is enough to draw a project's screens and to take their
pictures:

- **Draw the screens** (`project_design_draw`): an AI that can only read returns each screen its spec
  names as an SVG, and FigCraft puts them in the project's `.docs/design/screens.figcraft`, a page per
  feature. The **Flow** page has a live copy of every screen and an arrow from what is pressed to the
  screen it leads to, so the whole product can be clicked through before anything is built. A program
  checks that the words fit where they stand, and sends what doesn't back to the AI once.
- **Export design** (`project_design_export`): takes the pictures again after the person changed the
  design in FigCraft.

The pictures are listed in the spec as its layout, so each build is compared with them, and a build
can't change them. `layout.md` beside them has the numbers, for a builder that can't see pictures.

As a plugin, FigCraft's own tools can be used too, through its MCP server:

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

## The architecture is approved too

`.docs/architecture.md` in the project says how it is put together: its parts, which part may use
which, and the libraries it ships with. The study writes it; the person reads it in the Docs tab and
approves it, and no feature is built before that. Then every build is held to it, whichever AI does
the work:

- After each build a program checks that every code file is in one of its parts, that no part uses one
  it may not, and that no library was added. What it can't read (for now: what C#, Go, Java, Kotlin
  or Dart files use) it says, and the review reads that instead.
- A builder that needs something outside it writes `.docs/architecture-changes/<feature>.md` and stops.
  The person accepts or refuses it on a card, and that feature goes on with the answer; the others
  don't wait.
- What the code already does against it when it is approved is shown first and accepted with it. Only
  what is new stops a build.
- If the file changes after that, the approved text is still what counts, until the person approves the
  new one or puts the approved one back.

Once a build works, an AI other than its builder (the **reviewer** work below, else any other) reads
what it changed and writes `.docs/reviews/<feature>-build-<n>.md`. What has to be fixed goes back to
the builder twice at most; after that the feature is `failing` and says why. With no other AI at hand
the builder reads its own work in a fresh session, and the report says so. When nobody can read it, the
feature stays `built` and can't be `done` until someone has: press **Review**, or **It's fine**
after reading it yourself.

Only the person approves, answers or says it's fine. An agent that tries is refused.

## Which AI does the work

Each kind of work (planner, reviewer, frontend, backend, infra, tester) goes to the coding agent
chosen for it under **Who does what**, or suggested from its model. When that AI can't go on
(signed out, out of credit, its plan's allowance used up, rate limited past the retries, not
installed), the build, the study and the test carry on with the next coding agent available: the
fallback chain in Settings → AI first, then the other enabled ones. The feed says which AI took
over and why. An API backend (an endpoint such as a company gateway) can write and review the
docs too, within the project's spending limit, but it can't look at pictures or the web. Testing
needs Claude Code.

Claude Code and Codex reach a company gateway through their own settings
(`ANTHROPIC_BASE_URL` in Claude Code's `settings.json`, a `model_provider` in Codex's
`config.toml`). Claude Code on a gateway is billed to its key, so the project's spending limit
holds it.

## Before a build, and without the app

A project's page lists what a build depends on under **Before it's built**: that its code compiles,
an AI that can test, a way to open what was built, acceptance cases, approved specs, its own tests
and its pictures. Put the missing ones right first, in that order. A Unity project you have open is
compiled, played and tested in that editor, so nothing has to be built to test it.

`product-craft-cli init <folder>` sets this up for agents: the tool server and the skill for the
coding agents on this computer, and a block in the project's `AGENTS.md` with the steps below.

The same from a terminal, or from an agent in another tool:

```
product-craft-cli --format text project-readiness-check --project <folder>
product-craft-cli --format text project-features-list --project <folder>
product-craft-cli rebuild - - --continue-in <folder> --feature <name>
product-craft-cli --allow-run project-feature-test --project <folder> --feature <name>
```

`rebuild` stays until the feature is built, read by another AI and tested. The single commands that
only start a build are refused, since the build would end with them; over `product-craft-cli mcp`
they work.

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
`.docs/tests/runs/<date-time>-<feature>/` for one feature, and a build that ends ready runs it by
itself. It checks the project's own tests and each reference picture against ours of the same
screen (saved by the build in `.docs/tests/shots/<feature>/`), with a bar by kind: original 90%, art
85%, layout 70%. A built feature is `done` only when every case was checked and passed, and its review
passed.

A feature's acceptance cases are in its own folder beside its spec, `.docs/specs/<feature>/*.md`,
one numbered line each, in as many files as suit it (a spec's own `Acceptance cases` heading is still
read). A tester is given twelve at a time, and only those.

Each acceptance case is run by an AI tester (the **tester** work under Who does what; Claude Code
only), from outside as a person would: it starts or opens what was built, clicks through it and
takes pictures, with only the tools that do that (it can't read the code or change a file). It
writes its steps, what it saw and its evidence for each case; a case it passes without evidence
that's there is not counted as passed. With no such AI the cases are reported as not checked, and the
person can try the feature and say how it went (**I tried it**). Only the person can say that.

## Releases

A feature that is `done` works in development. What people get is a release, and that is tried too:

- **Make a release** (`project_release_make`) has the AI that builds and deploys make what people are
  given from the features that passed: a program, a phone app or a website's pages. It goes in
  `releases/<name>/` in the app's folder, which git leaves out. `.docs/releases/<name>.md` records its
  commit, its features, and each file's size and SHA-256.
- It is refused while something built hasn't passed its test, since people would get that too.
- It isn't ready with a key, a `.env` file or one of the original's own files in it. A program checks
  that, also inside archives, and says which files were too big to look into.
- **Test the release** (`project_feature_test` with `release: true`) goes through the acceptance cases
  on the release itself: the tester can't start the development build. An installer is never started,
  and an AI can't try a phone app, so there the person tries it and says on which device and how it
  went.
- A feature that passed there is `released`. One that failed is `failing`, and whoever builds it again
  is told what went wrong. Built again, it has to be released and tried again.

Product Craft uploads and publishes nothing.
