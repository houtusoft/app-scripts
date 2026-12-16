use std::{fs, path::Path, process::Command};
fn cli(root: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_app_scripts"));
    c.current_dir(root);
    c
}
#[test]
fn root_resolution_matrix() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let sub = root.join("目录 a");
    fs::create_dir(&sub).unwrap();
    let config = "schema_version=1\n[scripts]\nhello=['test']";
    fs::write(root.join("app_scripts.toml"), config).unwrap();
    for args in [
        vec!["list"],
        vec!["--app-scripts", "../app_scripts.toml", "list"],
        vec!["--project-root", "..", "list"],
        vec![
            "--app-scripts",
            "../app_scripts.toml",
            "--project-root",
            ".",
            "list",
        ],
    ] {
        let o = cli(&sub).args(args).output().unwrap();
        assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).contains("hello"));
    }
    for bad in [
        "schema_version=2",
        "schema_version=1\n[scripts]\nicon=['ls']",
        "schema_version=1\n[scripts]\nempty=[]",
        "schema_version=1\n[release]\nconfig_path='ignored'",
    ] {
        fs::write(sub.join("app_scripts.toml"), bad).unwrap();
        assert!(!cli(&sub).arg("check").output().unwrap().status.success());
    }
}
#[cfg(unix)]
#[test]
fn single_script_owns_the_foreground_process() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("app_scripts.toml"),
        r#"schema_version=1
[scripts]
console=['sh','-c','echo $$']
"#,
    )
    .unwrap();
    let child = cli(root.path())
        .args(["run", "console"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        pid.to_string()
    );
}

#[cfg(unix)]
#[test]
fn argv_round_trip() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    fs::write(
        root.join("app_scripts.toml"),
        r#"schema_version=1
[scripts]
"dev:ios"=['sh','-c','printf "<%s>" "$@"; exit 37','mock']
[ scripts.stop ]
cmds=[{cmd='false'},{cmd='touch',args=['unexpected']}]
"#,
    )
    .unwrap();
    let o = cli(root)
        .args(["run", "dev:ios", "--", "--help", "", "a b", "中文", "--"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(37));
    assert_eq!(
        String::from_utf8(o.stdout).unwrap(),
        "<--help><><a b><中文><-->"
    );
    assert!(!cli(root).args(["run", "stop"]).status().unwrap().success());
    assert!(!root.join("unexpected").exists());
}
#[test]
fn release_options() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let help = cli(root)
        .args(["run", "release", "--help"])
        .output()
        .unwrap();
    let h = String::from_utf8_lossy(&help.stdout);
    for name in [
        "--commit",
        "--push",
        "--dry-run",
        "--major",
        "--minor",
        "--patch",
    ] {
        assert!(h.contains(name));
    }
    for args in [
        ["--push", "--commit"],
        ["--dry-run", "--commit"],
        ["--dry-run", "--push"],
        ["--minor", "--major"],
    ] {
        assert_eq!(
            cli(root)
                .args(["run", "release"])
                .args(args)
                .output()
                .unwrap()
                .status
                .code(),
            Some(2)
        );
    }
}
#[test]
fn icon_output() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    image::RgbImage::new(8, 8).save(root.join("a.png")).unwrap();
    for (out, ok) in [
        ("icon.png", true),
        ("a.png", false),
        ("bad.txt", false),
        ("out.ico", true),
        ("out.icns", true),
    ] {
        fs::write(root.join("app_scripts.toml"),format!("schema_version=1\n[icon.common]\nicon='a.png'\n[[icon.outputs]]\nname='sample'\ntype='custom'\noutput_path='{out}'")).unwrap();
        let o = cli(root).args(["run", "icon"]).output().unwrap();
        assert_eq!(o.status.success(), ok, "{:?}", o);
        if ok {
            assert!(root.join(out).is_file());
        }
    }
}
#[cfg(unix)]
#[test]
fn interactive_and_stop_group() {
    use std::{io::Write, process::Stdio, time::Instant};
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    fs::write(root.join("app_scripts.toml"),r#"schema_version=1
[scripts.serve]
cmds=[{cmd='sleep',args=['30'],always_run=true},{cmd='sh',args=['-c','read line; echo "$line"; exit 23'],always_run=true,always_run_receive_input=true}]
[scripts.partial]
cmds=[{cmd='sleep',args=['30'],always_run=true},{cmd='missing-executable-for-test',always_run=true}]
"#).unwrap();
    let now = Instant::now();
    let mut child = cli(root)
        .args(["run", "serve"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"chosen\n").unwrap();
    let result = child.wait_with_output().unwrap();
    assert_eq!(result.status.code(), Some(23));
    assert_eq!(result.stdout, b"chosen\n");
    assert!(
        !cli(root)
            .args(["run", "partial"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(now.elapsed().as_secs() < 15);
}
#[cfg(unix)]
#[test]
fn icon_masks_and_links() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let source = root.join("a.png");
    image::RgbImage::new(8, 8).save(&source).unwrap();
    let before = fs::read(&source).unwrap();
    image::RgbImage::new(7, 7)
        .save(root.join("mask.png"))
        .unwrap();
    std::os::unix::fs::symlink(&source, root.join("link.png")).unwrap();
    for (dest, mask) in [("link.png", false), ("mask.png", false), ("out.png", true)] {
        fs::write(root.join("app_scripts.toml"),format!("schema_version=1\n[icon.common]\nicon='a.png'\nmask_path='mask.png'\n[[icon.outputs]]\nname='sample'\ntype='custom'\noutput_path='{dest}'\ntransform={{default_mask={mask}}}")).unwrap();
        assert!(
            !cli(root)
                .args(["run", "icon"])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    assert_eq!(fs::read(&source).unwrap(), before);
    assert!(!root.join("out.png").exists());
}
#[cfg(unix)]
#[test]
fn tauri_protects_sources_and_uses_mac_icns() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let tool = root.join("cargo");
    fs::write(
        &tool,
        r#"#!/bin/sh
printf '%s' "$3" > "$5/icon.icns"
printf output > "$5/icon.png"
"#,
    )
    .unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    fs::create_dir(root.join("icons")).unwrap();
    let source = root.join("icons/icon.png");
    for conflict in [true, false] {
        let input = if conflict {
            "icons/icon.png"
        } else {
            "source.png"
        };
        image::RgbImage::new(8, 8).save(root.join(input)).unwrap();
        let before = fs::read(root.join(input)).unwrap();
        fs::write(root.join("app_scripts.toml"),format!("schema_version=1\n[icon.common]\nicon='{input}'\n[[icon.outputs]]\nname='test'\ntype='tauri'\ntargets=['mac','linux','win']\nproject_path='.'\noutput_path='out'\n")).unwrap();
        let result = cli(root)
            .env("PATH", root)
            .args(["run", "icon"])
            .output()
            .unwrap();
        assert_eq!(result.status.success(), !conflict, "{result:?}");
        assert_eq!(fs::read(root.join(input)).unwrap(), before);
        if !conflict {
            assert!(
                fs::read_to_string(root.join("icons/icon.icns"))
                    .unwrap()
                    .ends_with("icon_mac.png")
            );
            assert_eq!(fs::read(&source).unwrap(), b"output");
        }
    }
}
