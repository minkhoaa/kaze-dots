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
    static types_null: SyncWrapper<[*const wayland_backend::protocol::wl_interface; 0]> =
        SyncWrapper([null::<wayland_backend::protocol::wl_interface>(); 0]);
    pub static HYPRLAND_FOCUS_GRAB_MANAGER_V1_INTERFACE: wayland_backend::protocol::Interface =
        wayland_backend::protocol::Interface {
            name: "hyprland_focus_grab_manager_v1",
            version: 1u32,
            requests: &[
                wayland_backend::protocol::MessageDesc {
                    name: "create_grab",
                    signature: &[wayland_backend::protocol::ArgumentType::NewId],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: Some(&HYPRLAND_FOCUS_GRAB_V1_INTERFACE),
                    arg_interfaces: &[],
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
            c_ptr: Some(&hyprland_focus_grab_manager_v1_interface),
        };
    static hyprland_focus_grab_manager_v1_requests_create_grab_types: SyncWrapper<
        [*const wayland_backend::protocol::wl_interface; 1],
    > = SyncWrapper([
        &hyprland_focus_grab_v1_interface as *const wayland_backend::protocol::wl_interface
    ]);
    static hyprland_focus_grab_manager_v1_requests: SyncWrapper<
        [wayland_backend::protocol::wl_message; 2],
    > = SyncWrapper([
        wayland_backend::protocol::wl_message {
            name: b"create_grab\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"n\0" as *const u8 as *const std::os::raw::c_char,
            types: hyprland_focus_grab_manager_v1_requests_create_grab_types
                .0
                .as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"destroy\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
    ]);
    pub static hyprland_focus_grab_manager_v1_interface: wayland_backend::protocol::wl_interface =
        wayland_backend::protocol::wl_interface {
            name: b"hyprland_focus_grab_manager_v1\0" as *const u8 as *const std::os::raw::c_char,
            version: 1,
            request_count: 2,
            requests: hyprland_focus_grab_manager_v1_requests.0.as_ptr(),
            event_count: 0,
            events: null::<wayland_backend::protocol::wl_message>(),
        };
    pub static HYPRLAND_FOCUS_GRAB_V1_INTERFACE: wayland_backend::protocol::Interface =
        wayland_backend::protocol::Interface {
            name: "hyprland_focus_grab_v1",
            version: 1u32,
            requests: &[
                wayland_backend::protocol::MessageDesc {
                    name: "add_surface",
                    signature: &[wayland_backend::protocol::ArgumentType::Object(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[&WL_SURFACE_INTERFACE],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "remove_surface",
                    signature: &[wayland_backend::protocol::ArgumentType::Object(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[&WL_SURFACE_INTERFACE],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "commit",
                    signature: &[],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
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
            events: &[wayland_backend::protocol::MessageDesc {
                name: "cleared",
                signature: &[],
                since: 1u32,
                is_destructor: false,
                child_interface: None,
                arg_interfaces: &[],
            }],
            c_ptr: Some(&hyprland_focus_grab_v1_interface),
        };
    static hyprland_focus_grab_v1_requests_add_surface_types: SyncWrapper<
        [*const wayland_backend::protocol::wl_interface; 1],
    > = SyncWrapper([&wl_surface_interface as *const wayland_backend::protocol::wl_interface]);
    static hyprland_focus_grab_v1_requests_remove_surface_types: SyncWrapper<
        [*const wayland_backend::protocol::wl_interface; 1],
    > = SyncWrapper([&wl_surface_interface as *const wayland_backend::protocol::wl_interface]);
    static hyprland_focus_grab_v1_requests: SyncWrapper<
        [wayland_backend::protocol::wl_message; 4],
    > = SyncWrapper([
        wayland_backend::protocol::wl_message {
            name: b"add_surface\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"o\0" as *const u8 as *const std::os::raw::c_char,
            types: hyprland_focus_grab_v1_requests_add_surface_types.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"remove_surface\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"o\0" as *const u8 as *const std::os::raw::c_char,
            types: hyprland_focus_grab_v1_requests_remove_surface_types
                .0
                .as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"commit\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
        wayland_backend::protocol::wl_message {
            name: b"destroy\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        },
    ]);
    static hyprland_focus_grab_v1_events: SyncWrapper<[wayland_backend::protocol::wl_message; 1]> =
        SyncWrapper([wayland_backend::protocol::wl_message {
            name: b"cleared\0" as *const u8 as *const std::os::raw::c_char,
            signature: b"\0" as *const u8 as *const std::os::raw::c_char,
            types: types_null.0.as_ptr(),
        }]);
    pub static hyprland_focus_grab_v1_interface: wayland_backend::protocol::wl_interface =
        wayland_backend::protocol::wl_interface {
            name: b"hyprland_focus_grab_v1\0" as *const u8 as *const std::os::raw::c_char,
            version: 1,
            request_count: 4,
            requests: hyprland_focus_grab_v1_requests.0.as_ptr(),
            event_count: 1,
            events: hyprland_focus_grab_v1_events.0.as_ptr(),
        };
}
use self::__interfaces::*;
pub mod hyprland_focus_grab_manager_v1 {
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
    pub const REQ_CREATE_GRAB_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_CREATE_GRAB_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_DESTROY_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_DESTROY_OPCODE: u16 = 1u16;
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Request<'a> {
        CreateGrab {},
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
                Request::CreateGrab { .. } => 0u16,
                Request::Destroy => 1u16,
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
    pub struct HyprlandFocusGrabManagerV1 {
        id: ObjectId,
        version: u32,
        data: Option<Arc<dyn ObjectData>>,
        backend: WeakBackend,
    }
    impl std::cmp::PartialEq for HyprlandFocusGrabManagerV1 {
        fn eq(&self, other: &HyprlandFocusGrabManagerV1) -> bool {
            self.id == other.id
        }
    }
    impl std::cmp::Eq for HyprlandFocusGrabManagerV1 {}
    impl PartialEq<Weak<HyprlandFocusGrabManagerV1>> for HyprlandFocusGrabManagerV1 {
        fn eq(&self, other: &Weak<HyprlandFocusGrabManagerV1>) -> bool {
            self.id == other.id()
        }
    }
    impl std::borrow::Borrow<ObjectId> for HyprlandFocusGrabManagerV1 {
        fn borrow(&self) -> &ObjectId {
            &self.id
        }
    }
    impl std::hash::Hash for HyprlandFocusGrabManagerV1 {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.id.hash(state)
        }
    }
    impl wayland_client::Proxy for HyprlandFocusGrabManagerV1 {
        type Request<'request> = Request<'request>;
        type Event = Event;
        #[inline]
        fn interface() -> &'static Interface {
            &super::HYPRLAND_FOCUS_GRAB_MANAGER_V1_INTERFACE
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
            Ok(HyprlandFocusGrabManagerV1 {
                id,
                data,
                version,
                backend,
            })
        }
        #[inline]
        fn inert(backend: WeakBackend) -> Self {
            HyprlandFocusGrabManagerV1 {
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
                Request::CreateGrab {} => {
                    let child_spec = {
                        let my_info = conn.object_info(self.id())?;
                        Some((
                            super::hyprland_focus_grab_v1::HyprlandFocusGrabV1::interface(),
                            my_info.version,
                        ))
                    };
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::NewId(ObjectId::null()));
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
                Request::Destroy {} => {
                    let child_spec = None;
                    let args = smallvec::SmallVec::new();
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
    impl HyprlandFocusGrabManagerV1 {
        #[allow(clippy::too_many_arguments)]
        pub fn create_grab<
            U: Send + Sync + 'static,
            D: Dispatch<super::hyprland_focus_grab_v1::HyprlandFocusGrabV1, U> + 'static,
        >(
            &self,
            qh: &QueueHandle<D>,
            udata: U,
        ) -> super::hyprland_focus_grab_v1::HyprlandFocusGrabV1 {
            self.send_constructor(
                Request::CreateGrab {},
                qh.make_data::<super::hyprland_focus_grab_v1::HyprlandFocusGrabV1, U>(udata),
            )
            .unwrap_or_else(|_| Proxy::inert(self.backend.clone()))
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
pub mod hyprland_focus_grab_v1 {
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
    pub const REQ_ADD_SURFACE_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_ADD_SURFACE_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_REMOVE_SURFACE_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_REMOVE_SURFACE_OPCODE: u16 = 1u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_COMMIT_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_COMMIT_OPCODE: u16 = 2u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_DESTROY_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_DESTROY_OPCODE: u16 = 3u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_CLEARED_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_CLEARED_OPCODE: u16 = 0u16;
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Request<'a> {
        AddSurface {
            surface: super::wl_surface::WlSurface,
        },
        RemoveSurface {
            surface: super::wl_surface::WlSurface,
        },
        Commit,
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
                Request::AddSurface { .. } => 0u16,
                Request::RemoveSurface { .. } => 1u16,
                Request::Commit => 2u16,
                Request::Destroy => 3u16,
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Event {
        Cleared,
    }
    impl Event {
        pub fn opcode(&self) -> u16 {
            match *self {
                Event::Cleared => 0u16,
            }
        }
    }
    #[derive(Debug, Clone)]
    pub struct HyprlandFocusGrabV1 {
        id: ObjectId,
        version: u32,
        data: Option<Arc<dyn ObjectData>>,
        backend: WeakBackend,
    }
    impl std::cmp::PartialEq for HyprlandFocusGrabV1 {
        fn eq(&self, other: &HyprlandFocusGrabV1) -> bool {
            self.id == other.id
        }
    }
    impl std::cmp::Eq for HyprlandFocusGrabV1 {}
    impl PartialEq<Weak<HyprlandFocusGrabV1>> for HyprlandFocusGrabV1 {
        fn eq(&self, other: &Weak<HyprlandFocusGrabV1>) -> bool {
            self.id == other.id()
        }
    }
    impl std::borrow::Borrow<ObjectId> for HyprlandFocusGrabV1 {
        fn borrow(&self) -> &ObjectId {
            &self.id
        }
    }
    impl std::hash::Hash for HyprlandFocusGrabV1 {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.id.hash(state)
        }
    }
    impl wayland_client::Proxy for HyprlandFocusGrabV1 {
        type Request<'request> = Request<'request>;
        type Event = Event;
        #[inline]
        fn interface() -> &'static Interface {
            &super::HYPRLAND_FOCUS_GRAB_V1_INTERFACE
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
            Ok(HyprlandFocusGrabV1 {
                id,
                data,
                version,
                backend,
            })
        }
        #[inline]
        fn inert(backend: WeakBackend) -> Self {
            HyprlandFocusGrabV1 {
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
                    if let () = () {
                        Ok((me, Event::Cleared {}))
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
                Request::AddSurface { surface } => {
                    let child_spec = None;
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::Object(Proxy::id(&surface)));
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
                Request::RemoveSurface { surface } => {
                    let child_spec = None;
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::Object(Proxy::id(&surface)));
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
                Request::Commit {} => {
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
                Request::Destroy {} => {
                    let child_spec = None;
                    let args = smallvec::SmallVec::new();
                    Ok((
                        Message {
                            sender_id: self.id.clone(),
                            opcode: 3u16,
                            args,
                        },
                        child_spec,
                    ))
                }
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    impl HyprlandFocusGrabV1 {
        #[allow(clippy::too_many_arguments)]
        pub fn add_surface(&self, surface: &super::wl_surface::WlSurface) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(
                self,
                Request::AddSurface {
                    surface: surface.clone(),
                },
                None,
            );
        }
        #[allow(clippy::too_many_arguments)]
        pub fn remove_surface(&self, surface: &super::wl_surface::WlSurface) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(
                self,
                Request::RemoveSurface {
                    surface: surface.clone(),
                },
                None,
            );
        }
        #[allow(clippy::too_many_arguments)]
        pub fn commit(&self) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::Commit {}, None);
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
