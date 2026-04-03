# TODO

<!-- agent --> Evaluate whether v1 should offer a read-only safety mode when external tooling is actively changing the same vault at high frequency.
<!-- agent --> Decide whether multi-vault support should remain a post-v1 root-switch flow or expand to concurrent vault sessions.
<!-- agent --> Assess future Git integration for note history and recovery workflows common in Obsidian-based knowledge bases.
<!-- agent --> Revisit plugin and extension boundaries once the command bridge and task queue stabilize.
<!-- agent --> Reassess mobile support only after desktop file-access and sync semantics are proven stable.
<!-- agent --> Decide whether crash-recovery drafts should be stored only in SQLite, only as sidecar files, or as a hybrid journal with pruning rules.
<!-- agent --> Revisit whether progressive hydration should prioritize the visible tree region, the last active folder, or explicit pinned notes when vault size becomes large.
<!-- agent --> Evaluate whether optional read-only mode should activate automatically when external churn or repeated conflicts suggest the vault is unstable.
<!-- agent --> Decide whether Obsidian CSS snippet compatibility belongs in v1 styling or a later theming/extensibility phase.
<!-- agent --> Revisit whether lockfile detection is reliable enough to complement conflict-based safety when Obsidian is open at the same time.
