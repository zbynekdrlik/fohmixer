//! What Windows reads in the exe itself: its icon, its name and version (by
//! them Windows lists the icons it hides), and the manifest, which says that
//! the tray knows of scaled displays: Windows would draw its menu small and
//! blow it up otherwise. On Windows only: the glue is, and the library's
//! decisions need no build step.
//!
//! `#[cfg(windows)]` here is the build HOST, while the
//! `[target.'cfg(windows)'.build-dependencies]` table follows the target:
//! both agree for the native builds CI makes (Linux on Linux, Windows on
//! Windows); a cross build from Linux to Windows has none of the three.

fn main() {
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("icons/icon.ico")
        .set_manifest_file("fohmixer-tray.manifest")
        .compile_for("fohmixer-tray")
        .expect("the exe's icon, name, version and manifest");
}
