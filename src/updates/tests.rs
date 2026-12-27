use super::apply::*;
use super::check::*;
use super::download::*;
use super::windows::*;
use super::*;

#[test]
fn auto_checks_are_daily() {
    assert!(auto_check_due(None, 1_000));
    assert!(!auto_check_due(
        Some(1_000),
        1_000 + AUTO_CHECK_INTERVAL - 1
    ));
    assert!(auto_check_due(Some(1_000), 1_000 + AUTO_CHECK_INTERVAL));
    assert!(auto_check_due(Some(1_000), 1_000 + AUTO_CHECK_INTERVAL * 2));
}

#[test]
fn newer_versions_win() {
    assert!(is_newer("0.1.8", "0.1.9"));
    assert!(is_newer("0.1.9", "0.2.0"));
    assert!(is_newer("0.9.9", "1.0.0"));
    assert!(is_newer("1.0.0", "1.0.1-beta.1"));
    assert!(is_newer("1.2", "1.2.1"));
}

#[test]
fn nothing_to_do_when_equal_or_older() {
    assert!(!is_newer("0.1.9", "0.1.9"));
    assert!(!is_newer("0.2.0", "0.1.9"));
    assert!(!is_newer("1.0.0", "1.0.0-rc1"));
    assert!(!is_newer("0.1.8", "not-a-version"));
}

#[test]
fn the_tag_prefix_is_ignored() {
    assert_eq!(parse("v0.1.9"), Some((0, 1, 9)));
    assert_eq!(parse("1.2"), Some((1, 2, 0)));
    assert_eq!(parse("junk"), None);
}

#[test]
fn release_picks_the_macos_asset() {
    let json: serde_json::Value = serde_json::from_str(
        r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/Marmanvii/tenca/releases/tag/v0.2.0",
            "assets": [
                {"name": "sha256sums.txt", "browser_download_url": "https://example.test/sums"},
                {"name": "Tenca-macos-arm64.zip", "browser_download_url": "https://example.test/app"}
            ]
        }"#,
    )
    .unwrap();
    let release = release_from(&json, MACOS_ASSET).unwrap().unwrap();
    assert_eq!(release.version, "0.2.0");
    assert_eq!(release.asset, "https://example.test/app");
    assert_eq!(release.asset_name, "Tenca-macos-arm64.zip");
    assert_eq!(release.sums, "https://example.test/sums");
}

#[test]
fn release_picks_the_requested_linux_asset() {
    let json: serde_json::Value = serde_json::from_str(
        r#"{
            "tag_name": "v0.6.4",
            "html_url": "https://github.com/Marmanvii/tenca/releases/tag/v0.6.4",
            "assets": [
                {"name": "sha256sums.txt", "browser_download_url": "https://example.test/sums"},
                {"name": "Tenca-linux-x86_64.tar.gz", "browser_download_url": "https://example.test/tar"},
                {"name": "Tenca-linux-x86_64.AppImage", "browser_download_url": "https://example.test/appimage"}
            ]
        }"#,
    )
    .unwrap();
    let tarball = release_from(&json, "Tenca-linux-x86_64.tar.gz")
        .unwrap()
        .unwrap();
    assert_eq!(tarball.version, "0.6.4");
    assert_eq!(tarball.asset, "https://example.test/tar");
    assert_eq!(tarball.asset_name, "Tenca-linux-x86_64.tar.gz");

    let appimage = release_from(&json, "Tenca-linux-x86_64.AppImage")
        .unwrap()
        .unwrap();
    assert_eq!(appimage.asset, "https://example.test/appimage");
    assert_eq!(appimage.asset_name, "Tenca-linux-x86_64.AppImage");
}

#[test]
fn release_picks_the_windows_asset() {
    let json: serde_json::Value = serde_json::from_str(
        r#"{
            "tag_name": "v0.8.0",
            "html_url": "https://github.com/Marmanvii/tenca/releases/tag/v0.8.0",
            "assets": [
                {"name": "sha256sums.txt", "browser_download_url": "https://example.test/sums"},
                {"name": "Tenca-windows-x86_64.zip", "browser_download_url": "https://example.test/win"}
            ]
        }"#,
    )
    .unwrap();
    let release = release_from(&json, WINDOWS_ZIP_ASSET).unwrap().unwrap();
    assert_eq!(release.version, "0.8.0");
    assert_eq!(release.asset, "https://example.test/win");
    assert_eq!(release.asset_name, "Tenca-windows-x86_64.zip");
    assert_eq!(release.sums, "https://example.test/sums");
}

