#[allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    dead_code,
    clippy::all
)]
pub mod wv2_embedded_loader {
    use std::ffi::c_void;
    use std::fs;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;

    #[cfg(target_arch = "x86_64")]
    static EMBEDDED_DLL: &[u8] = include_bytes!("../x64/WebView2Loader.dll");
    #[cfg(target_arch = "x86")]
    static EMBEDDED_DLL: &[u8] = include_bytes!("../x86/WebView2Loader.dll");
    #[cfg(target_arch = "aarch64")]
    static EMBEDDED_DLL: &[u8] = include_bytes!("../arm64/WebView2Loader.dll");

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(lpLibFileName: *const u16) -> *mut c_void;
        fn GetProcAddress(hModule: *mut c_void, lpProcName: *const u8) -> *const c_void;
    }

    static MODULE_HANDLE: OnceLock<usize> = OnceLock::new();

    fn ensure_module() -> *mut c_void {
        let addr = *MODULE_HANDLE.get_or_init(|| {
            let mut dir = std::env::temp_dir();
            dir.push("spotify-liquid-lyrics-wv2");
            let _ = fs::create_dir_all(&dir);

            let dll_path = dir.join("WebView2Loader_0_39_1_x64.dll");
            let needs_write = match fs::metadata(&dll_path) {
                Ok(meta) => meta.len() != EMBEDDED_DLL.len() as u64,
                Err(_) => true,
            };

            if needs_write {
                let tmp_path = dir.join(format!("WebView2Loader_tmp_{}.dll", std::process::id()));
                if fs::write(&tmp_path, EMBEDDED_DLL).is_ok() {
                    if fs::rename(&tmp_path, &dll_path).is_err() {
                        let _ = fs::write(&dll_path, EMBEDDED_DLL);
                        let _ = fs::remove_file(&tmp_path);
                    }
                } else {
                    let _ = fs::write(&dll_path, EMBEDDED_DLL);
                }
            }

            let wide: Vec<u16> = dll_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

            let hmod = unsafe { LoadLibraryW(wide.as_ptr()) };
            assert!(
                !hmod.is_null(),
                "Failed to load embedded WebView2Loader.dll from {:?}",
                dll_path
            );
            hmod as usize
        });
        addr as *mut c_void
    }

    pub unsafe fn resolve(nul_terminated_name: &[u8]) -> *const c_void {
        let hmod = ensure_module();
        let proc_ptr = GetProcAddress(hmod, nul_terminated_name.as_ptr());
        assert!(
            !proc_ptr.is_null(),
            "Failed to resolve WebView2Loader symbol"
        );
        proc_ptr
    }
}

#[allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    dead_code,
    clippy::all
)]
pub mod Microsoft {
    pub mod Web {
        pub mod WebView2 {
            pub mod Win32 {
                mod windows_core {
                    macro_rules! link_webview2 {
                        ($library:literal $abi:literal fn $name:ident($($arg:ident : $argty:ty),* $(,)?) -> $ret:ty) => (
                            unsafe fn $name($($arg: $argty),*) -> $ret {
                                type FnPtr = unsafe extern $abi fn($($argty),*) -> $ret;
                                let raw = crate::wv2_embedded_loader::resolve(
                                    concat!(stringify!($name), "\0").as_bytes()
                                );
                                let func: FnPtr = core::mem::transmute(raw);
                                func($($arg),*)
                            }
                        )
                    }

                    pub(crate) use ::windows_core::*;
                    pub(crate) use link_webview2 as link;
                }

                include!("bindings.rs");
            }
        }
    }
}

pub mod declared_interfaces;
