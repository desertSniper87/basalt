# ADR-005 Draft Recovery and Crash Safety

**Status**: Accepted

## Context

`SessionJournalService` improves durability for unsaved editor state, but users still need a clear recovery experience after crashes or forced shutdowns. A journaling mechanism without a recovery policy can leave drafts stranded, confusing, or silently overwritten.

## Decision

- Store crash-recovery drafts in SQLite as the primary journal for unsaved editor buffers.
- Also write a timestamped on-disk backup artifact for recovery-worthy drafts so users retain a simple last-resort copy outside the local database.
- On launch, detect recoverable drafts and present a recovery flow that can:
  - restore the draft into the current session,
  - compare it against the current on-disk note,
  - discard the draft explicitly.
- Treat recovery as user-visible state, not silent mutation. If a draft conflicts with newer on-disk content, the app must show a diff/review flow before replacing anything.

## Consequences

- Crash recovery becomes more trustworthy because drafts are durable in more than one place.
- The implementation must prune stale drafts and backups to avoid unbounded growth.
- Launch flow becomes slightly more complex because recovery detection and UI review are part of the startup path.
