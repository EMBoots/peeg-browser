//! Embeds the Peeg icon and version info into both executables.
//! Needs a resource compiler: rc.exe (Windows SDK, MSVC builds, used by the release workflow)
//! or windres (MinGW). Without one the build still works, just without an icon.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/peeg.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return; // elsewhere, name and icon come from the menu entry (Linux) or the app (macOS)
    }

    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let ico = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets").join("peeg.ico");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let mut nums: Vec<u32> = version.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    nums.resize(4, 0);
    let commas = nums.iter().map(u32::to_string).collect::<Vec<_>>().join(",");

    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {commas}
PRODUCTVERSION {commas}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "EMBoots"
      VALUE "FileDescription", "Peeg Browser"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "Peeg Browser"
      VALUE "ProductVersion", "{version}"
      VALUE "LegalCopyright", "Runs on Mozilla Firefox. Firefox is a trademark of the Mozilla Foundation."
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        ico = ico.display().to_string().replace('\\', "\\\\"),
    );
    let rc_file = out.join("peeg.rc");
    fs::write(&rc_file, rc).unwrap();

    let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if msvc {
        if let Some(rc_exe) = find_rc() {
            let res = out.join("peeg.res");
            let ok = Command::new(&rc_exe).arg("/nologo").arg("/fo").arg(&res).arg(&rc_file).status().map(|s| s.success()).unwrap_or(false);
            if ok {
                println!("cargo:rustc-link-arg-bins={}", res.display());
                return;
            }
        }
    } else if let Ok(true) = Command::new("windres").arg("--version").output().map(|o| o.status.success()) {
        let obj = out.join("peeg-res.o");
        let ok = Command::new("windres").arg("-O").arg("coff").arg("-i").arg(&rc_file).arg("-o").arg(&obj).status().map(|s| s.success()).unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg-bins={}", obj.display());
            return;
        }
    }
    println!("cargo:warning=no resource compiler found: executables will have no icon");
}

/// rc.exe from $RC or the newest Windows 10/11 SDK.
fn find_rc() -> Option<PathBuf> {
    if let Ok(rc) = env::var("RC") {
        return Some(PathBuf::from(rc));
    }
    let base = Path::new(&env::var("ProgramFiles(x86)").ok()?).join("Windows Kits").join("10").join("bin");
    let mut versions: Vec<PathBuf> = fs::read_dir(&base).ok()?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    versions.sort();
    versions.into_iter().rev().map(|v| v.join("x64").join("rc.exe")).find(|p| p.is_file())
}
