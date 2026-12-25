# The app and the CLI see each other's builds

What changed: a build or a study holds a lock on the project (`inbox/building.lock`) for as long as its process lives. While the CLI builds a project, the app shows it as building, says another window or command is working on it, reads its feed and its features every two seconds, and offers no Continue; a second build or study of that project, from the app, the CLI or a tool server, is refused. Back in the app's window, the open project's feed is read again.
Why: the app showed a build the CLI was in the middle of as "Interrupted", with a Continue button that put a second builder in the same folder.
How to change it back: there is no setting for this. The lock is the system's, so it is let go when the process ends, however it ends.
