fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // ONNX Runtime's CoreML objects call ___isPlatformVersionAtLeast, which
        // comes from clang's runtime and is dropped by std under LTO.
        println!("cargo:rustc-link-arg=-fapple-link-rtlib");
    }
    #[cfg(target_os = "windows")]
    {
        use std::path::PathBuf;

        let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
        let manifest =
            PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
        let version = std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
        let numbers: Vec<u16> = version
            .split('.')
            .take(4)
            .map(|part| part.parse().unwrap_or(0))
            .collect();
        let file_version = format!(
            "{},{},{},{}",
            numbers.first().copied().unwrap_or(0),
            numbers.get(1).copied().unwrap_or(0),
            numbers.get(2).copied().unwrap_or(0),
            numbers.get(3).copied().unwrap_or(0)
        );
        let icon = manifest.join("assets").join("AppIcon.ico");
        std::fs::copy(&icon, out.join("AppIcon.ico")).expect("copy Windows icon");
        let script = format!(
            r#"1 ICON "AppIcon.ico"
1 VERSIONINFO
FILEVERSION {file_version}
PRODUCTVERSION {file_version}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "Marmanvii"
            VALUE "FileDescription", "Tenca"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "tenca"
            VALUE "OriginalFilename", "tenca.exe"
            VALUE "ProductName", "Tenca"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
        );
        let rc = out.join("tenca.rc");
        std::fs::write(&rc, script).expect("write Windows resource script");
        embed_resource::compile(&rc, embed_resource::NONE)
            .manifest_optional()
            .expect("embed Windows resources");
        println!("cargo:rerun-if-changed=assets/AppIcon.ico");
    }
}
