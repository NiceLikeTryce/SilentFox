fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/EXPORT:RTSSHooksCompatibility,DATA");
        let directory = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
        let manifest = directory.join("app.manifest");
        let icon = if manifest.is_file() {
            directory.join("../silentfox.ico")
        } else {
            directory.join("silentfox.ico")
        };
        println!("cargo:rerun-if-changed={}", icon.display());
        let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let script = output.join("silentfox.rc");
        let resource = output.join("silentfox.res");
        std::fs::write(
            &script,
            format!(
                "1 ICON \"{}\"\n",
                icon.display().to_string().replace('\\', "\\\\")
            ),
        )
        .unwrap();
        let status = std::process::Command::new("rc.exe")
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
