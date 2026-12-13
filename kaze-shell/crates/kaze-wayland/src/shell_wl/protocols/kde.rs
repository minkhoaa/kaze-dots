use wayland_client::protocol::*;
mod __interfaces {
    use std::ptr::null;
    use wayland_client::backend as wayland_backend;
    use wayland_client::protocol::__interfaces::*;
    struct SyncWrapper<T>(T);
    unsafe impl<const N: usize> Sync
        for SyncWrapper<[*const wayland_backend::protocol::wl_interface; N]>
    {
    }
    unsafe impl<const N: usize> Sync for SyncWrapper<[wayland_backend::protocol::wl_message; N]> {}
    static types_null: SyncWrapper<[*const wayland_backend::protocol::wl_interface; 2]> =
        SyncWrapper([null::<wayland_backend::protocol::wl_interface>(); 2]);
    pub static ORG_KDE_PLASMA_VIRTUAL_DESKTOP_MANAGEMENT_INTERFACE:
        wayland_backend::protocol::Interface = wayland_backend::protocol::Interface {
        name: "org_kde_plasma_virtual_desktop_management",
        version: 4u32,
        requests: &[
            wayland_backend::protocol::MessageDesc {
                name: "get_virtual_desktop",
                signature: &[
                    wayland_backend::protocol::ArgumentType::NewId,
                    wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    ),
                ],
                since: 1u32,
                is_destructor: false,
                child_interface: Some(&ORG_KDE_PLASMA_VIRTUAL_DESKTOP_INTERFACE),
                arg_interfaces: &[],
            },
            wayland_backend::protocol::MessageDesc {
                name: "request_create_virtual_desktop",
                signature: &[
                    wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    ),
                    wayland_backend::protocol::ArgumentType::Uint,
                ],
                since: 1u32,
                is_destructor: false,
                child_interface: None,
                arg_interfaces: &[],
            },
            wayland_backend::protocol::MessageDesc {
                name: "request_remove_virtual_desktop",
                signature: &[wayland_backend::protocol::ArgumentType::Str(
                    wayland_backend::protocol::AllowNull::No,
                )],
                since: 1u32,
                is_destructor: false,
                child_interface: None,
                arg_interfaces: &[],
            },
        ],
        events: &[
            wayland_backend::protocol::MessageDesc {
                name: "desktop_created",
                signature: &[
                    wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    ),
                    wayland_backend::protocol::ArgumentType::Uint,
                ],
                since: 1u32,
                is_destructor: false,
                child_interface: None,
                arg_interfaces: &[],
            },
            wayland_backend::protocol::MessageDesc {
                name: "desktop_removed",
                signature: &[wayland_backend::protocol::ArgumentType::Str(
                    wayland_backend::protocol::AllowNull::No,
                )],
                since: 1u32,
                is_destructor: false,
                child_interface: None,
                arg_interfaces: &[],
            },
            wayland_backend::protocol::MessageDesc {
                name: "done",
                signature: &[],
                since: 1u32,
                is_destructor: false,
                child_interface: None,
                arg_interfaces: &[],
            },
            wayland_backend::protocol::MessageDesc {
                name: "rows",
                signature: &[wayland_backend::protocol::ArgumentType::Uint],
                since: 2u32,
                is_destructor: false,
                child_interface: None,
                arg_interfaces: &[],
            },
        ],
        c_ptr: Some(&org_kde_plasma_virtual_desktop_management_interface),
    };
    static org_kde_plasma_virtual_desktop_management_requests_get_virtual_desktop_types:
        SyncWrapper<[*const wayland_backend::protocol::wl_interface; 2]> = SyncWrapper([
        &org_kde_plasma_virtual_desktop_interface as *const wayland_backend::protocol::wl_interface,
        null::<wayland_backend::protocol::wl_interface>(),
    ]);
    static org_kde_plasma_virtual_desktop_management_requests: SyncWrapper<
        [wayland_backend::protocol::wl_message; 3],
    > = SyncWrapper([
        wayland_backend::protocol::wl_message {
            name: b"get_virtual_desktop\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"ns\0" as *const u8 as *const std::os::raw::c_char,
            types: org_kde_plasma_virtual_desktop_management_requests_get_virtual_desktop_types
                .0
                .as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"request_create_virtual_desktop\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"su\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"request_remove_virtual_desktop\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"s\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
    ]);
    static org_kde_plasma_virtual_desktop_management_events: SyncWrapper<
        [wayland_backend::protocol::wl_message; 4],
    > = SyncWrapper([
        wayland_backend::protocol::wl_message {
            name: b"desktop_created\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"su\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"desktop_removed\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"s\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"done\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"rows\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"2u\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
    ]);
    pub static org_kde_plasma_virtual_desktop_management_interface:
        wayland_backend::protocol::wl_interface = wayland_backend::protocol::wl_interface {
        name: b"org_kde_plasma_virtual_desktop_management\0" as *const u8
            as *const std::os::raw::c_char,
        version: 4,
        request_count: 3,
        requests: org_kde_plasma_virtual_desktop_management_requests
            .0
            .as_ptr(),
        event_count: 4,
        events: org_kde_plasma_virtual_desktop_management_events.0.as_ptr(),
    };
    pub static ORG_KDE_PLASMA_VIRTUAL_DESKTOP_INTERFACE: wayland_backend::protocol::Interface =
        wayland_backend::protocol::Interface {
            name: "org_kde_plasma_virtual_desktop",
            version: 4u32,
            requests: &[
                wayland_backend::protocol::MessageDesc {
                    name: "request_activate",
                    signature: &[],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "request_enter_output",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 4u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
            ],
            events: &[
                wayland_backend::protocol::MessageDesc {
                    name: "desktop_id",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "name",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "activated",
                    signature: &[],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "deactivated",
                    signature: &[],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "done",
                    signature: &[],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "removed",
                    signature: &[],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "position",
                    signature: &[wayland_backend::protocol::ArgumentType::Uint],
                    since: 3u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "output_entered",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 4u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
            ],
            c_ptr: Some(&org_kde_plasma_virtual_desktop_interface),
        };
    static org_kde_plasma_virtual_desktop_requests: SyncWrapper<
        [wayland_backend::protocol::wl_message; 2],
    > = SyncWrapper([
        wayland_backend::protocol::wl_message {
            name: b"request_activate\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"request_enter_output\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"4s\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
    ]);
    static org_kde_plasma_virtual_desktop_events: SyncWrapper<
        [wayland_backend::protocol::wl_message; 8],
    > = SyncWrapper([
        wayland_backend::protocol::wl_message {
            name: b"desktop_id\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"s\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"name\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"s\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"activated\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"deactivated\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"done\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"removed\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"position\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"3u\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"output_entered\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"4s\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
    ]);
    pub static org_kde_plasma_virtual_desktop_interface: wayland_backend::protocol::wl_interface =
        wayland_backend::protocol::wl_interface {
            name: b"org_kde_plasma_virtual_desktop\0" as *const u8 as *const std::os::raw::c_char,
            version: 4,
            request_count: 2,
            requests: org_kde_plasma_virtual_desktop_requests.0.as_ptr(),
            event_count: 8,
            events: org_kde_plasma_virtual_desktop_events.0.as_ptr(),
        };
}
use self::__interfaces::*;
pub mod org_kde_plasma_virtual_desktop_management {
    use std::os::unix::io::OwnedFd;
    use std::sync::Arc;
    use wayland_client::{
        backend::{
            protocol::{same_interface, Argument, Interface, Message, WEnum},
            smallvec, Backend, InvalidId, ObjectData, ObjectId, WeakBackend,
        },
        Connection, Dispatch, DispatchError, Proxy, QueueHandle, QueueProxyData, Weak,
    };
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_GET_VIRTUAL_DESKTOP_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_GET_VIRTUAL_DESKTOP_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_REQUEST_CREATE_VIRTUAL_DESKTOP_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_REQUEST_CREATE_VIRTUAL_DESKTOP_OPCODE: u16 = 1u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_REQUEST_REMOVE_VIRTUAL_DESKTOP_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_REQUEST_REMOVE_VIRTUAL_DESKTOP_OPCODE: u16 = 2u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_DESKTOP_CREATED_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_DESKTOP_CREATED_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_DESKTOP_REMOVED_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_DESKTOP_REMOVED_OPCODE: u16 = 1u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_DONE_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_DONE_OPCODE: u16 = 2u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_ROWS_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_ROWS_OPCODE: u16 = 3u16;
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Request<'a> {
        GetVirtualDesktop {
            desktop_id: String,
        },
        RequestCreateVirtualDesktop {
            name: String,
            position: u32,
        },
        RequestRemoveVirtualDesktop {
            desktop_id: String,
        },
        #[doc(hidden)]
        __phantom_lifetime {
            phantom: std::marker::PhantomData<&'a ()>,
            never: std::convert::Infallible,
        },
    }
    impl<'a> Request<'a> {
        pub fn opcode(&self) -> u16 {
            match *self {
                Request::GetVirtualDesktop { .. } => 0u16,
                Request::RequestCreateVirtualDesktop { .. } => 1u16,
                Request::RequestRemoveVirtualDesktop { .. } => 2u16,
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Event {
        DesktopCreated { desktop_id: String, position: u32 },
        DesktopRemoved { desktop_id: String },
        Done,
        Rows { rows: u32 },
    }
    impl Event {
        pub fn opcode(&self) -> u16 {
            match *self {
                Event::DesktopCreated { .. } => 0u16,
                Event::DesktopRemoved { .. } => 1u16,
                Event::Done => 2u16,
                Event::Rows { .. } => 3u16,
            }
        }
    }
    #[derive(Debug, Clone)]
    pub struct OrgKdePlasmaVirtualDesktopManagement {
        id: ObjectId,
        version: u32,
        data: Option<Arc<dyn ObjectData>>,
        backend: WeakBackend,
    }
    impl std::cmp::PartialEq for OrgKdePlasmaVirtualDesktopManagement {
        fn eq(&self, other: &OrgKdePlasmaVirtualDesktopManagement) -> bool {
            self.id == other.id
        }
    }
    impl std::cmp::Eq for OrgKdePlasmaVirtualDesktopManagement {}
    impl PartialEq<Weak<OrgKdePlasmaVirtualDesktopManagement>>
        for OrgKdePlasmaVirtualDesktopManagement
    {
        fn eq(&self, other: &Weak<OrgKdePlasmaVirtualDesktopManagement>) -> bool {
            self.id == other.id()
        }
    }
    impl std::borrow::Borrow<ObjectId> for OrgKdePlasmaVirtualDesktopManagement {
        fn borrow(&self) -> &ObjectId {
            &self.id
        }
    }
    impl std::hash::Hash for OrgKdePlasmaVirtualDesktopManagement {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.id.hash(state)
        }
    }
    impl wayland_client::Proxy for OrgKdePlasmaVirtualDesktopManagement {
        type Request<'request> = Request<'request>;
        type Event = Event;
        #[inline]
        fn interface() -> &'static Interface {
            &super::ORG_KDE_PLASMA_VIRTUAL_DESKTOP_MANAGEMENT_INTERFACE
        }
        #[inline]
        fn id(&self) -> ObjectId {
            self.id.clone()
        }
        #[inline]
        fn version(&self) -> u32 {
            self.version
        }
        #[inline]
        fn data<U: Send + Sync + 'static>(&self) -> Option<&U> {
            self.data
                .as_ref()
                .and_then(|arc| arc.data_as_any().downcast_ref::<U>())
        }
        fn object_data(&self) -> Option<&Arc<dyn ObjectData>> {
            self.data.as_ref()
        }
        fn backend(&self) -> &WeakBackend {
            &self.backend
        }
        fn send_request(&self, req: Self::Request<'_>) -> Result<(), InvalidId> {
            let conn = Connection::from_backend(self.backend.upgrade().ok_or(InvalidId)?);
            let id = conn.send_request(self, req, None)?;
            debug_assert!(id.is_null());
            Ok(())
        }
        fn send_constructor<I: Proxy>(
            &self,
            req: Self::Request<'_>,
            data: Arc<dyn ObjectData>,
        ) -> Result<I, InvalidId> {
            let conn = Connection::from_backend(self.backend.upgrade().ok_or(InvalidId)?);
            let id = conn.send_request(self, req, Some(data))?;
            Proxy::from_id(&conn, id)
        }
        #[inline]
        fn from_id(conn: &Connection, id: ObjectId) -> Result<Self, InvalidId> {
            if !same_interface(id.interface(), Self::interface()) && !id.is_null() {
                return Err(InvalidId);
            }
            let version = conn
                .object_info(id.clone())
                .map(|info| info.version)
                .unwrap_or(0);
            let data = conn.get_object_data(id.clone()).ok();
            let backend = conn.backend().downgrade();
            Ok(OrgKdePlasmaVirtualDesktopManagement {
                id,
                data,
                version,
                backend,
            })
        }
        #[inline]
        fn inert(backend: WeakBackend) -> Self {
            OrgKdePlasmaVirtualDesktopManagement {
                id: ObjectId::null(),
                data: None,
                version: 0,
                backend,
            }
        }
        fn parse_event(
            conn: &Connection,
            msg: Message<ObjectId, OwnedFd>,
        ) -> Result<(Self, Self::Event), DispatchError> {
            let me =
                Self::from_id(conn, msg.sender_id.clone()).expect("valid Wayland wire argument");
            let mut arg_iter = msg.args.into_iter();
            match msg.opcode {
                0u16 => {
                    if let (Some(Argument::Str(desktop_id)), Some(Argument::Uint(position))) =
                        (arg_iter.next(), arg_iter.next())
                    {
                        Ok((
                            me,
                            Event::DesktopCreated {
                                desktop_id: String::from_utf8_lossy(
                                    desktop_id
                                        .as_ref()
                                        .expect("valid Wayland wire argument")
                                        .as_bytes(),
                                )
                                .into_owned(),
                                position,
                            },
                        ))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                1u16 => {
                    if let (Some(Argument::Str(desktop_id))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::DesktopRemoved {
                                desktop_id: String::from_utf8_lossy(
                                    desktop_id
                                        .as_ref()
                                        .expect("valid Wayland wire argument")
                                        .as_bytes(),
                                )
                                .into_owned(),
                            },
                        ))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                2u16 => {
                    if let () = () {
                        Ok((me, Event::Done {}))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                3u16 => {
                    if let (Some(Argument::Uint(rows))) = (arg_iter.next()) {
                        Ok((me, Event::Rows { rows }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                _ => Err(DispatchError::BadMessage {
                    sender_id: msg.sender_id,
                    interface: Self::interface().name,
                    opcode: msg.opcode,
                }),
            }
        }
        fn write_request<'a>(
            &self,
            conn: &Connection,
            msg: Self::Request<'a>,
        ) -> Result<
            (
                Message<ObjectId, std::os::unix::io::BorrowedFd<'a>>,
                Option<(&'static Interface, u32)>,
            ),
            InvalidId,
        > {
            match msg {
                Request::GetVirtualDesktop { desktop_id } => {
                    let child_spec = {
                        let my_info = conn.object_info(self.id())?;
                        Some ((super :: org_kde_plasma_virtual_desktop :: OrgKdePlasmaVirtualDesktop :: interface () , my_info . version))
                    };
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::NewId(ObjectId::null()));
                        vec.push(Argument::Str(Some(Box::new(
                            std::ffi::CString::new(desktop_id)
                                .expect("valid Wayland wire argument"),
                        ))));
                        vec
                    };
                    Ok((
                        Message {
                            sender_id: self.id.clone(),
                            opcode: 0u16,
                            args,
                        },
                        child_spec,
                    ))
                }
                Request::RequestCreateVirtualDesktop { name, position } => {
                    let child_spec = None;
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::Str(Some(Box::new(
                            std::ffi::CString::new(name).expect("valid Wayland wire argument"),
                        ))));
                        vec.push(Argument::Uint(position));
                        vec
                    };
                    Ok((
                        Message {
                            sender_id: self.id.clone(),
                            opcode: 1u16,
                            args,
                        },
                        child_spec,
                    ))
                }
                Request::RequestRemoveVirtualDesktop { desktop_id } => {
                    let child_spec = None;
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::Str(Some(Box::new(
                            std::ffi::CString::new(desktop_id)
                                .expect("valid Wayland wire argument"),
                        ))));
                        vec
                    };
                    Ok((
                        Message {
                            sender_id: self.id.clone(),
                            opcode: 2u16,
                            args,
                        },
                        child_spec,
                    ))
                }
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    impl OrgKdePlasmaVirtualDesktopManagement {
        #[allow(clippy::too_many_arguments)]
        pub fn get_virtual_desktop<
            U: Send + Sync + 'static,
            D: Dispatch<super::org_kde_plasma_virtual_desktop::OrgKdePlasmaVirtualDesktop, U>
                + 'static,
        >(
            &self,
            desktop_id: String,
            qh: &QueueHandle<D>,
            udata: U,
        ) -> super::org_kde_plasma_virtual_desktop::OrgKdePlasmaVirtualDesktop {
            self . send_constructor (Request :: GetVirtualDesktop { desktop_id } , qh . make_data :: < super :: org_kde_plasma_virtual_desktop :: OrgKdePlasmaVirtualDesktop , U > (udata) ,) . unwrap_or_else (| _ | Proxy :: inert (self . backend . clone ()))
        }
        #[allow(clippy::too_many_arguments)]
        pub fn request_create_virtual_desktop(&self, name: String, position: u32) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(
                self,
                Request::RequestCreateVirtualDesktop { name, position },
                None,
            );
        }
        #[allow(clippy::too_many_arguments)]
        pub fn request_remove_virtual_desktop(&self, desktop_id: String) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(
                self,
                Request::RequestRemoveVirtualDesktop { desktop_id },
                None,
            );
        }
    }
}
pub mod org_kde_plasma_virtual_desktop {
    use std::os::unix::io::OwnedFd;
    use std::sync::Arc;
    use wayland_client::{
        backend::{
            protocol::{same_interface, Argument, Interface, Message, WEnum},
            smallvec, Backend, InvalidId, ObjectData, ObjectId, WeakBackend,
        },
        Connection, Dispatch, DispatchError, Proxy, QueueHandle, QueueProxyData, Weak,
    };
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_REQUEST_ACTIVATE_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_REQUEST_ACTIVATE_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_REQUEST_ENTER_OUTPUT_SINCE: u32 = 4u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_REQUEST_ENTER_OUTPUT_OPCODE: u16 = 1u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_DESKTOP_ID_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_DESKTOP_ID_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_NAME_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_NAME_OPCODE: u16 = 1u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_ACTIVATED_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_ACTIVATED_OPCODE: u16 = 2u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_DEACTIVATED_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_DEACTIVATED_OPCODE: u16 = 3u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_DONE_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_DONE_OPCODE: u16 = 4u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_REMOVED_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_REMOVED_OPCODE: u16 = 5u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_POSITION_SINCE: u32 = 3u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_POSITION_OPCODE: u16 = 6u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_OUTPUT_ENTERED_SINCE: u32 = 4u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_OUTPUT_ENTERED_OPCODE: u16 = 7u16;
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Request<'a> {
        RequestActivate,
        RequestEnterOutput {
            output_name: String,
        },
        #[doc(hidden)]
        __phantom_lifetime {
            phantom: std::marker::PhantomData<&'a ()>,
            never: std::convert::Infallible,
        },
    }
    impl<'a> Request<'a> {
        pub fn opcode(&self) -> u16 {
            match *self {
                Request::RequestActivate => 0u16,
                Request::RequestEnterOutput { .. } => 1u16,
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Event {
        DesktopId { desktop_id: String },
        Name { name: String },
        Activated,
        Deactivated,
        Done,
        Removed,
        Position { index: u32 },
        OutputEntered { output_name: String },
    }
    impl Event {
        pub fn opcode(&self) -> u16 {
            match *self {
                Event::DesktopId { .. } => 0u16,
                Event::Name { .. } => 1u16,
                Event::Activated => 2u16,
                Event::Deactivated => 3u16,
                Event::Done => 4u16,
                Event::Removed => 5u16,
                Event::Position { .. } => 6u16,
                Event::OutputEntered { .. } => 7u16,
            }
        }
    }
    #[derive(Debug, Clone)]
    pub struct OrgKdePlasmaVirtualDesktop {
        id: ObjectId,
        version: u32,
        data: Option<Arc<dyn ObjectData>>,
        backend: WeakBackend,
    }
    impl std::cmp::PartialEq for OrgKdePlasmaVirtualDesktop {
        fn eq(&self, other: &OrgKdePlasmaVirtualDesktop) -> bool {
            self.id == other.id
        }
    }
    impl std::cmp::Eq for OrgKdePlasmaVirtualDesktop {}
    impl PartialEq<Weak<OrgKdePlasmaVirtualDesktop>> for OrgKdePlasmaVirtualDesktop {
        fn eq(&self, other: &Weak<OrgKdePlasmaVirtualDesktop>) -> bool {
            self.id == other.id()
        }
    }
    impl std::borrow::Borrow<ObjectId> for OrgKdePlasmaVirtualDesktop {
        fn borrow(&self) -> &ObjectId {
            &self.id
        }
    }
    impl std::hash::Hash for OrgKdePlasmaVirtualDesktop {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.id.hash(state)
        }
    }
    impl wayland_client::Proxy for OrgKdePlasmaVirtualDesktop {
        type Request<'request> = Request<'request>;
        type Event = Event;
        #[inline]
        fn interface() -> &'static Interface {
            &super::ORG_KDE_PLASMA_VIRTUAL_DESKTOP_INTERFACE
        }
        #[inline]
        fn id(&self) -> ObjectId {
            self.id.clone()
        }
        #[inline]
        fn version(&self) -> u32 {
            self.version
        }
        #[inline]
        fn data<U: Send + Sync + 'static>(&self) -> Option<&U> {
            self.data
                .as_ref()
                .and_then(|arc| arc.data_as_any().downcast_ref::<U>())
        }
        fn object_data(&self) -> Option<&Arc<dyn ObjectData>> {
            self.data.as_ref()
        }
        fn backend(&self) -> &WeakBackend {
            &self.backend
        }
        fn send_request(&self, req: Self::Request<'_>) -> Result<(), InvalidId> {
            let conn = Connection::from_backend(self.backend.upgrade().ok_or(InvalidId)?);
            let id = conn.send_request(self, req, None)?;
            debug_assert!(id.is_null());
            Ok(())
        }
        fn send_constructor<I: Proxy>(
            &self,
            req: Self::Request<'_>,
            data: Arc<dyn ObjectData>,
        ) -> Result<I, InvalidId> {
            let conn = Connection::from_backend(self.backend.upgrade().ok_or(InvalidId)?);
            let id = conn.send_request(self, req, Some(data))?;
            Proxy::from_id(&conn, id)
        }
        #[inline]
        fn from_id(conn: &Connection, id: ObjectId) -> Result<Self, InvalidId> {
            if !same_interface(id.interface(), Self::interface()) && !id.is_null() {
                return Err(InvalidId);
            }
            let version = conn
                .object_info(id.clone())
                .map(|info| info.version)
                .unwrap_or(0);
            let data = conn.get_object_data(id.clone()).ok();
            let backend = conn.backend().downgrade();
            Ok(OrgKdePlasmaVirtualDesktop {
                id,
                data,
                version,
                backend,
            })
        }
        #[inline]
        fn inert(backend: WeakBackend) -> Self {
            OrgKdePlasmaVirtualDesktop {
                id: ObjectId::null(),
                data: None,
                version: 0,
                backend,
            }
        }
        fn parse_event(
            conn: &Connection,
            msg: Message<ObjectId, OwnedFd>,
        ) -> Result<(Self, Self::Event), DispatchError> {
            let me =
                Self::from_id(conn, msg.sender_id.clone()).expect("valid Wayland wire argument");
            let mut arg_iter = msg.args.into_iter();
            match msg.opcode {
                0u16 => {
                    if let (Some(Argument::Str(desktop_id))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::DesktopId {
                                desktop_id: String::from_utf8_lossy(
                                    desktop_id
                                        .as_ref()
                                        .expect("valid Wayland wire argument")
                                        .as_bytes(),
                                )
                                .into_owned(),
                            },
                        ))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                1u16 => {
                    if let (Some(Argument::Str(name))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::Name {
                                name: String::from_utf8_lossy(
                                    name.as_ref()
                                        .expect("valid Wayland wire argument")
                                        .as_bytes(),
                                )
                                .into_owned(),
                            },
                        ))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                2u16 => {
                    if let () = () {
                        Ok((me, Event::Activated {}))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                3u16 => {
                    if let () = () {
                        Ok((me, Event::Deactivated {}))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                4u16 => {
                    if let () = () {
                        Ok((me, Event::Done {}))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                5u16 => {
                    if let () = () {
                        Ok((me, Event::Removed {}))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                6u16 => {
                    if let (Some(Argument::Uint(index))) = (arg_iter.next()) {
                        Ok((me, Event::Position { index }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                7u16 => {
                    if let (Some(Argument::Str(output_name))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::OutputEntered {
                                output_name: String::from_utf8_lossy(
                                    output_name
                                        .as_ref()
                                        .expect("valid Wayland wire argument")
                                        .as_bytes(),
                                )
                                .into_owned(),
                            },
                        ))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                _ => Err(DispatchError::BadMessage {
                    sender_id: msg.sender_id,
                    interface: Self::interface().name,
                    opcode: msg.opcode,
                }),
            }
        }
        fn write_request<'a>(
            &self,
            conn: &Connection,
            msg: Self::Request<'a>,
        ) -> Result<
            (
                Message<ObjectId, std::os::unix::io::BorrowedFd<'a>>,
                Option<(&'static Interface, u32)>,
            ),
            InvalidId,
        > {
            match msg {
                Request::RequestActivate {} => {
                    let child_spec = None;
                    let args = smallvec::SmallVec::new();
                    Ok((
                        Message {
                            sender_id: self.id.clone(),
                            opcode: 0u16,
                            args,
                        },
                        child_spec,
                    ))
                }
                Request::RequestEnterOutput { output_name } => {
                    let child_spec = None;
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::Str(Some(Box::new(
                            std::ffi::CString::new(output_name)
                                .expect("valid Wayland wire argument"),
                        ))));
                        vec
                    };
                    Ok((
                        Message {
                            sender_id: self.id.clone(),
                            opcode: 1u16,
                            args,
                        },
                        child_spec,
                    ))
                }
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    impl OrgKdePlasmaVirtualDesktop {
        #[allow(clippy::too_many_arguments)]
        pub fn request_activate(&self) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::RequestActivate {}, None);
        }
        #[allow(clippy::too_many_arguments)]
        pub fn request_enter_output(&self, output_name: String) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::RequestEnterOutput { output_name }, None);
        }
    }
}
