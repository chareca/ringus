use std::path::Path;

fn main() {
    // Cargo then shows "ignored" for the test of markitdown, if scripts/markitdown/build.sh did not run.
    println!("cargo::rustc-check-cfg=cfg(markitdown)");
    for program in [
        "../.tools/resources/markitdown/markitdown",
        "../.tools/resources/markitdown/markitdown.exe",
    ] {
        println!("cargo::rerun-if-changed={program}");
        if Path::new(program).exists() {
            println!("cargo::rustc-cfg=markitdown");
            println!("cargo::rustc-env=TEST_MARKITDOWN={program}");
            break;
        }
    }

    // Each command needs a permission in capabilities/.
    let commands = tauri_build::AppManifest::new().commands(&[
        "list_tools",
        "inspect",
        "run",
        "cancel",
        "page_count",
        "preview",
        "open_main",
        "set_busy",
        "take_handoff",
        "next_tools",
        "list_rings",
        "save_ring",
        "delete_ring",
    ]);
    // Windows: a debug build of MuPDF uses the dynamic C++ runtime, and the linker does not accept the two of them.
    // The release has the static one, so that the user installs nothing.
    let release = std::env::var("PROFILE").is_ok_and(|profile| profile == "release");
    let windows = tauri_build::WindowsAttributes::new().static_vc_runtime(release);
    let attributes = tauri_build::Attributes::new()
        .app_manifest(commands)
        .windows_attributes(windows);
    tauri_build::try_build(attributes).unwrap();
}
