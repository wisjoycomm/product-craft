## Product Craft

This project is planned, built and tested with Product Craft. Its plan is `docs/PLAN.md`, each
feature has a spec in `docs/specs/`, reviews are in `docs/reviews/` and test reports in
`docs/tests/runs/`. The `product-craft` skill has the method; read its `references/product.md`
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
   --feature <name>` measures it again. Read the report it names in `docs/tests/runs/`.

Rules:

- A build, a study and a test spend the user's AI budget. Say so before starting one they didn't
  ask for.
- A feature is done when its test report says every counted case passed. Never set a spec's
  status by hand, and say plainly which cases failed or weren't measured, and why.
- The same finding in two reviews running is the user's to decide: stop and ask, don't build again.
- A Unity project that is open in the editor is compiled, played and tested in that editor,
  through the MCP server `.mcp.json` names. Never start a second Unity on it, and don't build a
  player to test.
