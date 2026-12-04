use std::path::Path;

fn main() {
    // Cargo then shows "ignored" for the test of markitdown, if scripts/markitdown/build.sh did not run.
    println!("cargo::rustc-check-cfg=cfg(markitdown)");
    for program in [
        "../.tools/resources/markitdown/markitdown",
        "../.tools/resources/markitdown/markitdown.exe",
        "../.tools/markitdown-app/bin/markitdown",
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
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(commands)).unwrap();
}
