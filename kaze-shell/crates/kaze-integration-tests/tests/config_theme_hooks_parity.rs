#![deny(clippy::unwrap_used)]

use std::error::Error;
use std::sync::{Arc, Mutex};

use kaze_config::config_service::{ConfigPaths, ConfigService};
use kaze_hooks::hook_manager::{HookKind, HookManager, HooksConfig};
use kaze_security::{
    initialize_security_primitives, read_encrypted_file, write_encrypted_file, EncryptedReadStatus,
    EncryptionContext, SecureKey,
};
use kaze_theme::palette_generator::{generate, TARGET_BUFFER_LEN};
use kaze_theme::scheme::Scheme;
use kaze_theme::template_engine::{create_context, render_template, RenderOptions};

#[test]
fn isolated_config_theme_and_hooks_workflow() -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let config_root = directory.path().join("config");
    let state_root = directory.path().join("state");
    std::fs::create_dir_all(&config_root)?;
    std::fs::write(
        config_root.join("20-user.toml"),
        "[general]\nscale = 1.25\n",
    )?;
    let paths = ConfigPaths::new(&config_root, &state_root);
    let service = ConfigService::with_watch(paths, false)?;
    assert!(service.problem().is_none());
    assert!(!service.config_table().is_empty());

    let pixels = vec![48_u8; TARGET_BUFFER_LEN];
    let palette = generate(&pixels, Scheme::TonalSpot)?;
    assert!(!palette.dark.is_empty());
    assert!(!palette.light.is_empty());
    let context = create_context(&palette, RenderOptions::default());
    let rendered = render_template("primary={{ colors.primary.dark.hex }}", &context);
    assert_eq!(rendered.error_count, 0);

    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let captured = Arc::clone(&seen);
    let mut hooks = HookManager::new();
    hooks.set_command_runner_fn(move |command, _| {
        if let Ok(mut values) = captured.lock() {
            values.push(command.to_owned());
        }
        true
    });
    let mut config = HooksConfig::default();
    config.add_command(HookKind::ColorsChanged, "record-theme");
    hooks.reload(config);
    hooks.fire(HookKind::ColorsChanged);
    let calls = seen.lock().map_err(|_| "hook capture poisoned")?;
    assert_eq!(calls.as_slice(), ["record-theme"]);
    Ok(())
}

#[test]
fn encrypted_storage_is_bound_to_the_temporary_object_context() -> Result<(), Box<dyn Error>> {
    assert!(initialize_security_primitives());
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("secrets.enc");
    let key = SecureKey::from_bytes(&[7_u8; 32]).ok_or("invalid test key")?;
    let context = EncryptionContext {
        purpose: "integration-test".to_owned(),
        object_id: "theme-token".to_owned(),
    };
    let plaintext = b"private-theme-value";
    assert!(write_encrypted_file(&path, plaintext, &key, &context));
    let loaded = read_encrypted_file(&path, &key, &context, 1024);
    assert_eq!(loaded.status, EncryptedReadStatus::Success);
    assert_eq!(loaded.plaintext.as_slice(), plaintext);
    let wrong_context = EncryptionContext {
        purpose: "integration-test".to_owned(),
        object_id: "other-token".to_owned(),
    };
    assert_eq!(
        read_encrypted_file(&path, &key, &wrong_context, 1024).status,
        EncryptedReadStatus::AuthenticationFailed
    );
    Ok(())
}