#[test]
fn windows_update_script_quotes_paths_and_waits() {
    let script = windows_update_script(
        Path::new(r"C:\tmp\payload"),
        Path::new(r"C:\Users\A B\Tenca's app"),
        Path::new(r"C:\Users\A B\Tenca's app\tenca.exe"),
        Path::new(r"C:\tmp\work"),
        4242,
        true,
        Path::new(r"C:\log\update.log"),
    );
    assert!(script.contains("$target = 'C:\\Users\\A B\\Tenca''s app'"));
    assert!(script.contains("$waitPid = 4242"));
    assert!(script.contains("$relaunch = $true"));
    assert!(script.contains("Get-Process -Id $waitPid"));
    assert!(script.contains("Copy-Item -LiteralPath $item.FullName -Destination $target -Force"));
    assert!(script.contains("Start-Process -FilePath $exe -WorkingDirectory $target"));
}

#[test]
fn certutil_output_is_parsed() {
    let spaced = "SHA256 hash of file C:\\tmp\\update.zip:\r\n\
        9f 86 d0 81 88 4c 7d 65 9a 2f ea a0 c5 5a d0 15 a3 bf 4f 1b 2b 0b 82 2c d1 5d 6c 15 b0 f0 0a 08\r\n\
        CertUtil: -hashfile command completed successfully.\r\n";
    let expected = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    assert_eq!(certutil_sha256(spaced).as_deref(), Some(expected));
    assert_eq!(
        certutil_sha256(&format!("SHA256 hash of file x:\r\n{expected}\r\n")).as_deref(),
        Some(expected)
    );
    assert_eq!(certutil_sha256("no hash here"), None);
}

#[test]
fn asset_names_cannot_escape_the_update_directory() {
    assert!(checked_asset_name("Tenca-linux-x86_64.tar.gz").is_ok());
    assert!(checked_asset_name("../tenca").is_err());
    assert!(checked_asset_name("/tmp/tenca").is_err());
    assert!(checked_asset_name("").is_err());
}

#[test]
fn checksum_matches_the_named_asset() {
    let sums = "ABC  Tenca-linux-x86_64.tar.gz\nDEF  Tenca-linux-x86_64.AppImage\n";
    assert_eq!(
        expected_checksum(sums, "Tenca-linux-x86_64.tar.gz").unwrap(),
        "abc"
    );
    assert!(expected_checksum(sums, "missing").is_err());
}

#[test]
#[cfg(target_os = "linux")]
fn the_linux_tarball_swap_replaces_the_binary() {
    let root = std::env::temp_dir().join(format!("tenca-linux-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let payload = root.join("payload/Tenca-linux-x86_64");
    std::fs::create_dir_all(&payload).unwrap();
    std::fs::write(payload.join("tenca"), b"new").unwrap();
    let archive = root.join("update.tar.gz");
    assert!(
        Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(root.join("payload"))
            .arg("Tenca-linux-x86_64")
            .status()
            .map(|status| status.success())
            .unwrap_or(false),
        "tar should build the test archive"
    );

    let target = root.join("target/tenca");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, b"old").unwrap();

    apply_binary_archive_to(&archive, &target, false).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));

    assert_eq!(std::fs::read(&target).expect("binary was replaced"), b"new");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[cfg(target_os = "linux")]
