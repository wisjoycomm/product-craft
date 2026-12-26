# Test cases and art live apart from each spec

What changed: a study writes a feature's test cases in `docs/specs/<feature>/*.md` and its art, animation and sound in `docs/art/<feature>.md`. A tester takes twelve cases at a time. A spec's own "Acceptance cases" heading is still read, now with its sub-headings. Agents working inside Orca run studies, builds and tests in a tab you can watch.
Why: detailed games need many cases, and one long spec handed to one tester ran out of time and context.
How to change it back: move the cases back under the spec's "Acceptance cases" heading; both are read.
