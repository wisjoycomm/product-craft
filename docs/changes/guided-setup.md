# A guided setup, and instructions a project carries for agents

What changed: `product-craft-cli init [folder]` sets Product Craft up one step at a time and asks before each: it says whether the CLI is on your PATH and gives the `cargo install --git` line that installs and updates it, registers the tool server and the skill with the coding agents on this computer, and writes a marked block into the project's `AGENTS.md` (and a line in `CLAUDE.md` that reads it) saying how to check, build and test with Product Craft. The skill is version 6.
Why: an agent working in a project's folder from a terminal or a worktree had nothing in that folder telling it Product Craft was there or in what order to use it, and setting a second computer up took several commands to remember.
How to change it back: delete the block between the two `product-craft` marks in `AGENTS.md` and `CLAUDE.md`; `product-craft-cli uninstall` removes the registrations and the skill.
