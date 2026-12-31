//! Thin native binary entrypoint for BloodCode (Rune) Desktop.
//!
//! All shared application logic lives in [`bloodcode_desktop`] (`src/lib.rs`) so both the native
//! desktop binary and `apps/web` (`wasm32`) compile the same library target without manifest
//! duplication.

/// Counts each thread's allocations for the frame diagnostics and the benchmarks, over the OS
/// system heap:
/// - Windows: `SegmentHeap` via `<heapType>SegmentHeap</heapType>` in
///   `apps/desktop/assets/windows/app.manifest` (#2685). Both `apps/desktop/build.rs` (standalone
///   `bloodcode-desktop.exe`) and `apps/desktop-thin/build.rs` (packaged `bloodcode-desktop.exe`
///   hosting `opencode-desktop.dll`) embed that manifest, so every Windows desktop entrypoint gets
///   `SegmentHeap` (`sig=0xddeeddee`) and decommits individual 4 KiB pages.
/// - macOS: `libmalloc` / `xzone_malloc`, unifying Rust with AppKit/CoreText/Metal on one heap
///   with 16 KiB `MADV_FREE_REUSABLE` scavenging instead of pinning whole 64 KiB / 512 KiB / 4 MiB
///   mimalloc slices. Multi-library `code_layers` bundles mirror this in `apps/desktop/layers/base.rs`.
///
/// Escape hatch: re-add `mimalloc` for the target in `apps/desktop/Cargo.toml` (and
/// `apps/desktop-library/Cargo.toml` on Windows, or `apps/desktop/layers/{base.rs,layers.txt}` and
/// `apps/desktop/scripts/layers.py` on macOS) and swap `std::alloc::System` back to
/// `mimalloc::MiMalloc`.
#[cfg(all(any(target_os = "windows", target_os = "macos"), not(code_layers)))]
#[global_allocator]
static ALLOC: procwatch::alloc::Counting<bloodcode_desktop::OomGuard<std::alloc::System>> =
    procwatch::alloc::Counting::new(bloodcode_desktop::OomGuard(std::alloc::System));

/// Counts each thread's allocations for the frame diagnostics and the benchmarks, over mimalloc
/// on Linux (Windows uses `SegmentHeap` and macOS uses `libmalloc` / `xzone_malloc`).
#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "windows", target_os = "macos")),
    not(code_layers),
))]
#[global_allocator]
static ALLOC: procwatch::alloc::Counting<bloodcode_desktop::OomGuard<mimalloc::MiMalloc>> =
    procwatch::alloc::Counting::new(bloodcode_desktop::OomGuard(mimalloc::MiMalloc));

// A macOS build with its code as several libraries (`apps/desktop/layers/layers.txt`): naming them
// makes the exe link them, and the allocator above is the lowest library's (`layers/base.rs`).
#[cfg(code_layers)]
include!("../layers/gen/all.rs");

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    #[cfg(windows)]
    if option_env!("OPENCODE_RUST_SERVER").is_some() {
        use std::{env, path::PathBuf};
        let root = env::var_os("BLOODCODE_PROFILE").or_else(|| env::var_os("OPENCODE_NATIVE_PROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA")).join("BloodCode"));
        assert!(root.is_absolute(), "Native profile must be absolute");
        // SAFETY: single-threaded Windows entry point before Rune or the service trampoline starts.
        unsafe {
            env::set_var("OPENCODE_NATIVE_PROFILE", &root);
            env::set_var("RUNE_DIRS_ROOT", root.join("rune"));
            for dir in ["state", "config", "data", "cache"] {
                env::set_var(format!("XDG_{}_HOME", dir.to_uppercase()), root.join(dir));
            }
            env::set_var("OPENCODE_DISABLE_AUTOUPDATE", "1");
            env::set_var("OPENCODE_DISABLE_TELEMETRY", "1");
        }
        // Start the private service while Rune initializes the renderer. If this fails, the
        // existing discovery path can still start the server after the window is ready.
        let mut args = env::args_os().skip(1);
        let local = args.len() == 0 || args.next().is_some_and(|a| a == "--live");
        if local && !root.join("state/opencode/service.json").exists()
            && let Ok(exe) = env::current_exe()
        {
            use std::os::windows::process::CommandExt;
            use std::process::{Command, Stdio};
            // Windows image verification may block CreateProcess. Keep it off the window thread.
            let _ = std::thread::Builder::new().name("native-service-launch".into()).spawn(move || {
                let _ = Command::new(exe.with_file_name("bloodcode-server.exe"))
                    .args(["serve", "--service"])
                    .creation_flags(0x0800_0000)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            });
        }
    }
    #[cfg(code_layers)]
    opencode_layer_base::on_alloc_failure(bloodcode_desktop::alloc_failed);
    bloodcode_desktop::run_native();
}

#[cfg(target_arch = "wasm32")]
fn main() {}
