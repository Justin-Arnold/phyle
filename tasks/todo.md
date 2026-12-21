# Smarter Open With verification

[Feature plan](plan.md) for the 0.2.0 preview.

## Application matching

- [x] **1. Identify formats.** Recognise Matroska aliases, JPG/JPEG and HTM/HTML. Distinguish unrelated types and unrecognised files.
- [x] **2. Rank handlers.** Place the Phyle default first, then the desktop default and the other recommendations in alphabetical order. Deduplicate desktop IDs.
- [x] **3. Separate other apps.** Keep unrelated apps out of MKV recommendations and leave an empty recommendation list unselected. Check the chosen app again at launch.

## Saved defaults

- [x] **4. Migrate preferences.** Merge old keys transactionally. Test conflicting timestamps, a missing newer app, ties, repeated upgrade and rollback on failure.
- [x] **5. Preserve one-time choices.** Keep existing defaults unless the user chooses to remember an app and the launch succeeds.
- [x] **6. Reset by format.** Clear the Phyle choice without opening a file or changing the desktop default. Check that superseded keys stay cleared.

## Search and icons

- [x] **7. Search installed apps.** Include collapsed apps. Restore the previous view when clearing the query. Keep keyboard selection valid and disable Open without a selection.
- [x] **8. Load icons on demand.** Resolve desktop icons for visible rows, share requests between menu and chooser, and use a fallback if lookup or decoding fails.

## File menu

- [x] **9. Capture the selection.** Look up choices on submenu open. Discard stale results and keep paths in display order.
- [x] **10. Offer direct launches.** Keep the first five suggestions and a separate chooser action. Test keyboard access, the menu filter and access to the sixth app with one lookup.

## Multiple files

- [x] **11. Build arguments.** Test path and URI lists, separate invocations, selection order, spaces, quotes, percent signs and missing placeholders.
- [x] **12. Validate the batch.** Reject directories and mixed types. Check nine versus ten separate requests and fifty files in one request. Recheck the app and count on approval.
- [x] **13. Confirm large batches.** Test cancellation and approval, including the absence of a preference change on cancellation.

## Integration

- [x] **14. Preserve remote and archive handling.** Test discovery without download or extraction, copied format mismatch, partial failure and save-back registration for successful launches.
- [x] **15. Check the packaged application.** Exercise the desktop workflow in a disposable profile. Build the preview documentation and run the checks below.

## Verification results

The Linux x86-64 package passed the Nix checks, including 1,091 Rust tests with three ignored. The UI passed 898 unit tests and 303 WebKit tests. The production frontend, changelog checks and documentation build passed.

A temporary desktop profile used recording applications to verify the following behaviours.

- An MKV suggested its player and excluded an unrelated game. Search still found the game. Broken icons used the fallback. An unknown extension with a missing default opened the chooser with no selection.
- Ten mixed JPG and JPEG files arrived as ten ordered arguments for a list-aware app. Cancelling the single-file prompt launched nothing. Approving it started ten processes, one per file.
- A one-time override left the saved JPEG app intact. Open and Edit both used it after a restart. With conflicting legacy preferences, the newest installed app won. Reset stayed cleared after a restart.
- Two selected JPEGs in a ZIP opened in a single request. The next start cleaned up the extracted copies.

Remote save-back registration and partial failures were covered with test fixtures. The desktop check used local and archived files. Gneiss currently has only a dark palette.

## Commands

Run from the repository root in `nix develop`. Use `npm ci` for a fresh checkout and `npm run tauri dev` for manual testing with a disposable profile.

### Focused checks

```sh
(cd src-tauri && cargo test --lib --locked launch::)
(cd src-tauri && cargo test --lib --locked db::tests::default_apps)
(cd src-tauri && cargo test --lib --locked ipc::tests::the_checked_in_bindings_match_the_backend)
npm run ui:test:browser -- FileOperations.browser.test.ts Tools.browser.test.ts
```

When a command type changes, the binding test rewrites stale `ui/src/api/bindings.ts` and fails once. Review the generated diff, rerun the test and include the bindings with the command change. If a schema change proves necessary, run `npm run db:generate` and verify every supported rollback target.

### Release checks

```sh
npm run changelog:check
npm run ui:check
npm run ui:test:browser
npm run build
(cd site && npm run build)
(cd src-tauri && cargo fmt --check)
(cd src-tauri && cargo clippy --locked --all-targets -- -D warnings)
(cd src-tauri && cargo test --lib --locked)
nix flake check -L
```
