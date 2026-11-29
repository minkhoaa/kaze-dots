use calloop::channel::Sender as CalloopSender;
use kaze_core::{SystemEvent, UserAccountState};
use std::env;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::mpsc;
use zbus::{Connection, Proxy};

const ACCOUNTS_DEST: &str = "org.freedesktop.Accounts";
const ACCOUNTS_USER_IFACE: &str = "org.freedesktop.Accounts.User";

/// Refresh AccountsService and local avatar fallbacks only at startup and on reload.
pub async fn run_accounts_task(
    conn: Option<Connection>,
    event_tx: CalloopSender<SystemEvent>,
    mut refresh: mpsc::Receiver<()>,
) {
    // SAFETY: `getuid` has no preconditions and always succeeds.
    let uid = unsafe { libc::getuid() };
    let user = env::var("USER").unwrap_or_else(|_| "user".to_string());
    let home = env::var_os("HOME").map(PathBuf::from);
    loop {
        let state = match conn.as_ref() {
            Some(conn) => tokio::time::timeout(
                Duration::from_secs(3),
                query_accounts_service(conn, uid, &user, home.as_deref()),
            )
            .await
            .ok(),
            None => None,
        }
        .unwrap_or_else(|| resolve_account_fallback(None, &user, &user, home.as_deref()));
        if event_tx
            .send(SystemEvent::UserAccountChanged(state))
            .is_err()
            || refresh.recv().await.is_none()
        {
            break;
        }
    }
}

async fn query_accounts_service(
    conn: &Connection,
    uid: u32,
    fallback_user: &str,
    home: Option<&Path>,
) -> UserAccountState {
    let default_path = format!("/org/freedesktop/Accounts/User{uid}");
    let path = if let Ok(manager) = Proxy::new(
        conn,
        ACCOUNTS_DEST,
        "/org/freedesktop/Accounts",
        ACCOUNTS_DEST,
    )
    .await
    {
        manager
            .call::<_, _, zbus::zvariant::OwnedObjectPath>("FindUserById", &i64::from(uid))
            .await
            .map_or(default_path, |path| path.to_string())
    } else {
        default_path
    };
    let Ok(proxy) = zbus::proxy::Builder::<Proxy<'_>>::new(conn)
        .destination(ACCOUNTS_DEST)
        .and_then(|proxy| proxy.path(path))
        .and_then(|proxy| proxy.interface(ACCOUNTS_USER_IFACE))
        .expect("AccountsService destination, object path and interface are valid")
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
    else {
        return resolve_account_fallback(None, fallback_user, fallback_user, home);
    };

    let username = proxy
        .get_property::<String>("UserName")
        .await
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback_user.to_string());
    let real_name = proxy
        .get_property::<String>("RealName")
        .await
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| username.clone());
    let icon_file = proxy.get_property::<String>("IconFile").await.ok();

    resolve_account_fallback(icon_file.as_deref(), &username, &real_name, home)
}

pub fn resolve_account_fallback(
    accounts_icon: Option<&str>,
    username: &str,
    real_name: &str,
    home: Option<&Path>,
) -> UserAccountState {
    let mut state = UserAccountState::from_username(username, real_name);
    let default_icon = Path::new("/var/lib/AccountsService/icons").join(username);
    let account = accounts_icon
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or(default_icon, PathBuf::from);
    for path in std::iter::once(account).chain(home.map(|h| h.join(".face"))) {
        let Ok(reader) = image::ImageReader::open(&path) else {
            continue;
        };
        let Ok(reader) = reader.with_guessed_format() else {
            continue;
        };
        let Ok(image) = reader.decode() else { continue };
        let image = image.thumbnail(96, 96).to_rgba8();
        let (width, height) = image.dimensions();
        let mut pixels = image.into_raw();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            for channel in 0..3 {
                pixel[channel] =
                    ((u16::from(pixel[channel]) * u16::from(pixel[3]) + 127) / 255) as u8;
            }
        }
        state.icon_path = Some(path);
        state.avatar = Some((width, height, pixels.into()));
        break;
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_fallback_prefers_accounts_icon_then_dot_face_then_initials() {
        let dir = std::env::temp_dir().join(format!("kaze-acct-fb-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("isolated account fixtures");

        let acct_icon = dir.join("avatar.png");
        let face_icon = dir.join(".face");
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 255, 0, 255]));
        image.save(&acct_icon).expect("write acct");
        image
            .save_with_format(&face_icon, image::ImageFormat::Png)
            .expect("write face");

        let s1 = resolve_account_fallback(acct_icon.to_str(), "khoa", "Khoa Nguyen", Some(&dir));
        assert_eq!(s1.icon_path.as_deref(), Some(acct_icon.as_path()));
        assert_eq!(s1.initials, "KN");

        std::fs::write(&acct_icon, b"truncated").expect("corrupt avatar");
        let s2 = resolve_account_fallback(acct_icon.to_str(), "khoa", "Khoa Nguyen", Some(&dir));
        assert_eq!(s2.icon_path.as_deref(), Some(face_icon.as_path()));

        std::fs::remove_file(&face_icon).expect(".face removed");
        let s3 = resolve_account_fallback(acct_icon.to_str(), "khoa", "Khoa Nguyen", Some(&dir));
        assert_eq!(s3.icon_path, None);
        assert_eq!(s3.initials, "KN");

        std::fs::remove_dir_all(dir).expect("test cleanup");
    }
}
