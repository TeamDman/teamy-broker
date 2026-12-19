use sha2::Digest;
use sha2::Sha256;
use std::env;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;
use std::process::Command as ProcessCommand;

/// SHA-256 of the generic placeholder `resources/main.ico` shipped in `teamy-rust-cli`.
const TEMPLATE_PLACEHOLDER_ICO_SHA256: &str =
    "44b47c236323efe91d323861e28aa18d18124f311c3d043fb025a1f8078d7f63";

#[test]
fn windows_resources_remain_wired_into_the_build() {
    let manifest = include_str!("../resources/app.manifest");
    assert!(manifest.contains("name=\"teamy-broker\""));
    assert!(manifest.contains("PerMonitorV2,PerMonitor"));
    assert!(manifest.contains(">true/pm</dpiAware>"));
    assert!(manifest.contains("Microsoft.Windows.Common-Controls"));
    let resource = include_str!("../resources/app.rc");
    assert!(resource.contains("1 RT_MANIFEST \"app.manifest\""));
    assert!(resource.contains("main_icon ICON \"main.ico\""));
    let build = include_str!("../build.rs");
    assert!(build.contains("rerun-if-changed="));
    assert!(build.contains("\"resources\""));
    assert!(build.contains("\"resources/main.ico\""));
    assert!(build.contains(".manifest_required()"));
    assert!(build.contains("embed_resource::compile_for_everything("));

    let ico_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/main.ico");
    let ico_bytes = fs::read(&ico_path).unwrap();
    let digest = Sha256::digest(ico_bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    assert_ne!(
        hex, TEMPLATE_PLACEHOLDER_ICO_SHA256,
        "resources/main.ico must not revert to the teamy-rust-cli template placeholder"
    );
}

#[cfg(windows)]
#[test]
fn built_executable_has_native_dpi_manifest() {
    let executable = PathBuf::from(env!("CARGO_BIN_EXE_teamy-broker"));
    for executable in [executable, env::current_exe().unwrap()] {
        let output = ProcessCommand::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/resources/check-windows-manifest.ps1"
            ))
            .arg("-Executable")
            .arg(executable)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "manifest check failed: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(windows)]
#[test]
fn built_executable_embeds_application_icon() {
    use std::ffi::c_void;
    use std::mem;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::Graphics::Gdi::BITMAP;
    use windows_sys::Win32::Graphics::Gdi::DeleteObject;
    use windows_sys::Win32::Graphics::Gdi::GetObjectW;
    use windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_AS_DATAFILE;
    use windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_AS_IMAGE_RESOURCE;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryExW;
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetIconInfo;
    use windows_sys::Win32::UI::WindowsAndMessaging::ICONINFO;
    use windows_sys::Win32::UI::WindowsAndMessaging::IMAGE_ICON;
    use windows_sys::Win32::UI::WindowsAndMessaging::LR_DEFAULTCOLOR;
    use windows_sys::Win32::UI::WindowsAndMessaging::LoadImageW;

    let icon_name: Vec<u16> = "main_icon".encode_utf16().chain(Some(0)).collect();
    let executables = [
        PathBuf::from(env!("CARGO_BIN_EXE_teamy-broker")),
        env::current_exe().unwrap(),
    ];

    for executable in executables {
        let wide_path: Vec<u16> = executable
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        // SAFETY: loads the PE image strictly as a non-executing resource datafile.
        let module = unsafe {
            LoadLibraryExW(
                wide_path.as_ptr(),
                ptr::null_mut(),
                LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE,
            )
        };
        assert!(
            !module.is_null(),
            "failed to open executable resources for {}",
            executable.display()
        );

        for size in [16_i32, 32, 256] {
            // SAFETY: loads an owned `HICON` copy (`!LR_SHARED`) from the open resource module.
            let hicon = unsafe {
                LoadImageW(
                    module,
                    icon_name.as_ptr(),
                    IMAGE_ICON,
                    size,
                    size,
                    LR_DEFAULTCOLOR,
                )
            };
            assert!(
                !hicon.is_null(),
                "missing embedded main_icon ({size}x{size}) in {}",
                executable.display()
            );

            // SAFETY: zero-initialized plain Win32 `ICONINFO` filled by `GetIconInfo`.
            let mut info: ICONINFO = unsafe { mem::zeroed() };
            // SAFETY: inspects the owned `HICON` created above.
            let ok = unsafe { GetIconInfo(hicon, &raw mut info) };
            assert_ne!(ok, 0, "GetIconInfo failed for {size}x{size}");
            assert!(
                !info.hbmColor.is_null(),
                "expected color bitmap for {size}x{size}"
            );

            // SAFETY: zero-initialized plain Win32 `BITMAP` filled by `GetObjectW`.
            let mut bmp: BITMAP = unsafe { mem::zeroed() };
            let bmp_size = i32::try_from(mem::size_of::<BITMAP>()).unwrap();
            // SAFETY: queries bitmap metadata for the owned `hbmColor` handle.
            let copied =
                unsafe { GetObjectW(info.hbmColor, bmp_size, (&raw mut bmp).cast::<c_void>()) };
            assert_ne!(copied, 0, "GetObjectW failed for {size}x{size}");
            assert_eq!((bmp.bmWidth, bmp.bmHeight), (size, size));

            if !info.hbmColor.is_null() {
                // SAFETY: frees the owned color bitmap returned by `GetIconInfo`.
                unsafe { DeleteObject(info.hbmColor) };
            }
            if !info.hbmMask.is_null() {
                // SAFETY: frees the owned mask bitmap returned by `GetIconInfo`.
                unsafe { DeleteObject(info.hbmMask) };
            }
            // SAFETY: frees the owned `HICON` returned by `LoadImageW`.
            unsafe { DestroyIcon(hicon) };
        }

        // SAFETY: releases the datafile module opened by `LoadLibraryExW`.
        unsafe { FreeLibrary(module) };
    }
}
