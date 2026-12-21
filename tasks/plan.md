# Smarter Open With in Phyle 0.2.0

## Outcome

Pick an appropriate app from the file menu, find any installed app in the chooser and open a selection of files of the same format. Choosing an app once leaves saved preferences intact. Phyle never tracks usage to rank apps.

The first regression case is an MKV with a player installed under an equivalent MIME name. The player should appear immediately. A game should appear only through search or **Show other apps**.

## User experience

- **Open with** shows up to five unique recommendations with icons. Put the saved Phyle default first, the desktop default next if different, then the remaining matches alphabetically. Launch once from this menu. Keep **Choose application…** last and outside the limit, even with no matches.
- **Choose application…** and the palette open the full chooser. Show every recommendation. **Show other apps** reveals the other visible installed applications. With no matches, explain why the list is empty and wait for expansion or a search. Never preselect an unrelated app on expansion.
- **Search** matches app names across the entire visible list, with matching recommendations first. Clearing the query restores the previous expanded or collapsed view. Keep focus and selection valid when filtering. Enter, double-click and Open can only launch a visible choice. No results disable Open. A missing icon gets a generic fallback.
- **Always use this app** starts checked only when neither Phyle nor the desktop has a usable default, including when ordinary Open prompts for an app. Keep the user's choice through searches. Saving succeeds only after the whole launch request succeeds. **Reset to system default** clears Phyle's preference for the format without changing the desktop or launching a file.
- **Multiple files** must share a recognised format. JPEG images with different extensions qualify. JPEG and PNG require separate selections. Explain incompatible selections and never silently open just the focused row. A folder in the selection is ineligible. Ordinary Open keeps its current navigation and archive browsing behaviour.
- **Launch count** determines confirmation. One request for 50 files proceeds. Nine individual launches proceed. Ten or more separate launches require one confirmation naming the app and count. Cancel before any download, extraction, launch or preference change.

## Implementation order

The [checklist](todo.md) records the work and how to verify it.

| Phase | Usable result | Tasks | Depends on |
| --- | --- | --- | --- |
| 1. Application matching | Correct MKV recommendations and access to other installed apps | 1–3 | Existing single-file chooser |
| 2. Saved defaults | One preference per format, with safe upgrade and explicit reset | 4–6 | Format identity and app IDs from phase 1 |
| 3. Search and icons | A searchable chooser with stable keyboard operation | 7–8 | The app groups from phase 1 and selection rules from phase 2 |
| 4. File menu | Five direct choices and a path to the full dialog | 9–10 | Shared chooser data and icons |
| 5. Multiple files | A complete selection opens through either entry point, with confirmation when needed | 11–13 | Shared lookup, defaults and both entry points |
| 6. Integration | Remote edits, archives, upgrade and desktop checks pass | 14–15 | Phases 1–5 |

## Design and risks

**Type identity.** The Rust launch module owns format comparisons. Use [GIO content type equivalence](https://docs.gtk.org/gio/func.content_type_equals.html) and canonical MIME names for recognised formats. A shared viewer, broader parent type or generic unknown result cannot prove equality. Use filename hints for virtual files, then verify before launch. An unrecognised format allows one file at a time and an extension-specific preference when possible. Files without an identifiable type or extension have no shared preference.

**Recommendations.** Replace the exact-string filter and automatic list of every app in [apps.rs](../src-tauri/src/launch/apps.rs). Look up [direct handlers](https://docs.gtk.org/gio/type_func.AppInfo.get_recommended_for_type.html) and use [handlers including fallbacks](https://docs.gtk.org/gio/type_func.AppInfo.get_all_for_type.html) for compatible parent types where appropriate. Keep generic catch-all entries out of recommendations. Use membership from the desktop and a deterministic Phyle sort. Reconcile IDs with installed desktop entries once per lookup, include valid defaults and exclude hidden helpers from the general list. Revalidate the selected installed app at launch, including choices outside recommendations.

**Stored preferences.** Keep the existing SQLite table. Read legacy extension and MIME keys before consolidating a format. Select the most recently saved still-installed app by `updated_at`. For equal timestamps use a stable key order. Preserve unrelated entries, including unknown extensions. Make conversion transactional and repeatable. Clear all superseded keys on reset so a later restart cannot resurrect them. If all saved handlers are missing, retain the newest preference and fall back to the desktop.

**Menu and chooser.** Capture selected entries in display order in [FileList.vue](../ui/src/components/FileList.vue). Ask for choices when the submenu or dialog opens. Do not scan applications for every right-click, keystroke or selected file. Reuse results for the dialog and ignore stale replies after a selection change. Resolve themed and path-based icons in the backend on demand. Use a small bounded cache and keep a fixed space for missing or late icons.

**Execution.** Extend [the launch commands](../src-tauri/src/api/launch.rs) with selection-aware lookup and execution. Rust validates the selection, app ID and expected launch count. Vue handles confirmation and retries only the confirmed request. Require a new confirmation if the app or count changes. Follow the [desktop entry field codes](https://specifications.freedesktop.org/desktop-entry/latest/exec-variables.html) for one argument per file with `%F` or `%U`, and one launch per file with `%f` or `%u`. Treat missing multi-file support conservatively. Pass arguments directly without shell interpolation. Do not retry files already opened.

**Remote and archive files.** Reuse [open.rs](../src-tauri/src/launch/open.rs) and the existing edit synchronisation service. Prepare each file once after approval. If verification fails, stop before sending a mixed selection to the app. Register successfully launched remote copies for save-back even on partial launch failure. Tell the user what opened and what failed. Preserve temporary-file cleanup and local **Show in File Manager**.

## Implementation

[Selection validation and dispatch](../src-tauri/src/launch/open/selection.rs) are shared by the chooser and the file menu. [The launch store](../ui/src/stores/launching.ts) keeps the original paths through confirmation. [The chooser](../ui/src/components/OpenWithView.vue) filters the two app lists locally. [The submenu](../ui/src/components/OpenWithMenu.vue) loads the same lists on demand and passes them to the chooser when requested.
