## Product Craft

This project is planned, built and tested with Product Craft. Its plan is `.docs/feature-status.md`, each
feature has a spec in `.docs/specs/`, reviews are in `.docs/reviews/` and test reports in
`.docs/tests/runs/`. The `product-craft` skill has the method; read its `references/product.md`
before building.

From this folder, in this order:

1. `product-craft-cli --format text project-readiness-check --project .` lists what a build
   depends on, most needed first. Put each `missing` item right, in order, before anything else.
2. `product-craft-cli --format text project-features-list --project .` says where each feature
   stands. Work on one approved feature at a time. Only the user approves a spec or the
   architecture: ask, never approve.
3. `product-craft-cli rebuild - - --continue-in . --feature <name>` builds that feature, has
   another AI read it and tests it, and stays until that ends. One build a project at a time: when
   it says another window or command is working on the project, wait for that one.
4. After a fix of your own, `product-craft-cli --allow-run project-feature-test --project .
   --feature <name>` measures it again. Read the report it names in `.docs/tests/runs/`.

Rules:

- A build, a study and a test spend the user's AI budget. Say so before starting one they didn't
  ask for.
- Test cases are the numbered lines in `.docs/specs/<feature>/*.md` (or under an older spec's
  acceptance-cases heading): one for each button, rule and error, each with one result to see and
  none leaning on another. Indented lines aren't read. Once a spec is approved only the user changes
  its cases: tell them which you'd add.
- Inside Orca (`ORCA_TERMINAL_HANDLE` is set), run a study, build or test in a tab the user can
  watch, never hidden in your own shell: see "Inside Orca" in the skill's `references/product.md`.
- A feature's art, animation and sound are in `.docs/art/<feature>.md`. Open it only for work on what
  is seen or heard, and change only the lines of what you make or use.
- A feature is done when its test report says every counted case passed. Never set a spec's
  status by hand, and say plainly which cases failed or weren't measured, and why.
- The same finding in two reviews running is the user's to decide: stop and ask, don't build again.
- A Unity project that is open in the editor is compiled, played and tested in that editor,
  through the MCP server `.mcp.json` names. Never start a second Unity on it, and don't build a
  player to test.
