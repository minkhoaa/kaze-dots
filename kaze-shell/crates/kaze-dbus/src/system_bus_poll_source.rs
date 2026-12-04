use futures_util::{Stream, StreamExt};
use zbus::{
    fdo::DBusProxy, message::Type, names::BusName, Connection, Message, MessageStream, Proxy,
};

pub async fn property_changes(
    proxy: &Proxy<'_>,
) -> zbus::Result<impl Stream<Item = (crate::Properties, Vec<String>)> + use<>> {
    let properties = crate::proxy(
        proxy.connection(),
        proxy.destination().as_str(),
        proxy.path().as_str(),
        "org.freedesktop.DBus.Properties",
    )
    .await?;
    let signals = properties
        .receive_signal_with_args("PropertiesChanged", &[(0, proxy.interface().as_str())])
        .await?;
    Ok(signals.filter_map(|message| async move {
        let (_, changed, invalidated) = message
            .body()
            .deserialize::<(String, crate::Properties, Vec<String>)>()
            .ok()?;
        Some((changed, invalidated))
    }))
}

pub async fn signals(
    proxy: &Proxy<'_>,
    member: &'static str,
) -> zbus::Result<impl Stream<Item = Message> + use<>> {
    proxy.receive_signal(member).await
}

pub async fn service_signals(
    connection: &Connection,
    name: &str,
    path_namespace: &str,
) -> zbus::Result<impl Stream<Item = Message> + use<>> {
    let stream = MessageStream::for_match_rule(
        zbus::MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(name)?
            .path_namespace(path_namespace)?
            .build(),
        connection,
        Some(128),
    )
    .await?;
    let daemon = DBusProxy::new(connection).await?;
    let name = BusName::try_from(name)?.to_owned();
    Ok(stream.filter_map(move |message| {
        let daemon = daemon.clone();
        let name = name.clone();
        async move {
            let message = message.ok()?;
            let owner = daemon.get_name_owner(name).await.ok()?;
            (message.header().sender() == Some(&owner)).then_some(message)
        }
    }))
}
