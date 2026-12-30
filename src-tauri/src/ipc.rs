//! Everything the UI can call and listen for, gathered in one builder: the
//! app mounts it to handle commands and send events, and a test exports it
//! as the new UI's TypeScript bindings in `ui/src/api/bindings.ts`.

use tauri::Wry;
use tauri_specta::{collect_commands, Builder, ErrorHandlingMode};

use crate::{api, events};

/// The commands and events, with the settings the bindings are exported
/// with:
/// - a command resolves to `{ status: "ok", data }` or
///   `{ status: "error", error }` rather than throwing;
/// - 64-bit and pointer-sized integers are typed `number`. Sizes, counts and
///   times stay far below 2^53, where a JavaScript number stops being exact.
pub fn builder() -> Builder<Wry> {
    Builder::<Wry>::new()
        .commands(collect_commands![
            api::files::folder_list,
            api::files::folder_list_stop,
            api::files::folder_home,
            api::disk::disk_scan,
            api::disk::disk_choose,
            api::disk::disk_progress,
            api::disk::disk_page,
            api::disk::disk_inspect,
            api::disk::disk_destination,
            api::disk::disk_protect,
            api::disk::disk_review,
            api::disk::disk_resume,
            api::disk::disk_compare,
            api::disk::disk_matches,
            api::disk::disk_junk,
            api::disk::disk_media,
            api::disk::disk_media_progress,
            api::disk::disk_tracking,
            api::disk::disk_apps,
            api::disk::disk_uninstall,
            api::disk::disk_flatpak,
            api::disk::disk_nix_roots,
            api::disk::disk_nix_closure,
            api::disk::disk_nix_remove,
            api::disk::disk_nix_garbage,
            api::disk::disk_compare_progress,
            api::files::folder_create,
            api::files::file_create,
            api::files::entry_exists,
            api::files::entry_details,
            api::files::entry_rename,
            api::files::entry_chmod,
            api::files::paths_same_device,
            api::jobs::job_start,
            api::jobs::job_list,
            api::jobs::job_cancel,
            api::jobs::job_pause,
            api::jobs::job_resume,
            api::jobs::job_start_now,
            api::jobs::job_retry,
            api::jobs::job_dismiss,
            api::search::search_run,
            api::preview::preview_text,
            api::preview::preview_bytes,
            api::preview::preview_stream_url,
            api::preview::checksum_file,
            api::preview::checksum_compare,
            api::library::favorites_list,
            api::library::favorites_change,
            api::library::favorite_add,
            api::library::favorite_rename,
            api::library::favorite_remove,
            api::library::favorite_move,
            api::library::groups_list,
            api::library::group_add,
            api::library::group_rename,
            api::library::group_remove,
            api::library::tags_list,
            api::library::tags_set,
            api::library::tags_move,
            api::library::recents_list,
            api::library::recents_push,
            api::library::recents_remove,
            api::library::recents_clear,
            api::library::journal_list,
            api::library::journal_clear,
            api::library::journal_log,
            api::library::backup_settings,
            api::library::backup_settings_save,
            api::library::backup_folder_choose,
            api::library::prefs_load,
            api::library::prefs_save,
            api::drives::drives_list,
            api::drives::drive_mount,
            api::drives::drive_unlock,
            api::drives::drive_eject,
            api::network::network_browse,
            api::network::network_servers,
            api::network::network_connect_address,
            api::launch::launch_default,
            api::launch::launch_choices,
            api::launch::launch_icon,
            api::launch::launch_with,
            api::launch::launch_reset_default,
            api::launch::launch_editor,
            api::launch::launch_tool,
            api::launch::tool_runs,
            api::launch::tool_output,
            api::launch::tool_limits,
            api::launch::tool_stop,
            api::launch::launch_reveal,
            api::launch::launch_terminal,
            api::desktop::folders_compare,
            api::desktop::git_info,
            api::desktop::watch_folders,
            api::desktop::clipboard_put_files,
            api::desktop::clipboard_get_files,
            api::desktop::button_layout,
            api::desktop::shows_take,
            api::desktop::app_quit,
            api::desktop::app_keep_running,
            api::remote::remote_add,
            api::remote::remote_get,
            api::remote::remote_update,
            api::remote::remote_delete,
            api::remote::remote_dependents,
            api::remote::remote_test,
            api::remote::remote_answer,
            api::remote::remote_set_open,
            api::remote::remote_home,
            api::remote::remote_host_key,
            api::remote::remote_trust_host_key,
            api::remote::ssh_identities,
        ])
        .events(events::all())
        .error_handling(ErrorHandlingMode::Result)
        .dangerously_cast_bigints_to_number()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use specta_typescript::Typescript;

    use super::*;
    use crate::backend::scratch::Scratch;

    /// Where the bindings are checked in, relative to `src-tauri`.
    const BINDINGS: &str = "../ui/src/api/bindings.ts";

    /// The top of the bindings file.
    const HEADER: &str = "// Phyle's commands and events, generated by `cargo test` from the Rust \
                          backend (src-tauri/src/ipc.rs). Don't edit by hand.";

    /// The bindings as the backend exports them now.
    fn exported() -> String {
        let scratch = Scratch::new("bindings");
        let path = scratch.join("bindings.ts");
        builder()
            .export(Typescript::default().header(HEADER), &path)
            .expect("export the bindings");
        fs::read_to_string(&path).expect("read the exported bindings")
    }

    /// Compares the exported bindings with the checked-in file. When they
    /// differ, the file is rewritten and the test fails, so stale bindings
    /// never pass CI; committing the rewritten file fixes it.
    #[test]
    fn the_checked_in_bindings_match_the_backend() {
        let fresh = exported();
        let checked_in = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(BINDINGS);
        if fs::read_to_string(&checked_in).ok().as_deref() == Some(fresh.as_str()) {
            return;
        }

        fs::create_dir_all(checked_in.parent().expect("bindings folder"))
            .expect("create the bindings folder");
        fs::write(&checked_in, &fresh).expect("write the bindings");
        panic!("ui/src/api/bindings.ts was out of date and has been rewritten; commit it");
    }

    #[test]
    fn every_event_keeps_the_name_the_old_ui_listens_for() {
        let bindings = exported();

        for name in [
            "job:changed",
            "watch:changed",
            "edit-sync:done",
            "edit-sync:failed",
            "search:results",
            "network:changed",
        ] {
            assert!(
                bindings.contains(&format!("(\"{name}\")")),
                "no event named {name}"
            );
        }
    }
}
