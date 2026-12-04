use futures_util::{Stream, StreamExt};
use zbus::{
    fdo::DBusProxy,
    names::{OwnedBusName, OwnedUniqueName},
    Connection,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NameChange {
    pub name: OwnedBusName,
    pub previous_owner: Option<OwnedUniqueName>,
    pub owner: Option<OwnedUniqueName>,
}

pub async fn name_changes(
    connection: &Connection,
) -> zbus::Result<impl Stream<Item = NameChange> + use<>> {
    let daemon = DBusProxy::new(connection).await?;
    Ok(daemon
        .receive_name_owner_changed()
        .await?
        .filter_map(|signal| async move {
            let args = signal.args().ok()?;
            Some(NameChange {
                name: args.name.to_owned().into(),
                previous_owner: args.old_owner.as_ref().map(|owner| owner.to_owned().into()),
                owner: args.new_owner.as_ref().map(|owner| owner.to_owned().into()),
            })
        }))
}
