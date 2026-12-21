<!-- product-craft skill reference -->
# Making our own product

Other people's software is a **reference**: something to learn from and match where we choose to. The
product is ours: we write the specs, the designs and the code, and we test it ourselves.

```
reference ──► spec ──► design ──► build ──► test ──► report
(evidence)   (ours)   (FigCraft)  (code)   (from the spec)
```

## Where things live

Everything about the product lives in the project folder, so it moves with git and with the project:

| Path | Holds |
|---|---|
| `docs/specs/<feature>.md` | One feature per file: what it does, where it came from, how faithful it must be, acceptance cases |
| `docs/PLAN.md` | Where each feature stands (draft, needs_approval, approved, building, failing, done) and its last build. Written from the specs' front matter: read it, change the specs, never edit it by hand. A failing feature is built again until it passes |
| `docs/references/<name>.md` | What was studied: name and version, where it came from, what was taken |
| `docs/design/` | `.figcraft` files and the PNGs rendered from them |
| `docs/tests/` | Test cases written from the specs, and the report of each run |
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

## Taking from the original

- **Behaviour** (rules, flows, timings, layout) may match exactly: describe it in the spec, then write
  our own code from the spec. Never copy the original's code.
- **Original assets** (images, sounds, fonts, text) are an option that is **off by default**. When the
  user turns it on, load them at run time from the user's own copy of the original. Never commit them,
  bundle them in a release or paste them into a spec.
- Don't read GPL, LGPL or AGPL source.

## Designing with FigCraft

- FigCraft is a plugin: its tools are `figcraft_*`. If they're missing, the user adds it in Settings →
  Plugins, or with `plugins_add`, then `plugins_refresh`.
- Keep designs in `docs/design/`, one file per area. Name frames after the spec they belong to.
- Render a PNG of each screen a spec checks (`figcraft_export`, or `figcraft-cli render <file> -o
  <png> --scale 2`): that picture is what a visual test compares against.
- Each call asks the user first unless they allowed it. Don't work around that.

## Testing: report and evidence

Every test run writes `docs/tests/runs/<date-time>/`, which holds `report.md`, `evidence/` (the
`core_evidence_export` bundle), `shots/` and `logs/`.

- For each case, record the spec and case, the steps, the expected and actual result, the status
  (`pass`, `fail` or `unmeasured`), and the evidence: `ev_…` ids plus picture and log paths.
- **No evidence, no pass.** If you couldn't measure a case, mark it `unmeasured` and say why. Never
  call it a pass.
- A `same as original` case shows our picture, the original's picture and how close they are.
- The run header names the computer, OS, git commit and app version. Keep evidence for passes too,
  and commit the run.

## Building on a project

- **Edit in place** (a project already under way): work on the user's files, keep what works, change
  only what the request needs. Before the first change, check that the folder is a git repository
  with no uncommitted work, and ask the user to commit if it isn't.
- **Start from** (a fresh build): the old files are material to read. The app goes in `app/`, and
  the originals stay unchanged.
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
