pub fn prepare_desktop_launch(
    exec: &str,
    terminal: bool,
    options: &kaze_system::terminal_launch::Options,
) -> Result<Vec<String>, kaze_system::desktop_entry_launch::PrepareError> {
    kaze_system::desktop_entry_launch::prepare_command(
        exec,
        terminal,
        &kaze_system::desktop_entry_launch::ExecContext::default(),
        options,
    )
}
