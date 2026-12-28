# Product Craft

Point it at an app, game or website. It works out how it behaves, writes specs and test cases, has
an AI build your own version, has another AI review it, and tests it by using it like a person.

This README is the working guide.

## Status

Early. Each step has automated tests, but the whole loop (study → build → review → test → done)
has not yet been proven on a real feature. Start with a small one.

## Install

Needs Rust 1.97 or later and [Claude Code](https://claude.com/claude-code) (the tester runs only
on it).

```
git clone https://github.com/wisjoycomm/product-craft
cd product-craft
cargo install --locked --path apps/product-craft-cli
cargo install --locked --path apps/product-craft        # desktop app, optional
product-craft-cli init <your project folder>
```

`init` asks before each step: it registers the MCP server and skill with your coding agents and
adds a Product Craft block to the project's `AGENTS.md`. Commit `AGENTS.md` and `CLAUDE.md`, so
new worktrees have them. Run it again after updating.

## What a project holds

| Path | Holds | Who changes it |
|---|---|---|
| `.docs/overview.md`, `.docs/architecture.md`, `.docs/feature-status.md` | the product, its parts, where features stand | study; you approve the architecture |
| `.docs/specs/<feature>.md` | what a feature does | study; you approve |
| `.docs/specs/<feature>/*.md` | its test cases | study or you; locked once approved |
| `.docs/art/<feature>.md` | its art, animation and sound | study, and the builder for what it makes or uses |
| `.docs/reviews/` | what the reviewing AI found | the reviewer |
| `.docs/tests/runs/<date>-<feature>/` | test report, screenshots, logs | the tester |
| `reference/` | your pictures of the original | you |

## Workflow

Run these in the project folder.

**0. Once per project.** If your version uses its own art, say so. Screens are then compared by
layout, not pixel for pixel.

```
product-craft-cli project-originals --project . --likeness own_art
```

**1. Capture the original.** Put screenshots in `reference/<feature>/`: every screen and state
(empty, full, error, popup). For animations, record video and save frames as pictures.

**2. Study.** Writes the spec, the cases and the art file; a second AI checks them. Costs AI
budget.

```
product-craft-cli --allow-run project-study --project . --feature <feature> --notes "Write in English"
```

Leave out `--feature` to study the whole project.

**3. Approve.** Only you. Read the docs first.

```
product-craft-cli project-architecture-approve --project .
product-craft-cli project-feature-approve --project . --feature <feature>
```

**4. Check what's missing.** Free.

```
product-craft-cli --format text project-readiness-check --project .
```

**5. Build, review, test.** For Unity, open the project in the editor with its MCP server on; it
is compiled and played there.

```
product-craft-cli rebuild - - --continue-in . --feature <feature>
```

**6. Read the report** in `.docs/tests/runs/`.

| Result | Next |
|---|---|
| all passed | the feature is `done` |
| something failed | run step 5 again; the builder is told what was found |
| unmeasured | try it yourself, then press **I tried it** in the app |
| you fixed code yourself | `product-craft-cli --allow-run project-feature-test --project . --feature <feature>` |

## Test cases

One numbered line per case in `.docs/specs/<feature>/*.md`, in as many files as suit you
(`1-buttons.md`, `2-rules.md`, `visuals.md`):

```
## Buy button
1. Tap Buy with exactly the price in the wallet: the item is bought and the balance is 0. Check: Play Mode.
2. Tap Buy twice very quickly: it is charged once. Check: Play Mode.
```

- Write one per button, rule, limit, error, empty and full state, and double tap.
- Each case stands on its own: no "same as above". The tester gets 12 at a time.
- Headings group cases. Indented lines are ignored. Every list line in these files is a case.

## Small tasks

```
product-craft-cli rebuild - "the bag's close button is off-centre" --continue-in .
```

This builds and checks, but runs no test cases.

## In Orca

Agents there run studies, builds and tests in a visible tab (`Study:`, `Build:`, `Test:`) and put
the stage on the workspace. The builder, reviewer and tester run inside that one command, so they
don't appear as separate agents.

## Clean room and Deep

**Clean room** (the default for a new install) works only from what can be seen. **Deep** may also
read code, files and page source: add `--deep` to one command, or
`product-craft-cli settings-set --key deep_mode --value true`.

## Limits

- The tester looks and clicks. Cases that need typing, a slow network, a test server or a
  hard-to-reach game state come out **unmeasured**, and block `done`.
- It judges screenshots, so animation timing and smoothness are yours to check.
- 98 cases are nine tester turns of up to 30 minutes each.
- Protected game bundles can't be opened. Don't ship the original's art, sound or models: make
  your own.

## More

- [How the product workflow works](docs/product/README.md)
- [Command line](docs/cli.md) and [all tools](docs/tools.md)
- [Claude Code](docs/claude-code.md), [Codex](docs/codex.md), [Copilot](docs/copilot.md),
  [OpenCode](docs/opencode.md), [Grok](docs/grok.md)
- [Adding to the code](docs/extending.md); rules for agents in [AGENTS.md](AGENTS.md)

## Developing

```
cargo xtask fmt
cargo test -p <crates>
cargo clippy -p <crates> --all-targets -- -D warnings
```

`cargo xtask layers`, `locks`, `secrets`, `wasm` and `tools` check the rest; see `AGENTS.md`.

## License and credits

Product Craft is a fork of the [ArtCraft](https://getartcraft.com/) team's craft-anything.

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
Copyright (c) 2026 ArtCraft Team and the Product Craft contributors
([CONTRIBUTORS.md](CONTRIBUTORS.md)). Required notices are in [NOTICE](NOTICE). Bundled fonts,
icons, images and other assets keep their own open licenses; each is listed in
[ATTRIBUTION.md](ATTRIBUTION.md). The ArtCraft name and logos in `docs/brand/` are their
trademarks and aren't covered ([terms](docs/brand/LICENSE-brand.txt)).
