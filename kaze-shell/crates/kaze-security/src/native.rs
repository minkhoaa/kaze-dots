use std::ffi::{c_void, CStr};
use std::ptr::NonNull;

pub(crate) struct Library(NonNull<c_void>);

unsafe impl Send for Library {}
unsafe impl Sync for Library {}

impl Library {
    pub(crate) fn open(name: &CStr) -> Option<Self> {
        NonNull::new(unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) })
            .map(Self)
    }

    pub(crate) fn symbol(&self, name: &CStr) -> Option<NonNull<c_void>> {
        NonNull::new(unsafe { libc::dlsym(self.0.as_ptr(), name.as_ptr()) })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe { libc::dlclose(self.0.as_ptr()) };
    }
}

macro_rules! native_api {
    ($name:ident { $($symbol:ident: $ty:ty),+ $(,)? }) => {
        struct $name {
            $($symbol: $ty,)+
            _library: $crate::native::Library,
        }

        impl $name {
            fn load(library: $crate::native::Library) -> Option<Self> {
                Some(Self {
                    $($symbol: {
                        let name = std::ffi::CStr::from_bytes_with_nul(
                            concat!(stringify!($symbol), "\0").as_bytes(),
                        ).ok()?;
                        let symbol = library.symbol(name)?;
                        unsafe { std::mem::transmute::<*mut std::ffi::c_void, $ty>(symbol.as_ptr()) }
                    },)+
                    _library: library,
                })
            }
        }
    };
}

pub(crate) use native_api;
