use toml::Value;

use super::config_fields::{absolute_path, is_clock, string_at, CREDENTIAL_SOURCES};
use super::ranges::*;
use super::{join_path, Diagnostics, Field};

const SIDEBAR_MODES: &[&str] = &["full", "compact", "none"];
const SHORTCUT: Field = Field::table("", &[Field::string("type")]);

pub(super) const CONTROL_CENTER: Field = Field::table(
    "control_center",
    &[
        Field::choices("sidebar", SIDEBAR_MODES),
        Field::choices("sidebar_section", SIDEBAR_MODES),
        Field::int("width").ranged(CONTROL_CENTER_WIDTH),
        Field::bool("show_shortcut_labels"),
        Field::bool("show_session_button"),
        Field::bool("show_avatar_border"),
        Field::strings("hidden_tabs"),
        Field::strings("sidebar_order"),
        Field::table(
            "calendar",
            &[
                Field::bool("show_events_card"),
                Field::bool("show_week_numbers"),
                Field::bool("show_events_location"),
                Field::bool("hide_past_events"),
                Field::int("past_events_threshold_minutes").ranged(PAST_EVENTS_THRESHOLD_MINUTES),
            ],
        ),
        Field::table("media", &[Field::bool("show_visualizer")]),
        Field::array("shortcuts", &SHORTCUT),
    ],
);

const ACCOUNT: Field = Field::table(
    "",
    &[
        Field::string("type"),
        Field::string("name"),
        Field::string("color"),
        Field::string("provider"),
        Field::string("server_url"),
        Field::string("username"),
        Field::strings("calendars"),
        Field::choices("credential_source", CREDENTIAL_SOURCES).hard_value(),
        Field::string("password_file"),
        Field::string("client_cert_file"),
        Field::string("client_key_file"),
        Field::string("path"),
        Field::any("url").checked(removed_url),
    ],
)
.checked(check_account);

pub(super) const CALENDAR: Field = Field::table(
    "calendar",
    &[
        Field::bool("enabled"),
        Field::bool("dedupe_events"),
        Field::strings("dedupe_ignore_patterns"),
        Field::int("refresh_minutes").ranged(REFRESH_MINUTES),
        Field::string("event_date_format"),
        Field::string("event_time_format"),
        Field::table(
            "reminders",
            &[
                Field::bool("enabled"),
                Field::bool("use_event_reminders"),
                Field::int("default_lead_minutes").ranged(REMINDER_LEAD_MINUTES),
                Field::string("all_day_digest_time").checked(check_digest_time),
            ],
        ),
        Field::named_table("account", &[], &ACCOUNT),
        Field::any("accounts").checked(removed_accounts),
    ],
);

fn removed_accounts(value: &Value, path: &str, diag: &mut Diagnostics) {
    if value.is_array() {
        diag.error(
            path,
            "calendar accounts now use [calendar.account.<id>] named tables",
        );
    } else {
        diag.warn_with_code(path, "unknown setting", "config.unknown-setting");
    }
}

fn removed_url(_: &Value, path: &str, diag: &mut Diagnostics) {
    diag.error(
        path,
        "CalDAV collection url was removed; use provider/server_url discovery syntax instead",
    );
}

fn check_digest_time(value: &Value, path: &str, diag: &mut Diagnostics) {
    if let Some(time) = value.as_str() {
        if !time.is_empty() && !is_clock(time) {
            diag.warn(
                path,
                format!(
                    "{time:?} is not a time of day in HH:MM form; the all-day digest is disabled"
                ),
            );
        }
    }
}

fn valid_caldav_server_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty()
        || authority.contains('@')
        || url
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\')
    {
        return false;
    }
    match scheme {
        "https" => true,
        "http" => {
            const LOOPBACK_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];
            LOOPBACK_HOSTS.contains(&authority)
                || authority.rsplit_once(':').is_some_and(|(host, port)| {
                    LOOPBACK_HOSTS.contains(&host)
                        && port.bytes().all(|byte| byte.is_ascii_digit())
                        && port.parse::<u16>().is_ok_and(|port| port != 0)
                })
        }
        _ => false,
    }
}

