use std::path::{Path, PathBuf};
use std::process::Command;

/// Compiles Windows `.ico` and `1.0.0` `VERSIONINFO` resources via Windows SDK `rc.exe`
/// and passes the resulting `.res` file to the MSVC/GNU binary linker.
pub fn embed_windows_resources(bin_name: &str, file_description: &str) {
    println!("cargo:rerun-if-changed=../winres_helper.rs");
    println!("cargo:rerun-if-changed=../../assets/wallper.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("..").join("..").join("assets").join("wallper.ico");
    if !ico_path.is_file() {
        println!("cargo:warning=Missing icon asset: {}", ico_path.display());
        return;
    }
    let ico_canonical = std::fs::canonicalize(&ico_path).unwrap_or(ico_path);
    // Strip Windows UNC prefix (`\\?\`) because `rc.exe` rejects `\\?\` paths in `.rc` files.
    let ico_str = ico_canonical.to_string_lossy();
    let ico_clean = ico_str.strip_prefix(r"\\?\").unwrap_or(&ico_str);
    let ico_rc = ico_clean.replace('\\', "\\\\");

    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.0".to_string());
    let parts: Vec<u16> = version
        .split(['.', '-', '+'])
        .filter_map(|p| p.parse::<u16>().ok())
        .collect();
    let v0 = parts.first().copied().unwrap_or(1);
    let v1 = parts.get(1).copied().unwrap_or(0);
    let v2 = parts.get(2).copied().unwrap_or(0);
    let v3 = parts.get(3).copied().unwrap_or(0);

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let rc_file = out_dir.join(format!("{bin_name}.rc"));
    let res_file = out_dir.join(format!("{bin_name}.res"));

    let rc_content = format!(
        "1 ICON \"{ico_rc}\"\n\
         1 VERSIONINFO\n\
         FILEVERSION {v0},{v1},{v2},{v3}\n\
         PRODUCTVERSION {v0},{v1},{v2},{v3}\n\
         FILEFLAGSMASK 0x3fL\n\
         FILEFLAGS 0x0L\n\
         FILEOS 0x40004L\n\
         FILETYPE 0x1L\n\
         FILESUBTYPE 0x0L\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"040904B0\"\n\
             BEGIN\n\
               VALUE \"CompanyName\", \"Arthur-101\\0\"\n\
               VALUE \"FileDescription\", \"{file_description}\\0\"\n\
               VALUE \"FileVersion\", \"{v0}.{v1}.{v2}.{v3}\\0\"\n\
               VALUE \"InternalName\", \"{bin_name}\\0\"\n\
               VALUE \"OriginalFilename\", \"{bin_name}.exe\\0\"\n\
               VALUE \"ProductName\", \"Wallper\\0\"\n\
               VALUE \"ProductVersion\", \"{version}\\0\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x0409, 1200\n\
           END\n\
         END\n"
    );

    std::fs::write(&rc_file, rc_content).expect("write generated .rc resource file");

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=Windows SDK rc.exe not found; skipping .exe icon/version embedding");
        return;
    };

    let status = Command::new(&rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .expect("invoke Windows SDK rc.exe");
    if !status.success() {
        panic!("rc.exe failed with exit code {:?}", status.code());
    }

    println!("cargo:rustc-link-arg-bin={bin_name}={}", res_file.display());
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(status) = Command::new("rc.exe").arg("/?").output() {
        if !status.stdout.is_empty() || !status.stderr.is_empty() {
            return Some(PathBuf::from("rc.exe"));
        }
    }

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(kits_bin)
        .ok()?
        .filter_map(|entry| entry.ok().map(|e| e.path().join("x64").join("rc.exe")))
        .filter(|path| path.is_file())
        .collect();
    candidates.sort();
    candidates.pop()
}
