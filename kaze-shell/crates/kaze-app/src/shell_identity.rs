pub fn shell_application_identity() {
    kaze_core::core::application_identity::set_application_identity(
        kaze_core::core::application_identity::ApplicationIdentity {
            name: "kaze-shell".to_owned(),
            env_prefix: "KAZE_SHELL".to_owned(),
        },
    );
}