fn check_account(value: &Value, path: &str, diag: &mut Diagnostics) {
    let Some(account) = value.as_table() else {
        return;
    };
    let kind = string_at(account, "type");
    let file_credentials = string_at(account, "credential_source").trim() == "file";
    let provider = string_at(account, "provider");
    let server = string_at(account, "server_url");
    let password = string_at(account, "password_file");
    let certificate = string_at(account, "client_cert_file");
    let certificate_key = string_at(account, "client_key_file");
    if kind != "caldav" {
        for (set, key) in [
            (file_credentials, "credential_source"),
            (!password.is_empty(), "password_file"),
            (!certificate.is_empty(), "client_cert_file"),
            (!certificate_key.is_empty(), "client_key_file"),
            (
                matches!(kind, "ics" | "vdir") && !string_at(account, "username").is_empty(),
                "username",
            ),
            (
                matches!(kind, "ics" | "vdir") && !provider.is_empty(),
                "provider",
            ),
        ] {
            if set {
                diag.error(
                    join_path(path, key),
                    format!("{key} is only valid for caldav"),
                );
            }
        }
        if kind == "vdir" && !server.is_empty() {
            diag.error(
                join_path(path, "server_url"),
                "server_url is not used for vdir accounts (use path)",
            );
        } else if kind == "ics" && server.is_empty() {
            diag.error(
                join_path(path, "server_url"),
                "ics accounts require server_url (.ics file URL)",
            );
        }
        return;
    }
    match (file_credentials, password.is_empty()) {
        (true, true) => diag.error(
            join_path(path, "password_file"),
            "caldav accounts with credential_source = \"file\" require password_file",
        ),
        (true, false) => absolute_path(password, path, "password_file", diag),
        (false, false) => diag.error(
            join_path(path, "password_file"),
            "password_file requires credential_source = \"file\"",
        ),
        (false, true) => {}
    }
    match (certificate.is_empty(), certificate_key.is_empty()) {
        (true, false) => diag.error(
            join_path(path, "client_key_file"),
            "client_key_file without client_cert_file",
        ),
        (false, true) => diag.error(
            join_path(path, "client_cert_file"),
            "client_cert_file without client_key_file",
        ),
        _ => {}
    }
    if !certificate.is_empty() {
        absolute_path(certificate, path, "client_cert_file", diag);
    }
    if !certificate_key.is_empty() {
        absolute_path(certificate_key, path, "client_key_file", diag);
    }
    match provider {
        "" => diag.error(
            join_path(path, "provider"),
            "caldav accounts require provider = \"icloud\" or \"custom\"",
        ),
        "icloud" if !server.is_empty() => diag.error(
            join_path(path, "server_url"),
            "icloud accounts use the built-in CalDAV server URL",
        ),
        "custom" if server.is_empty() => diag.error(
            join_path(path, "server_url"),
            "custom caldav accounts require server_url",
        ),
        "custom" if !valid_caldav_server_url(server) => diag.error(
            join_path(path, "server_url"),
            "custom caldav server_url must use HTTPS or HTTP on 127.0.0.1, localhost, or [::1]",
        ),
        "icloud" | "custom" => {}
        _ => diag.error(
            join_path(path, "provider"),
            format!("unknown caldav provider {provider:?}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{validate, Severity};

    #[test]
    fn custom_caldav_server_url_requires_https_or_loopback() -> Result<(), toml::de::Error> {
        for (url, valid) in [
            ("http://example.com/dav/", false),
            ("http://localhost.evil.com/dav/", false),
            ("http://127.0.0.1.evil.com/dav/", false),
            ("http://user@127.0.0.1/dav/", false),
            ("http://localhost:bad/dav/", false),
            ("http://localhost/dav/ with-space", false),
            ("http://localhost\\evil.com/dav/", false),
            ("https://example.com/dav/", true),
            ("http://127.0.0.1:8080/dav/", true),
            ("http://localhost/dav/", true),
            ("http://[::1]:8080/dav/", true),
        ] {
            let url = Value::String(url.into());
            let table = format!(
                "[calendar.account.test]\ntype = \"caldav\"\nprovider = \"custom\"\nserver_url = {url}\n"
            )
            .parse()?;
            let diagnostics = validate(&table);
            if valid {
                assert!(diagnostics.entries.is_empty(), "{url}: {diagnostics}");
            } else {
                assert!(
                    diagnostics.entries.iter().any(|entry| {
                        entry.path == "calendar.account.test.server_url"
                            && entry.severity == Severity::Error
                    }),
                    "{url}: {diagnostics}"
                );
            }
        }
        Ok(())
    }
}
