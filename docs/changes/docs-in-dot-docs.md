# A project's docs are in .docs/, and its plan is feature-status.md

What changed: the overview, architecture, specs, art, designs, references, reviews, tests and release records of a project are in `.docs/` instead of `docs/`. A project that has them in `docs/` gets them moved the first time it is opened; your own files in `docs/` stay there, and you commit the move yourself. The table of where each feature stands is `.docs/feature-status.md` instead of `docs/PLAN.md`.
Why: `PLAN.md` in a project's own folder often holds the tasks being done, and two files with one name were easy to mix up. `docs/` is left for the project's own documents.
How to change it back: there is no setting. To use an earlier version again, move the files back to `docs/`.
