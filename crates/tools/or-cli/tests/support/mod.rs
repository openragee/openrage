//! What the command tests share: a configuration folder that is not the owner's.

/// Point this process's configuration at a folder under the build's target folder, so the project lock a command takes is
/// kept there and not in the owner's configuration.
///
/// ⚠ A child started with `OPENRAGE_CONFIG_DIR` keeps the folder it names: the in-process override would win over the variable.
pub fn scratch_config() {
    if std::env::var_os(or_title::config::CONFIG_DIR_VARIABLE).is_none() {
        or_title::config::set_config_dir_override(
            std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("config"),
        );
    }
}
