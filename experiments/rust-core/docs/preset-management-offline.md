# Offline preset management

The Rust library exposes `saved_profile_library::management` for an already selected
saved-library document. The editor admits bytes, not paths. Preparing or committing
edits performs no file or device I/O and consults no scheduler or clock. Use it on an explicitly supplied
fixture; successful admission means the schema is valid, not that the document
is authentic, current, safe to apply, or linked to the current monitor.

1. Call `Editor::admit(bytes)`. A malformed, empty, or oversized document fails
   admission. An explicitly empty library is
   `{"profiles":[],"rules":[],"applicationIncomplete":false}`.
2. Inspect `current()` or `selected(id)`, and keep the associated `revision()`.
   Use `prepare(&revision, Edit::…)` to validate one edit and inspect its candidate
   with `Draft::preview()`. Dropping it cancels the change.
3. After explicit selection, `commit(draft)` only replaces the editor's own
   in-memory state. Changed commits invalidate old revisions/drafts. An unchanged
   edit does not update its timestamp, bytes or revision. A fresh editor cannot
   accept drafts or revisions from another editor, even for identical input.

Insert accepts only portable settings JSON, such as a capture or settings export.
Clone carries the settings object including extensions, but no profile metadata,
rule, activity or device binding. Rename and settings edits keep the exact ID
and array position. IDs are exact, collision-checked, caller supplied, and
`__baseline__` is reserved. Names are trimmed and new name collisions are
checked using Unicode uppercase comparison, not locale-specific collation.
Existing duplicate profile or rule IDs are viewable but block all edits. Existing
dangling references are not repaired or silently adopted by a newly inserted ID.

Assignments support the pinned Python scalar edit allowlist, with explicit null
or omission for optional fields and full candidate validation. Unmodified fields
do not acquire defaults. Do not change settings on an active preset or one
referenced by a saved session. An incomplete prior application blocks inserts,
clones and settings changes, but never gets implicitly reset. Deletion is limited
to presets with no known rule, current active pointer or session reference; this
includes disabled rules and both session targets. No edits cascade into other records. Fields in uninterpreted extensions are preserved, but their
semantics and possible references are unknown.

The typed decoder is the admission/revalidation boundary. Changed containers may
be re-encoded as compact UTF-8 with reordered keys; untouched JSON values retain
their tokens, including explicit nulls, exact integers and unknown extension
values. This is not a byte-identical formatter. It adds no file writer and does not
address authorization, stable read selection or conflict detection across processes.

`preview_activation` reuses the saved-profile planner. The caller supplies a
target ID, source, signal family, whether to include backlight, and optionally
a specific saved profile ID for comparison. It never assumes that an existing
active pointer is a reliable baseline. A mismatched signal yields the existing
planner's empty field report; the report carries simulation-only status and the
saved incomplete-application flag. It never selects an active profile, changes
device binding or dispatches a command, even when every planned field matches.

## Editing schedule rules

Use the same revision, preparation and commit steps with
`Edit::Schedule(RuleEdit::…)`. Read the ordered rules from
`current().rules` or `draft.preview().rules`. IDs are exact and stable;
the caller supplies a distinct ID and explicit enabled flag when inserting.
Update the target, enabled flag and/or both window endpoints together. Move by
signed offset in the saved list (positive goes toward higher priority); an
out-of-range move is rejected, and a zero move or same-value update is a no-op
with no revision change. A delete removes one rule, not its preset or any other
rule. A disabled rule still holds a reference to its preset.

Both endpoints must be in 0–1439 and different: an equal window is neither
empty nor all day, it is invalid. A window includes its start and excludes its
end. A later start than end wraps across midnight. Overlap is valid, including
identical windows on different rules; the last enabled matching rule wins.
This is a daily nominal wall-clock model, not weekday, dated, timezone, or DST
scheduling. Edit commit does not evaluate even the current window.

An inserted, moved or updated rule must target an exactly matching existing
preset, even while disabled. An already dangling rule can be explicitly
retargeted or removed; unrelated legacy data remains untouched. A rule named by
a saved session cannot be deleted, newly created under that ID, or changed
(its priority alone can move). The session, active preset, device identity and
incomplete-application marker are left intact. A successful offline commit
neither clears that marker nor attests that the resulting file is safe to apply.

Sources: MIT Swift `ProfileCoordinator`, `ProfileScheduleWindow` and
`ScheduledTaskList` at `6786a876f9ee5fbd31fbb037bb026ab93da6ca9d`; Python
`gpro_automation_view`, `gpro_profiles` and `gpro_profile_store` at
`46e01939865c12c9ce733152e87494bf2f5403b5`. Swift saves and rechecks scheduling;
Python's save helper can upsert while its partial edit keeps order and enabled
state. This editor separates insertion from update, preserves raw extension
values, and deliberately does neither automatic evaluation nor persistence.
There is no timer, wake subscription, settings-file update, or monitor action.
