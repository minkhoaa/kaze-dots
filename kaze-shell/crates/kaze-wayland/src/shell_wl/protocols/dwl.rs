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
    static types_null: SyncWrapper<[*const wayland_backend::protocol::wl_interface; 6]> =
        SyncWrapper([null::<wayland_backend::protocol::wl_interface>(); 6]);
    pub static ZDWL_IPC_MANAGER_V2_INTERFACE: wayland_backend::protocol::Interface =
        wayland_backend::protocol::Interface {
            name: "zdwl_ipc_manager_v2",
            version: 2u32,
            requests: &[
                wayland_backend::protocol::MessageDesc {
                    name: "release",
                    signature: &[],
                    since: 1u32,
                    is_destructor: true,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "get_output",
                    signature: &[
                        wayland_backend::protocol::ArgumentType::NewId,
                        wayland_backend::protocol::ArgumentType::Object(
                            wayland_backend::protocol::AllowNull::No,
                        ),
                    ],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: Some(&ZDWL_IPC_OUTPUT_V2_INTERFACE),
                    arg_interfaces: &[&WL_OUTPUT_INTERFACE],
                },
            ],
            events: &[
                wayland_backend::protocol::MessageDesc {
                    name: "tags",
                    signature: &[wayland_backend::protocol::ArgumentType::Uint],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "layout",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
            ],
            c_ptr: Some(&zdwl_ipc_manager_v2_interface),
        };
    static zdwl_ipc_manager_v2_requests_get_output_types: SyncWrapper<
        [*const wayland_backend::protocol::wl_interface; 2],
    > = SyncWrapper([
        &zdwl_ipc_output_v2_interface as *const wayland_backend::protocol::wl_interface,
        &wl_output_interface as *const wayland_backend::protocol::wl_interface,
    ]);
    static zdwl_ipc_manager_v2_requests: SyncWrapper<[wayland_backend::protocol::wl_message; 2]> =
        SyncWrapper([
            wayland_backend::protocol::wl_message {
                name: b"release\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"get_output\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"no\0" as *const u8 as *const std::os::raw::c_char,
                types: zdwl_ipc_manager_v2_requests_get_output_types.0.as_ptr(),
            },
        ]);
    static zdwl_ipc_manager_v2_events: SyncWrapper<[wayland_backend::protocol::wl_message; 2]> =
        SyncWrapper([
            wayland_backend::protocol::wl_message {
                name: b"tags\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"u\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"layout\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"s\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
        ]);
    pub static zdwl_ipc_manager_v2_interface: wayland_backend::protocol::wl_interface =
        wayland_backend::protocol::wl_interface {
            name: b"zdwl_ipc_manager_v2\0" as *const u8 as *const std::os::raw::c_char,
            version: 2,
            request_count: 2,
            requests: zdwl_ipc_manager_v2_requests.0.as_ptr(),
            event_count: 2,
            events: zdwl_ipc_manager_v2_events.0.as_ptr(),
        };
    pub static ZDWL_IPC_OUTPUT_V2_INTERFACE: wayland_backend::protocol::Interface =
        wayland_backend::protocol::Interface {
            name: "zdwl_ipc_output_v2",
            version: 2u32,
            requests: &[
                wayland_backend::protocol::MessageDesc {
                    name: "release",
                    signature: &[],
                    since: 1u32,
                    is_destructor: true,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "set_tags",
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
                    name: "set_client_tags",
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
                    name: "set_layout",
                    signature: &[wayland_backend::protocol::ArgumentType::Uint],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "quit",
                    signature: &[],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "dispatch",
                    signature: &[
                        wayland_backend::protocol::ArgumentType::Str(
                            wayland_backend::protocol::AllowNull::No,
                        ),
                        wayland_backend::protocol::ArgumentType::Str(
                            wayland_backend::protocol::AllowNull::No,
                        ),
                        wayland_backend::protocol::ArgumentType::Str(
                            wayland_backend::protocol::AllowNull::No,
                        ),
                        wayland_backend::protocol::ArgumentType::Str(
                            wayland_backend::protocol::AllowNull::No,
                        ),
                        wayland_backend::protocol::ArgumentType::Str(
                            wayland_backend::protocol::AllowNull::No,
                        ),
                        wayland_backend::protocol::ArgumentType::Str(
                            wayland_backend::protocol::AllowNull::No,
                        ),
                    ],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
            ],
            events: &[
                wayland_backend::protocol::MessageDesc {
                    name: "toggle_visibility",
                    signature: &[],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "active",
                    signature: &[wayland_backend::protocol::ArgumentType::Uint],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "tag",
                    signature: &[
                        wayland_backend::protocol::ArgumentType::Uint,
                        wayland_backend::protocol::ArgumentType::Uint,
                        wayland_backend::protocol::ArgumentType::Uint,
                        wayland_backend::protocol::ArgumentType::Uint,
                    ],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "layout",
                    signature: &[wayland_backend::protocol::ArgumentType::Uint],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "title",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "appid",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "layout_symbol",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "frame",
                    signature: &[],
                    since: 1u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "fullscreen",
                    signature: &[wayland_backend::protocol::ArgumentType::Uint],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "floating",
                    signature: &[wayland_backend::protocol::ArgumentType::Uint],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "x",
                    signature: &[wayland_backend::protocol::ArgumentType::Int],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "y",
                    signature: &[wayland_backend::protocol::ArgumentType::Int],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "width",
                    signature: &[wayland_backend::protocol::ArgumentType::Int],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "height",
                    signature: &[wayland_backend::protocol::ArgumentType::Int],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "last_layer",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "kb_layout",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "keymode",
                    signature: &[wayland_backend::protocol::ArgumentType::Str(
                        wayland_backend::protocol::AllowNull::No,
                    )],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
                wayland_backend::protocol::MessageDesc {
                    name: "scalefactor",
                    signature: &[wayland_backend::protocol::ArgumentType::Uint],
                    since: 2u32,
                    is_destructor: false,
                    child_interface: None,
                    arg_interfaces: &[],
                },
            ],
            c_ptr: Some(&zdwl_ipc_output_v2_interface),
        };
    static zdwl_ipc_output_v2_requests: SyncWrapper<[wayland_backend::protocol::wl_message; 6]> =
        SyncWrapper([
            wayland_backend::protocol::wl_message {
                name: b"release\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"set_tags\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"uu\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"set_client_tags\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"uu\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"set_layout\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"u\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"quit\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"dispatch\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2ssssss\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
        ]);
    static zdwl_ipc_output_v2_events: SyncWrapper<[wayland_backend::protocol::wl_message; 18]> =
        SyncWrapper([
            wayland_backend::protocol::wl_message {
                name: b"toggle_visibility\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"active\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"u\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"tag\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"uuuu\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"layout\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"u\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"title\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"s\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"appid\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"s\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"layout_symbol\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"s\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"frame\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"fullscreen\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2u\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"floating\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2u\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"x\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2i\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"y\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2i\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"width\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2i\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"height\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2i\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"last_layer\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2s\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"kb_layout\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2s\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"keymode\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2s\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
            wayland_backend::protocol::wl_message {
                name: b"scalefactor\0" as *const u8 as *const std::os::raw::c_char,
                signature: b"2u\0" as *const u8 as *const std::os::raw::c_char,
                types: types_null.0.as_ptr(),
            },
        ]);
    pub static zdwl_ipc_output_v2_interface: wayland_backend::protocol::wl_interface =
        wayland_backend::protocol::wl_interface {
            name: b"zdwl_ipc_output_v2\0" as *const u8 as *const std::os::raw::c_char,
            version: 2,
            request_count: 6,
            requests: zdwl_ipc_output_v2_requests.0.as_ptr(),
            event_count: 18,
            events: zdwl_ipc_output_v2_events.0.as_ptr(),
        };
}
use self::__interfaces::*;
pub mod zdwl_ipc_manager_v2 {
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
    pub const REQ_RELEASE_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_RELEASE_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_GET_OUTPUT_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_GET_OUTPUT_OPCODE: u16 = 1u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_TAGS_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_TAGS_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_LAYOUT_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_LAYOUT_OPCODE: u16 = 1u16;
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Request<'a> {
        Release,
        GetOutput {
            output: super::wl_output::WlOutput,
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
                Request::Release => 0u16,
                Request::GetOutput { .. } => 1u16,
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Event {
        Tags { amount: u32 },
        Layout { name: String },
    }
    impl Event {
        pub fn opcode(&self) -> u16 {
            match *self {
                Event::Tags { .. } => 0u16,
                Event::Layout { .. } => 1u16,
            }
        }
    }
    #[derive(Debug, Clone)]
    pub struct ZdwlIpcManagerV2 {
        id: ObjectId,
        version: u32,
        data: Option<Arc<dyn ObjectData>>,
        backend: WeakBackend,
    }
    impl std::cmp::PartialEq for ZdwlIpcManagerV2 {
        fn eq(&self, other: &ZdwlIpcManagerV2) -> bool {
            self.id == other.id
        }
    }
    impl std::cmp::Eq for ZdwlIpcManagerV2 {}
    impl PartialEq<Weak<ZdwlIpcManagerV2>> for ZdwlIpcManagerV2 {
        fn eq(&self, other: &Weak<ZdwlIpcManagerV2>) -> bool {
            self.id == other.id()
        }
    }
    impl std::borrow::Borrow<ObjectId> for ZdwlIpcManagerV2 {
        fn borrow(&self) -> &ObjectId {
            &self.id
        }
    }
    impl std::hash::Hash for ZdwlIpcManagerV2 {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.id.hash(state)
        }
    }
    impl wayland_client::Proxy for ZdwlIpcManagerV2 {
        type Request<'request> = Request<'request>;
        type Event = Event;
        #[inline]
        fn interface() -> &'static Interface {
            &super::ZDWL_IPC_MANAGER_V2_INTERFACE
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
            Ok(ZdwlIpcManagerV2 {
                id,
                data,
                version,
                backend,
            })
        }
        #[inline]
        fn inert(backend: WeakBackend) -> Self {
            ZdwlIpcManagerV2 {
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
                    if let (Some(Argument::Uint(amount))) = (arg_iter.next()) {
                        Ok((me, Event::Tags { amount }))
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
                            Event::Layout {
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
                Request::Release {} => {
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
                Request::GetOutput { output } => {
                    let child_spec = {
                        let my_info = conn.object_info(self.id())?;
                        Some((
                            super::zdwl_ipc_output_v2::ZdwlIpcOutputV2::interface(),
                            my_info.version,
                        ))
                    };
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::NewId(ObjectId::null()));
                        vec.push(Argument::Object(Proxy::id(&output)));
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
    impl ZdwlIpcManagerV2 {
        #[allow(clippy::too_many_arguments)]
        pub fn release(&self) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::Release {}, None);
        }
        #[allow(clippy::too_many_arguments)]
        pub fn get_output<
            U: Send + Sync + 'static,
            D: Dispatch<super::zdwl_ipc_output_v2::ZdwlIpcOutputV2, U> + 'static,
        >(
            &self,
            output: &super::wl_output::WlOutput,
            qh: &QueueHandle<D>,
            udata: U,
        ) -> super::zdwl_ipc_output_v2::ZdwlIpcOutputV2 {
            self.send_constructor(
                Request::GetOutput {
                    output: output.clone(),
                },
                qh.make_data::<super::zdwl_ipc_output_v2::ZdwlIpcOutputV2, U>(udata),
            )
            .unwrap_or_else(|_| Proxy::inert(self.backend.clone()))
        }
    }
}
pub mod zdwl_ipc_output_v2 {
    use std::os::unix::io::OwnedFd;
    use std::sync::Arc;
    use wayland_client::{
        backend::{
            protocol::{same_interface, Argument, Interface, Message, WEnum},
            smallvec, Backend, InvalidId, ObjectData, ObjectId, WeakBackend,
        },
        Connection, Dispatch, DispatchError, Proxy, QueueHandle, QueueProxyData, Weak,
    };
    #[repr(u32)]
    #[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[non_exhaustive]
    pub enum TagState {
        None = 0,
        Active = 1,
        Urgent = 2,
    }
    impl std::convert::TryFrom<u32> for TagState {
        type Error = ();
        fn try_from(val: u32) -> Result<TagState, ()> {
            match val {
                0 => Ok(TagState::None),
                1 => Ok(TagState::Active),
                2 => Ok(TagState::Urgent),
                _ => Err(()),
            }
        }
    }
    impl std::convert::From<TagState> for u32 {
        fn from(val: TagState) -> u32 {
            val as u32
        }
    }
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_RELEASE_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_RELEASE_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_SET_TAGS_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_SET_TAGS_OPCODE: u16 = 1u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_SET_CLIENT_TAGS_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_SET_CLIENT_TAGS_OPCODE: u16 = 2u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_SET_LAYOUT_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_SET_LAYOUT_OPCODE: u16 = 3u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_QUIT_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_QUIT_OPCODE: u16 = 4u16;
    #[doc = r" The minimal object version supporting this request"]
    pub const REQ_DISPATCH_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this request"]
    pub const REQ_DISPATCH_OPCODE: u16 = 5u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_TOGGLE_VISIBILITY_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_TOGGLE_VISIBILITY_OPCODE: u16 = 0u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_ACTIVE_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_ACTIVE_OPCODE: u16 = 1u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_TAG_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_TAG_OPCODE: u16 = 2u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_LAYOUT_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_LAYOUT_OPCODE: u16 = 3u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_TITLE_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_TITLE_OPCODE: u16 = 4u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_APPID_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_APPID_OPCODE: u16 = 5u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_LAYOUT_SYMBOL_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_LAYOUT_SYMBOL_OPCODE: u16 = 6u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_FRAME_SINCE: u32 = 1u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_FRAME_OPCODE: u16 = 7u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_FULLSCREEN_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_FULLSCREEN_OPCODE: u16 = 8u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_FLOATING_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_FLOATING_OPCODE: u16 = 9u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_X_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_X_OPCODE: u16 = 10u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_Y_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_Y_OPCODE: u16 = 11u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_WIDTH_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_WIDTH_OPCODE: u16 = 12u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_HEIGHT_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_HEIGHT_OPCODE: u16 = 13u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_LAST_LAYER_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_LAST_LAYER_OPCODE: u16 = 14u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_KB_LAYOUT_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_KB_LAYOUT_OPCODE: u16 = 15u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_KEYMODE_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_KEYMODE_OPCODE: u16 = 16u16;
    #[doc = r" The minimal object version supporting this event"]
    pub const EVT_SCALEFACTOR_SINCE: u32 = 2u32;
    #[doc = r" The wire opcode for this event"]
    pub const EVT_SCALEFACTOR_OPCODE: u16 = 17u16;
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Request<'a> {
        Release,
        SetTags {
            tagmask: u32,
            toggle_tagset: u32,
        },
        SetClientTags {
            and_tags: u32,
            xor_tags: u32,
        },
        SetLayout {
            index: u32,
        },
        Quit,
        Dispatch {
            dispatch: String,
            arg1: String,
            arg2: String,
            arg3: String,
            arg4: String,
            arg5: String,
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
                Request::Release => 0u16,
                Request::SetTags { .. } => 1u16,
                Request::SetClientTags { .. } => 2u16,
                Request::SetLayout { .. } => 3u16,
                Request::Quit => 4u16,
                Request::Dispatch { .. } => 5u16,
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    #[derive(Debug)]
    #[non_exhaustive]
    pub enum Event {
        ToggleVisibility,
        Active {
            active: u32,
        },
        Tag {
            tag: u32,
            state: WEnum<TagState>,
            clients: u32,
            focused: u32,
        },
        Layout {
            layout: u32,
        },
        Title {
            title: String,
        },
        Appid {
            appid: String,
        },
        LayoutSymbol {
            layout: String,
        },
        Frame,
        Fullscreen {
            is_fullscreen: u32,
        },
        Floating {
            is_floating: u32,
        },
        X {
            x: i32,
        },
        Y {
            y: i32,
        },
        Width {
            width: i32,
        },
        Height {
            height: i32,
        },
        LastLayer {
            last_layer: String,
        },
        KbLayout {
            kb_layout: String,
        },
        Keymode {
            keymode: String,
        },
        Scalefactor {
            scalefactor: u32,
        },
    }
    impl Event {
        pub fn opcode(&self) -> u16 {
            match *self {
                Event::ToggleVisibility => 0u16,
                Event::Active { .. } => 1u16,
                Event::Tag { .. } => 2u16,
                Event::Layout { .. } => 3u16,
                Event::Title { .. } => 4u16,
                Event::Appid { .. } => 5u16,
                Event::LayoutSymbol { .. } => 6u16,
                Event::Frame => 7u16,
                Event::Fullscreen { .. } => 8u16,
                Event::Floating { .. } => 9u16,
                Event::X { .. } => 10u16,
                Event::Y { .. } => 11u16,
                Event::Width { .. } => 12u16,
                Event::Height { .. } => 13u16,
                Event::LastLayer { .. } => 14u16,
                Event::KbLayout { .. } => 15u16,
                Event::Keymode { .. } => 16u16,
                Event::Scalefactor { .. } => 17u16,
            }
        }
    }
    #[derive(Debug, Clone)]
    pub struct ZdwlIpcOutputV2 {
        id: ObjectId,
        version: u32,
        data: Option<Arc<dyn ObjectData>>,
        backend: WeakBackend,
    }
    impl std::cmp::PartialEq for ZdwlIpcOutputV2 {
        fn eq(&self, other: &ZdwlIpcOutputV2) -> bool {
            self.id == other.id
        }
    }
    impl std::cmp::Eq for ZdwlIpcOutputV2 {}
    impl PartialEq<Weak<ZdwlIpcOutputV2>> for ZdwlIpcOutputV2 {
        fn eq(&self, other: &Weak<ZdwlIpcOutputV2>) -> bool {
            self.id == other.id()
        }
    }
    impl std::borrow::Borrow<ObjectId> for ZdwlIpcOutputV2 {
        fn borrow(&self) -> &ObjectId {
            &self.id
        }
    }
    impl std::hash::Hash for ZdwlIpcOutputV2 {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.id.hash(state)
        }
    }
    impl wayland_client::Proxy for ZdwlIpcOutputV2 {
        type Request<'request> = Request<'request>;
        type Event = Event;
        #[inline]
        fn interface() -> &'static Interface {
            &super::ZDWL_IPC_OUTPUT_V2_INTERFACE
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
            Ok(ZdwlIpcOutputV2 {
                id,
                data,
                version,
                backend,
            })
        }
        #[inline]
        fn inert(backend: WeakBackend) -> Self {
            ZdwlIpcOutputV2 {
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
                        Ok((me, Event::ToggleVisibility {}))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                1u16 => {
                    if let (Some(Argument::Uint(active))) = (arg_iter.next()) {
                        Ok((me, Event::Active { active }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                2u16 => {
                    if let (
                        Some(Argument::Uint(tag)),
                        Some(Argument::Uint(state)),
                        Some(Argument::Uint(clients)),
                        Some(Argument::Uint(focused)),
                    ) = (
                        arg_iter.next(),
                        arg_iter.next(),
                        arg_iter.next(),
                        arg_iter.next(),
                    ) {
                        Ok((
                            me,
                            Event::Tag {
                                tag,
                                state: From::from(state as u32),
                                clients,
                                focused,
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
                3u16 => {
                    if let (Some(Argument::Uint(layout))) = (arg_iter.next()) {
                        Ok((me, Event::Layout { layout }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                4u16 => {
                    if let (Some(Argument::Str(title))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::Title {
                                title: String::from_utf8_lossy(
                                    title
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
                5u16 => {
                    if let (Some(Argument::Str(appid))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::Appid {
                                appid: String::from_utf8_lossy(
                                    appid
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
                6u16 => {
                    if let (Some(Argument::Str(layout))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::LayoutSymbol {
                                layout: String::from_utf8_lossy(
                                    layout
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
                7u16 => {
                    if let () = () {
                        Ok((me, Event::Frame {}))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                8u16 => {
                    if let (Some(Argument::Uint(is_fullscreen))) = (arg_iter.next()) {
                        Ok((me, Event::Fullscreen { is_fullscreen }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                9u16 => {
                    if let (Some(Argument::Uint(is_floating))) = (arg_iter.next()) {
                        Ok((me, Event::Floating { is_floating }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                10u16 => {
                    if let (Some(Argument::Int(x))) = (arg_iter.next()) {
                        Ok((me, Event::X { x }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                11u16 => {
                    if let (Some(Argument::Int(y))) = (arg_iter.next()) {
                        Ok((me, Event::Y { y }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                12u16 => {
                    if let (Some(Argument::Int(width))) = (arg_iter.next()) {
                        Ok((me, Event::Width { width }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                13u16 => {
                    if let (Some(Argument::Int(height))) = (arg_iter.next()) {
                        Ok((me, Event::Height { height }))
                    } else {
                        Err(DispatchError::BadMessage {
                            sender_id: msg.sender_id,
                            interface: Self::interface().name,
                            opcode: msg.opcode,
                        })
                    }
                }
                14u16 => {
                    if let (Some(Argument::Str(last_layer))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::LastLayer {
                                last_layer: String::from_utf8_lossy(
                                    last_layer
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
                15u16 => {
                    if let (Some(Argument::Str(kb_layout))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::KbLayout {
                                kb_layout: String::from_utf8_lossy(
                                    kb_layout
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
                16u16 => {
                    if let (Some(Argument::Str(keymode))) = (arg_iter.next()) {
                        Ok((
                            me,
                            Event::Keymode {
                                keymode: String::from_utf8_lossy(
                                    keymode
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
                17u16 => {
                    if let (Some(Argument::Uint(scalefactor))) = (arg_iter.next()) {
                        Ok((me, Event::Scalefactor { scalefactor }))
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
                Request::Release {} => {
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
                Request::SetTags {
                    tagmask,
                    toggle_tagset,
                } => {
                    let child_spec = None;
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::Uint(tagmask));
                        vec.push(Argument::Uint(toggle_tagset));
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
                Request::SetClientTags { and_tags, xor_tags } => {
                    let child_spec = None;
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::Uint(and_tags));
                        vec.push(Argument::Uint(xor_tags));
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
                Request::SetLayout { index } => {
                    let child_spec = None;
                    let args = {
                        let mut vec = smallvec::SmallVec::new();
                        vec.push(Argument::Uint(index));
                        vec
                    };
                    Ok((
                        Message {
                            sender_id: self.id.clone(),
                            opcode: 3u16,
                            args,
                        },
                        child_spec,
                    ))
                }
                Request::Quit {} => {
                    let child_spec = None;
                    let args = smallvec::SmallVec::new();
                    Ok((
                        Message {
                            sender_id: self.id.clone(),
                            opcode: 4u16,
                            args,
                        },
                        child_spec,
                    ))
                }
                Request::Dispatch {
                    dispatch,
                    arg1,
                    arg2,
                    arg3,
                    arg4,
                    arg5,
                } => {
                    let child_spec = None;
                    let args = smallvec::SmallVec::from_vec(vec![
                        Argument::Str(Some(Box::new(
                            std::ffi::CString::new(dispatch).expect("valid Wayland wire argument"),
                        ))),
                        Argument::Str(Some(Box::new(
                            std::ffi::CString::new(arg1).expect("valid Wayland wire argument"),
                        ))),
                        Argument::Str(Some(Box::new(
                            std::ffi::CString::new(arg2).expect("valid Wayland wire argument"),
                        ))),
                        Argument::Str(Some(Box::new(
                            std::ffi::CString::new(arg3).expect("valid Wayland wire argument"),
                        ))),
                        Argument::Str(Some(Box::new(
                            std::ffi::CString::new(arg4).expect("valid Wayland wire argument"),
                        ))),
                        Argument::Str(Some(Box::new(
                            std::ffi::CString::new(arg5).expect("valid Wayland wire argument"),
                        ))),
                    ]);
                    Ok((
                        Message {
                            sender_id: self.id.clone(),
                            opcode: 5u16,
                            args,
                        },
                        child_spec,
                    ))
                }
                Request::__phantom_lifetime { never, .. } => match never {},
            }
        }
    }
    impl ZdwlIpcOutputV2 {
        #[allow(clippy::too_many_arguments)]
        pub fn release(&self) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::Release {}, None);
        }
        #[allow(clippy::too_many_arguments)]
        pub fn set_tags(&self, tagmask: u32, toggle_tagset: u32) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(
                self,
                Request::SetTags {
                    tagmask,
                    toggle_tagset,
                },
                None,
            );
        }
        #[allow(clippy::too_many_arguments)]
        pub fn set_client_tags(&self, and_tags: u32, xor_tags: u32) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::SetClientTags { and_tags, xor_tags }, None);
        }
        #[allow(clippy::too_many_arguments)]
        pub fn set_layout(&self, index: u32) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::SetLayout { index }, None);
        }
        #[allow(clippy::too_many_arguments)]
        pub fn quit(&self) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(self, Request::Quit {}, None);
        }
        #[allow(clippy::too_many_arguments)]
        pub fn dispatch(
            &self,
            dispatch: String,
            arg1: String,
            arg2: String,
            arg3: String,
            arg4: String,
            arg5: String,
        ) {
            let backend = match self.backend.upgrade() {
                Some(b) => b,
                None => return,
            };
            let conn = Connection::from_backend(backend);
            let _ = conn.send_request(
                self,
                Request::Dispatch {
                    dispatch,
                    arg1,
                    arg2,
                    arg3,
                    arg4,
                    arg5,
                },
                None,
            );
        }
    }
}
