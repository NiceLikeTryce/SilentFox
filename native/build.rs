use std::{fs, path::PathBuf, process::Command};

fn find_rc() -> PathBuf {
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = fs::read_dir(&kits) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("x64").join("rc.exe"))
            .filter(|p| p.is_file())
            .collect();
        versions.sort();
        if let Some(newest) = versions.pop() {
            return newest;
        }
    }
    PathBuf::from("rc.exe")
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/EXPORT:RTSSHooksCompatibility,DATA");
        let directory = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
        let manifest = directory.join("app.manifest");
        let icon = if manifest.is_file() {
            directory.join("../silentfox.ico")
        } else {
            directory.join("silentfox.ico")
        };
        println!("cargo:rerun-if-changed={}", icon.display());
        let output = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let script = output.join("silentfox.rc");
        let resource = output.join("silentfox.res");
        fs::write(
            &script,
            format!(
                "1 ICON \"{}\"\n",
                icon.display().to_string().replace('\\', "\\\\")
            ),
        )
        .unwrap();
        let rc_exe = find_rc();
        let status = Command::new(&rc_exe)
            .arg("/nologo")
            .arg("/fo")
            .arg(&resource)
            .arg(script)
            .status()
            .expect("run the Windows SDK resource compiler");
        assert!(status.success(), "compile the SilentFox icon resource");
        println!("cargo:rustc-link-arg-bins={}", resource.display());
        if !manifest.is_file() {
            return;
        }
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
        println!("cargo:rustc-link-arg-bins=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
    }
}
