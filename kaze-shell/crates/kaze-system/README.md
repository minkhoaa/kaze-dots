# kaze-system

This library exposes the 41 modules mapped from upstream Kaze Shell's `src/system/`.
It does not start a shell, open a compositor connection, or own a resident event loop.

- Brightness takes connector metadata from the compositor. Register its inotify file descriptor and re-read it after a topology or watch update. Run each returned `BrightnessJob` and pass the completion back to the service, including after reconfiguration. The optional D-Bus connection must be the system bus. Without it, backlight writes use sysfs. DDC jobs use `ddcutil` when configured.
- Location and weather return one `FetchRequest` when due. The caller can use `download` (requires `curl`) or its own HTTPS transport. Route completions by service and serial; the service ignores stale serials. Feed the resolved position into weather and, when applicable, into scheduled brightness and night light.
- System monitoring starts with no deadline. Activate it only while a consumer needs samples, balance metric and disk retains with releases, and sample off the UI thread if hardware or a filesystem could block. GPU probes are gated by metric demand and runtime suspend state.
- The telemetry module is a caller-supplied, explicitly enabled payload helper. The crate does not schedule or send telemetry on its own.

Tests use fixture files, synthetic clocks and captured responses rather than the host desktop, real hardware writes or network services. Run `cargo test -p kaze-system --offline` from `kaze-shell/`.
