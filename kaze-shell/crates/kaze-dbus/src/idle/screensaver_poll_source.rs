use super::ScreenSaver;
use crate::{logind::LogindService, SystemBus};
use futures_util::{pin_mut, StreamExt};

pub async fn monitor_logind(bus: &SystemBus, saver: &ScreenSaver) -> zbus::Result<()> {
    let logind = LogindService::new(bus.clone());
    let manager = logind.manager().await?;
    let name = manager.destination().as_str();
    let owners = crate::session_bus_poll_source::name_changes(bus.connection()).await?;
    let properties = crate::system_bus_poll_source::property_changes(&manager).await?;
    pin_mut!(owners, properties);
    refresh(&manager, saver).await;
    loop {
        let relevant = tokio::select! {
            owner = owners.next() => {
                let Some(owner) = owner else { break };
                owner.name.as_str() == name
            }
            update = properties.next() => {
                let Some((changed, invalidated)) = update else { break };
                changed.contains_key("BlockInhibited") || invalidated.iter().any(|key| key == "BlockInhibited")
            }
        };
        if relevant {
            refresh(&manager, saver).await;
        }
    }
    saver.set_logind_inhibited("").await;
    Ok(())
}

async fn refresh(manager: &zbus::Proxy<'_>, saver: &ScreenSaver) {
    let value = crate::property::<String>(manager, "BlockInhibited")
        .await
        .unwrap_or_default();
    saver.set_logind_inhibited(&value).await;
}
