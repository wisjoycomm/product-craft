# A project's token count no longer adds Codex's earlier turns again

What changed: when Codex goes on in the same conversation, only the tokens of its new turn are added to the project's count. A conversation started before this update has one turn left out, and the count then shows a "+".
Why: Codex reports the whole conversation's tokens after every turn, and each report was added in full, so the count could be several times too high.
How to change it back: there is no setting for this. Counts saved before this update stay as they were.
