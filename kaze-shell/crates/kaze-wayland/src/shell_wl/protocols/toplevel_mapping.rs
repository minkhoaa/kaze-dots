use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1;
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1;
mod __interfaces {
    use std::ptr::null;
    use wayland_client::backend as wayland_backend;
    use wayland_client::protocol::__interfaces::*;
    use wayland_protocols::ext::foreign_toplevel_list::v1::client::__interfaces::*;
    use wayland_protocols_wlr::foreign_toplevel::v1::client::__interfaces::*;
    struct SyncWrapper<T>(T);
    unsafe impl<const N: usize> Sync
        for SyncWrapper<[*const wayland_backend::protocol::wl_interface; N]>
    {
    }
    unsafe impl<const N: usize> Sync for SyncWrapper<[wayland_backend::protocol::wl_message; N]> {}
    static types_null: SyncWrapper<[*const wayland_backend::protocol::wl_interface; 2]> =
        SyncWrapper([null::<wayland_backend::protocol::wl_interface>(); 2]);
    pub static HYPRLAND_TOPLEVEL_MAPPING_MANAGER_V1_INTERFACE:
        wayland_backend::protocol::Interface = wayland_backend::protocol::Interface {
        name: "hyprland_toplevel_mapping_manager_v1",
        version: 1u32,
        requests: &[
            wayland_backend::protocol::MessageDesc {
                name: "get_window_for_toplevel",
                signature: &[
                    wayland_backend::protocol::ArgumentType::NewId,
                    wayland_backend::protocol::ArgumentType::Object(
                        wayland_backend::protocol::AllowNull::No,
                    ),
                ],
                since: 1u32,
                is_destructor: false,
                child_interface: Some(&HYPRLAND_TOPLEVEL_WINDOW_MAPPING_HANDLE_V1_INTERFACE),
                arg_interfaces: &[&EXT_FOREIGN_TOPLEVEL_HANDLE_V1_INTERFACE],
            },
            wayland_backend::protocol::MessageDesc {
                name: "get_window_for_toplevel_wlr",
                signature: &[
                    wayland_backend::protocol::ArgumentType::NewId,
                    wayland_backend::protocol::ArgumentType::Object(
                        wayland_backend::protocol::AllowNull::No,
                    ),
                ],
                since: 1u32,
                is_destructor: false,
                child_interface: Some(&HYPRLAND_TOPLEVEL_WINDOW_MAPPING_HANDLE_V1_INTERFACE),
                arg_interfaces: &[&ZWLR_FOREIGN_TOPLEVEL_HANDLE_V1_INTERFACE],
            },
            wayland_backend::protocol::MessageDesc {
                name: "destroy",
                signature: &[],
                since: 1u32,
                is_destructor: true,
                child_interface: None,
                arg_interfaces: &[],
            },
        ],
        events: &[],
        c_ptr: Some(&hyprland_toplevel_mapping_manager_v1_interface),
    };
    static hyprland_toplevel_mapping_manager_v1_requests_get_window_for_toplevel_types:
        SyncWrapper<[*const wayland_backend::protocol::wl_interface; 2]> = SyncWrapper([
        &hyprland_toplevel_window_mapping_handle_v1_interface
            as *const wayland_backend::protocol::wl_interface,
        &ext_foreign_toplevel_handle_v1_interface as *const wayland_backend::protocol::wl_interface,
    ]);
    static hyprland_toplevel_mapping_manager_v1_requests_get_window_for_toplevel_wlr_types:
        SyncWrapper<[*const wayland_backend::protocol::wl_interface; 2]> = SyncWrapper([
        &hyprland_toplevel_window_mapping_handle_v1_interface
            as *const wayland_backend::protocol::wl_interface,
        &zwlr_foreign_toplevel_handle_v1_interface
            as *const wayland_backend::protocol::wl_interface,
    ]);
    static hyprland_toplevel_mapping_manager_v1_requests: SyncWrapper<
        [wayland_backend::protocol::wl_message; 3],
    > = SyncWrapper([
        wayland_backend::protocol::wl_message {
            name: b"get_window_for_toplevel\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"no\0" as *const u8 as *const std::os::raw::c_char,
            types: hyprland_toplevel_mapping_manager_v1_requests_get_window_for_toplevel_types
                .0
                .as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"get_window_for_toplevel_wlr\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"no\0" as *const u8 as *const std::os::raw::c_char,
            types: hyprland_toplevel_mapping_manager_v1_requests_get_window_for_toplevel_wlr_types
                .0
                .as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"destroy\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
    ]);
    pub static hyprland_toplevel_mapping_manager_v1_interface:
        wayland_backend::protocol::wl_interface = wayland_backend::protocol::wl_interface {
        name: b"hyprland_toplevel_mapping_manager_v1\0" as *const u8 as *const std::os::raw::c_char,
        version: 1,
        request_count: 3,
        requests: hyprland_toplevel_mapping_manager_v1_requests.0.as_ptr(),
        event_count: 0,
        events: null::<wayland_backend::protocol::wl_message>(),
    };
    pub static HYPRLAND_TOPLEVEL_WINDOW_MAPPING_HANDLE_V1_INTERFACE:
        wayland_backend::protocol::Interface = wayland_backend::protocol::Interface {
        name: "hyprland_toplevel_window_mapping_handle_v1",
        version: 1u32,
        requests: &[wayland_backend::protocol::MessageDesc {
            name: "destroy",
            signature: &[],
            since: 1u32,
            is_destructor: true,
            child_interface: None,
            arg_interfaces: &[],
        }],
        events: &[
            wayland_backend::protocol::MessageDesc {
                name: "window_address",
                signature: &[
                    wayland_backend::protocol::ArgumentType::Uint,
                    wayland_backend::protocol::ArgumentType::Uint,
                ],
                since: 1u32,
                is_destructor: false,
                child_interface: None,
                arg_interfaces: &[],
            },
            wayland_backend::protocol::MessageDesc {
                name: "failed",
                signature: &[],
                since: 1u32,
                is_destructor: false,
                child_interface: None,
                arg_interfaces: &[],
            },
        ],
        c_ptr: Some(&hyprland_toplevel_window_mapping_handle_v1_interface),
    };
    static hyprland_toplevel_window_mapping_handle_v1_requests: SyncWrapper<
        [wayland_backend::protocol::wl_message; 1],
    > = SyncWrapper([wayland_backend::protocol::wl_message {
        name: b"destroy\0" as *const u8 as *const std::os::raw::c_char,
        signature: b"\0" as *const u8 as *const std::os::raw::c_char,
        types: types_null.0.as_ptr(),
    }]);
    static hyprland_toplevel_window_mapping_handle_v1_events: SyncWrapper<
        [wayland_backend::protocol::wl_message; 2],
    > = SyncWrapper([
        wayland_backend::protocol::wl_message {
            name: b"window_address\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"uu\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"failed\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
    ]);
    pub static hyprland_toplevel_window_mapping_handle_v1_interface:
        wayland_backend::protocol::wl_interface = wayland_backend::protocol::wl_interface {
        name: b"hyprland_toplevel_window_mapping_handle_v1\0" as *const u8
            as *const std::os::raw::c_char,
        version: 1,
        request_count: 1,
        requests: hyprland_toplevel_window_mapping_handle_v1_requests
            .0
            .as_ptr(),
        event_count: 2,
        events: hyprland_toplevel_window_mapping_handle_v1_events.0.as_ptr(),
    };
}
use self::__interfaces::*;
pub mod hyprland_toplevel_mapping_manager_v1 {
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
    pub const REQ_GET_WINDOW_FOR_TOPLEVEL_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_GET_WINDOW_FOR_TOPLEVEL_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_GET_WINDOW_FOR_TOPLEVEL_WLR_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_GET_WINDOW_FOR_TOPLEVEL_WLR_OPCODE: u16 = 1u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_DESTROY_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_DESTROY_OPCODE: u16 = 2u16;
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Request<'a> {
        GetWindowForToplevel {
            toplevel: super::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
        },
        GetWindowForToplevelWlr {
            toplevel: super::zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        },
        Destroy,
        #[doc(hidden)]
        __phantom_lifetime {
            phantom: std::marker::PhantomData<&'a ()>,
            never: std::convert::Infallible,
        },
    }
    impl<'a> Request<'a> {
        pub fn opcode(&self) -> u16 {
            match *self {
                Request::GetWindowForToplevel { .. } => 0u16,
                Request::GetWindowForToplevelWlr { .. } => 1u16,
                Request::Destroy => 2u16,
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Event {}
    impl Event {
        pub fn opcode(&self) -> u16 {
            match *self {}
        }
    }
    #[derive(Debug, Clone)]
    pub struct HyprlandToplevelMappingManagerV1 {
        id: ObjectId,
        version: u32,
        data: Option<Arc<dyn ObjectData>>,
        backend: WeakBackend,
    }
    impl std::cmp::PartialEq for HyprlandToplevelMappingManagerV1 {
        fn eq(&self, other: &HyprlandToplevelMappingManagerV1) -> bool {
            self.id == other.id
        }
    }
    impl std::cmp::Eq for HyprlandToplevelMappingManagerV1 {}
    impl PartialEq<Weak<HyprlandToplevelMappingManagerV1>> for HyprlandToplevelMappingManagerV1 {
        fn eq(&self, other: &Weak<HyprlandToplevelMappingManagerV1>) -> bool {
            self.id == other.id()
        }
    }
    impl std::borrow::Borrow<ObjectId> for HyprlandToplevelMappingManagerV1 {
        fn borrow(&self) -> &ObjectId {
            &self.id
        }
    }
    impl std::hash::Hash for HyprlandToplevelMappingManagerV1 {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.id.hash(state)
        }
    }
    impl wayland_client::Proxy for HyprlandToplevelMappingManagerV1 {
        type Request<'request> = Request<'request>;
        type Event = Event;
        #[inline]
        fn interface() -> &'static Interface {
            &super::HYPRLAND_TOPLEVEL_MAPPING_MANAGER_V1_INTERFACE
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
            Ok(HyprlandToplevelMappingManagerV1 {
                id,
                data,
                version,
                backend,
            })
        }
        #[inline]
        fn inert(backend: WeakBackend) -> Self {
            HyprlandToplevelMappingManagerV1 {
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
                Request::GetWindowForToplevel { toplevel } => {
                    let child_spec = {
                        let my_info = conn.object_info(self.id())?;
                        Some ((super :: hyprland_toplevel_window_mapping_handle_v1 :: HyprlandToplevelWindowMappingHandleV1 :: interface () , my_info . version))
                    };
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::NewId(ObjectId::null()));
                        vec.push(Argument::Object(Proxy::id(&toplevel)));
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
                Request::GetWindowForToplevelWlr { toplevel } => {
                    let child_spec = {
                        let my_info = conn.object_info(self.id())?;
                        Some ((super :: hyprland_toplevel_window_mapping_handle_v1 :: HyprlandToplevelWindowMappingHandleV1 :: interface () , my_info . version))
                    };
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::NewId(ObjectId::null()));
                        vec.push(Argument::Object(Proxy::id(&toplevel)));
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
                Request::Destroy {} => {
                    let child_spec = None;
                    let args = smallvec::SmallVec::new();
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
    impl HyprlandToplevelMappingManagerV1 {
        #[allow(clippy::too_many_arguments)]        pub fn get_window_for_toplevel < U : Send + Sync + 'static , D : Dispatch < super :: hyprland_toplevel_window_mapping_handle_v1 :: HyprlandToplevelWindowMappingHandleV1 , U > + 'static > (& self , toplevel : & super :: ext_foreign_toplevel_handle_v1 :: ExtForeignToplevelHandleV1 , qh : & QueueHandle < D > , udata : U) -> super :: hyprland_toplevel_window_mapping_handle_v1 :: HyprlandToplevelWindowMappingHandleV1{
            self . send_constructor (Request :: GetWindowForToplevel { toplevel : toplevel . clone () } , qh . make_data :: < super :: hyprland_toplevel_window_mapping_handle_v1 :: HyprlandToplevelWindowMappingHandleV1 , U > (udata) ,) . unwrap_or_else (| _ | Proxy :: inert (self . backend . clone ()))
        }
        #[allow(clippy::too_many_arguments)]        pub fn get_window_for_toplevel_wlr < U : Send + Sync + 'static , D : Dispatch < super :: hyprland_toplevel_window_mapping_handle_v1 :: HyprlandToplevelWindowMappingHandleV1 , U > + 'static > (& self , toplevel : & super :: zwlr_foreign_toplevel_handle_v1 :: ZwlrForeignToplevelHandleV1 , qh : & QueueHandle < D > , udata : U) -> super :: hyprland_toplevel_window_mapping_handle_v1 :: HyprlandToplevelWindowMappingHandleV1{
            self . send_constructor (Request :: GetWindowForToplevelWlr { toplevel : toplevel . clone () } , qh . make_data :: < super :: hyprland_toplevel_window_mapping_handle_v1 :: HyprlandToplevelWindowMappingHandleV1 , U > (udata) ,) . unwrap_or_else (| _ | Proxy :: inert (self . backend . clone ()))
        }
        #[allow(clippy::too_many_arguments)]
        pub fn destroy(&self) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::Destroy {}, None);
        }
    }
}
pub mod hyprland_toplevel_window_mapping_handle_v1 {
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
    pub const REQ_DESTROY_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_DESTROY_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_WINDOW_ADDRESS_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_WINDOW_ADDRESS_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_FAILED_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_FAILED_OPCODE: u16 = 1u16;
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Request<'a> {
        Destroy,
        #[doc(hidden)]
        __phantom_lifetime {
            phantom: std::marker::PhantomData<&'a ()>,
            never: std::convert::Infallible,
        },
    }
    impl<'a> Request<'a> {
        pub fn opcode(&self) -> u16 {
            match *self {
                Request::Destroy => 0u16,
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Event {
        WindowAddress { address_hi: u32, address: u32 },
        Failed,
    }
    impl Event {
        pub fn opcode(&self) -> u16 {
            match *self {
                Event::WindowAddress { .. } => 0u16,
                Event::Failed => 1u16,
            }
        }
    }
    #[derive(Debug, Clone)]
    pub struct HyprlandToplevelWindowMappingHandleV1 {
        id: ObjectId,
        version: u32,
        data: Option<Arc<dyn ObjectData>>,
        backend: WeakBackend,
    }
    impl std::cmp::PartialEq for HyprlandToplevelWindowMappingHandleV1 {
        fn eq(&self, other: &HyprlandToplevelWindowMappingHandleV1) -> bool {
            self.id == other.id
        }
    }
    impl std::cmp::Eq for HyprlandToplevelWindowMappingHandleV1 {}
    impl PartialEq<Weak<HyprlandToplevelWindowMappingHandleV1>>
        for HyprlandToplevelWindowMappingHandleV1
    {
        fn eq(&self, other: &Weak<HyprlandToplevelWindowMappingHandleV1>) -> bool {
            self.id == other.id()
        }
    }
    impl std::borrow::Borrow<ObjectId> for HyprlandToplevelWindowMappingHandleV1 {
        fn borrow(&self) -> &ObjectId {
            &self.id
        }
    }
    impl std::hash::Hash for HyprlandToplevelWindowMappingHandleV1 {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.id.hash(state)
        }
    }
    impl wayland_client::Proxy for HyprlandToplevelWindowMappingHandleV1 {
        type Request<'request> = Request<'request>;
        type Event = Event;
        #[inline]
        fn interface() -> &'static Interface {
            &super::HYPRLAND_TOPLEVEL_WINDOW_MAPPING_HANDLE_V1_INTERFACE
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
            Ok(HyprlandToplevelWindowMappingHandleV1 {
                id,
                data,
                version,
                backend,
            })
        }
        #[inline]
        fn inert(backend: WeakBackend) -> Self {
            HyprlandToplevelWindowMappingHandleV1 {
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
                    if let (Some(Argument::Uint(address_hi)), Some(Argument::Uint(address))) =
                        (arg_iter.next(), arg_iter.next())
                    {
                        Ok((
                            me,
                            Event::WindowAddress {
                                address_hi,
                                address,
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
                    if let () = () {
                        Ok((me, Event::Failed {}))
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
                Request::Destroy {} => {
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
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    impl HyprlandToplevelWindowMappingHandleV1 {
        #[allow(clippy::too_many_arguments)]
        pub fn destroy(&self) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::Destroy {}, None);
        }
    }
}