fn the_appimage_swap_replaces_the_file() {
    let root = std::env::temp_dir().join(format!("tenca-appimage-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let source = root.join("new.AppImage");
    std::fs::write(&source, b"new appimage").unwrap();
    let target = root.join("Tenca.AppImage");
    std::fs::write(&target, b"old appimage").unwrap();

    stage_and_replace(&source, &target, false).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));

    assert_eq!(
        std::fs::read(&target).expect("AppImage was replaced"),
        b"new appimage"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[cfg(target_os = "windows")]
fn the_windows_zip_swap_replaces_binaries() {
    let root = std::env::temp_dir().join(format!("tenca-win-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let package = root.join("package/Tenca");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("tenca.exe"), b"new tenca").unwrap();
    std::fs::write(package.join("uv.exe"), b"new uv").unwrap();
    let archive = root.join(WINDOWS_ZIP_ASSET);
    let status = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "Compress-Archive -LiteralPath $env:TENCA_ZIP_SRC -DestinationPath $env:TENCA_ZIP_DST -Force",
        ])
        .env("TENCA_ZIP_SRC", &package)
        .env("TENCA_ZIP_DST", &archive)
        .status()
        .expect("PowerShell should create the test zip");
    assert!(status.success());

    let target = root.join("Tenca's app");
    std::fs::create_dir_all(&target).unwrap();
    let exe = target.join("tenca.exe");
    std::fs::write(&exe, b"old tenca").unwrap();
    std::fs::write(target.join("uv.exe"), b"old uv").unwrap();
    std::fs::write(target.join("keep.txt"), b"user file").unwrap();

    let mut holding = Command::new("cmd")
        .args(["/C", "ping", "-n", "10", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("a helper process");
    let wait_pid = holding.id();

    apply_windows_archive_to(&archive, &target, &exe, wait_pid, false)
        .expect("the update helper should start");
    std::thread::sleep(std::time::Duration::from_millis(250));
    assert_eq!(
        std::fs::read(&exe).unwrap(),
        b"old tenca",
        "the update should wait for the running process to exit"
    );
    let _ = holding.wait();
    for _ in 0..200 {
        if std::fs::read(&exe).ok().as_deref() == Some(b"new tenca".as_slice()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(std::fs::read(&exe).unwrap(), b"new tenca");
    assert_eq!(std::fs::read(target.join("uv.exe")).unwrap(), b"new uv");
    assert_eq!(
        std::fs::read(target.join("keep.txt")).unwrap(),
        b"user file"
    );
    std::thread::sleep(std::time::Duration::from_millis(500));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[cfg(target_os = "windows")]
#[ignore = "talks to GitHub"]
fn the_published_windows_zip_downloads_and_matches_its_checksum() {
    let json = latest_json().expect("release json");
    let release = release_from(&json, WINDOWS_ZIP_ASSET)
        .expect("parse")
        .expect("a release");
    let archive = download(&release).expect("download");
    let head = std::fs::read(&archive).expect("read");
    assert!(head.starts_with(b"PK"));
    let _ = std::fs::remove_dir_all(archive.parent().unwrap());
}

#[test]
#[cfg(target_os = "macos")]
fn the_swap_replaces_the_bundle_in_place() {
    let root = std::env::temp_dir().join(format!("tenca-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let staged = root.join("new/Tenca.app");
    std::fs::create_dir_all(&staged).unwrap();
    std::fs::write(staged.join("marker"), b"new").unwrap();
    let archive = root.join("update.zip");
    assert!(
        Command::new("ditto")
            .args(["-c", "-k", "--keepParent"])
            .arg(&staged)
            .arg(&archive)
            .status()
            .map(|status| status.success())
            .unwrap_or(false),
        "ditto should build the test archive"
    );

    let target = root.join("target/Tenca.app");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("marker"), b"old").unwrap();

    apply_to(&archive, &target, false).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));

    let marker = std::fs::read(target.join("marker")).expect("bundle was replaced");
    assert_eq!(marker, b"new");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "talks to GitHub"]
fn the_published_archive_downloads_and_matches_its_checksum() {
    let json = latest_json().expect("release json");
    let release = release_from(&json, MACOS_ASSET)
        .expect("parse")
        .expect("a release");
    let archive = download(&release).expect("download");
    let head = std::fs::read(&archive).expect("read");
    assert!(head.starts_with(b"PK"));
    let _ = std::fs::remove_dir_all(archive.parent().unwrap());
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "talks to GitHub"]
fn the_published_linux_tarball_downloads_and_matches_its_checksum() {
    let json = latest_json().expect("release json");
    let release = release_from(&json, LINUX_TARBALL_ASSET)
        .expect("parse")
        .expect("a release");
    let archive = download(&release).expect("download");
    let head = std::fs::read(&archive).expect("read");
    assert!(head.starts_with(&[0x1f, 0x8b]));
    let _ = std::fs::remove_dir_all(archive.parent().unwrap());
}
