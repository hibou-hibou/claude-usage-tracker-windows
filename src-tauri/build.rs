fn main() {
    // Declaring the app's commands generates one permission per command
    // ("allow-get-state", ...), so each window only gets the commands listed
    // in its capability file - in particular claude.ai's page can call
    // nothing but cut_fetch_result.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "cut_fetch_result",
            "get_state",
            "get_history",
            "clear_history",
            "refresh_now",
            "set_primary",
            "set_pill_enabled",
            "open_log",
            "open_login",
            "pill_resize",
            "install_update",
            "set_primary_auto",
            "set_autostart",
            "check_updates",
            "sign_out",
            "quit_app",
            "refresh_if_stale",
        ]),
    ))
    .expect("failed to run tauri-build");
}
