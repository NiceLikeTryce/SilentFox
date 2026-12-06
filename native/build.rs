fn compress_quickjs_wasm() {
    use flate2::{write::DeflateEncoder, Compression};
    use std::io::Write;
    let manifest_dir = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let wasm = manifest_dir.join("vendor/quickjs/qjs-wasi.wasm");
    if !wasm.is_file() {
        return;
    }
    println!("cargo:rerun-if-changed={}", wasm.display());
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let compressed = out_dir.join("qjs-wasi.wasm.deflate");
    let raw = std::fs::read(&wasm).expect("read qjs-wasi.wasm");
    let mut encoder = DeflateEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::best());
    encoder.write_all(&raw).expect("compress qjs-wasi.wasm");
    let encoded = encoder.finish().expect("finish qjs-wasi.wasm compression");
    std::fs::write(&compressed, encoded).expect("write compressed qjs-wasi.wasm");
}

fn main() {
    compress_quickjs_wasm();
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
