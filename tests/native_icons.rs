use image::{Rgba, RgbaImage};
use std::{fs, path::Path, process::Command};

const ANDROID: &str = "[[icon.outputs]]\nname='android'\ntype='android'\nproject_path='android'\noutput_path='icons/android.png'\n[icon.outputs.android]\n";
const IOS: &str = "[[icon.outputs]]\nname='ios'\ntype='ios'\nproject_path='ios'\noutput_path='icons/ios.png'\n[icon.outputs.ios]\nasset_catalog='App/Test.xcassets'\napp_icon='Brand'\n";
fn fixture() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let mut a = RgbaImage::from_pixel(108, 108, Rgba([20, 30, 40, 255]));
    for x in 32..76 {
        for y in 32..76 {
            a.put_pixel(x, y, Rgba([255; 4]));
        }
    }
    a.put_pixel(31, 54, Rgba([138, 143, 148, 255]));
    a.save(t.path().join("source.png")).unwrap();
    t
}
fn generate(root: &Path, conf: &str, success: bool) -> String {
    fs::write(
        root.join("app_scripts.toml"),
        format!("schema_version=1\n[icon.common]\nicon='source.png'\n{conf}"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_app_scripts"))
        .current_dir(root)
        .args(["run", "icon"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert_eq!(out.status.success(), success, "{err}");
    err
}
fn pixels(path: impl AsRef<Path>) -> RgbaImage {
    image::open(path).unwrap().into_rgba8()
}
#[test]
fn adaptive_extracts_layers_and_retains_edge_alpha() {
    let t = fixture();
    let p = t.path();
    let src = fs::read(p.join("source.png")).unwrap();
    generate(p, ANDROID, true);
    let r = p.join("android/app/src/main/res");
    for (density, n) in [
        ("mdpi", 108),
        ("hdpi", 162),
        ("xhdpi", 216),
        ("xxhdpi", 324),
        ("xxxhdpi", 432),
    ] {
        let dir = r.join(format!("mipmap-{density}"));
        let fg = pixels(dir.join("ic_launcher_foreground.png"));
        let mono = pixels(dir.join("ic_launcher_monochrome.png"));
        assert_eq!(fg.dimensions(), (n, n));
        assert_eq!(mono.dimensions(), (n, n));
        assert_eq!(fg[(0, 0)][3], 0);
        assert_eq!(fg[(n / 2, n / 2)], Rgba([255; 4]));
        assert!(fg.pixels().zip(mono.pixels()).all(|(a, b)| a[3] == b[3]));
        if n == 108 {
            assert!((126..=130).contains(&fg[(31, 54)][3]));
        }
        assert!(!dir.join("ic_launcher.png").exists());
    }
    for suffix in ["", "_round"] {
        let xml = fs::read_to_string(r.join(format!("mipmap-anydpi-v26/ic_launcher{suffix}.xml")))
            .unwrap();
        assert!(
            xml.contains("@color/ic_launcher_background")
                && xml.contains("@mipmap/ic_launcher_monochrome")
        );
    }
    assert!(
        fs::read_to_string(r.join("values/ic_launcher_background.xml"))
            .unwrap()
            .contains("#141E28")
    );
    assert_eq!(src, fs::read(p.join("source.png")).unwrap());
    assert_eq!(
        pixels(p.join("icons/android.png")),
        pixels(p.join("source.png"))
    );
}
#[test]
fn custom_layers_and_mode_changes_preserve_manual_files() {
    let t = fixture();
    let p = t.path();
    let r = p.join("android/app/src/main/res");
    let d = r.join("mipmap-mdpi");
    let mut fg = RgbaImage::new(108, 108);
    fg.put_pixel(54, 54, Rgba([7, 11, 23, 255]));
    fg.save(p.join("f.png")).unwrap();
    let mut mono = RgbaImage::new(108, 108);
    mono.put_pixel(48, 51, Rgba([255; 4]));
    mono.save(p.join("m.png")).unwrap();
    let mut bg = RgbaImage::from_pixel(108, 108, Rgba([40, 50, 60, 255]));
    bg.put_pixel(0, 0, Rgba([255; 4]));
    bg.save(p.join("source.png")).unwrap();
    let conf = format!(
        "{ANDROID}mode='both'\nforeground='f.png'\nbackground='source.png'\nmonochrome='m.png'"
    );
    generate(p, &conf, true);
    assert_eq!(pixels(d.join("ic_launcher_background.png")), bg);
    assert_eq!(pixels(d.join("ic_launcher_foreground.png")), fg);
    assert_eq!(
        pixels(d.join("ic_launcher_monochrome.png"))[(48, 51)][3],
        255
    );
    let manual = d.join("unrelated.png");
    fs::write(&manual, "custom").unwrap();
    generate(
        p,
        &format!("{ANDROID}foreground='f.png'\nbackground='#ff1122'\nmonochrome=false"),
        true,
    );
    assert!(!d.join("ic_launcher_monochrome.png").exists());
    assert!(!d.join("ic_launcher_background.png").exists());
    assert!(!d.join("ic_launcher.png").exists());
    assert!(
        !fs::read_to_string(r.join("mipmap-anydpi-v26/ic_launcher.xml"))
            .unwrap()
            .contains("monochrome")
    );
    generate(p, &format!("{ANDROID}mode='legacy'"), true);
    assert!(!d.join("ic_launcher_foreground.png").exists());
    assert!(!r.join("mipmap-anydpi-v26/ic_launcher.xml").exists());
    assert!(!r.join("values/ic_launcher_background.xml").exists());
    for (density, n) in [
        ("mdpi", 48),
        ("hdpi", 72),
        ("xhdpi", 96),
        ("xxhdpi", 144),
        ("xxxhdpi", 192),
    ] {
        for name in ["ic_launcher", "ic_launcher_round"] {
            assert_eq!(
                pixels(r.join(format!("mipmap-{density}/{name}.png"))).dimensions(),
                (n, n)
            );
        }
    }
    assert_eq!(fs::read_to_string(manual).unwrap(), "custom");
    assert_eq!(pixels(p.join("f.png")), fg);
}
#[test]
fn overrides_and_inset_follow_the_selected_foreground() {
    let t = fixture();
    let p = t.path();
    let mut fg = RgbaImage::new(108, 108);
    for x in 0..54 {
        for y in 0..54 {
            fg.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }
    fg.save(p.join("custom.png")).unwrap();
    generate(
        p,
        &format!("{ANDROID}foreground='custom.png'\nforeground_inset=0.25\nmonochrome=true"),
        true,
    );
    let d = p.join("android/app/src/main/res/mipmap-mdpi");
    let a = pixels(d.join("ic_launcher_foreground.png"));
    let m = pixels(d.join("ic_launcher_monochrome.png"));
    assert_eq!(a[(12, 12)][3], 0);
    assert_eq!(a[(32, 32)], Rgba([255, 0, 0, 255]));
    assert_eq!(m[(32, 32)], Rgba([255; 4]));
    assert_eq!(m[(70, 70)][3], 0);
}
#[test]
fn bad_layers_do_not_write_any_outputs() {
    let t = fixture();
    let p = t.path();
    let mut img = pixels(p.join("source.png"));
    img.put_pixel(0, 0, Rgba([255; 4]));
    img.save(p.join("source.png")).unwrap();
    for (field, why) in [
        ("", "foreground"),
        ("foreground='absent.png'", "absent.png"),
        ("mode='legacy'\nmonochrome=true", "legacy"),
        ("foreground_inset=0.5", "foreground_inset"),
        ("background='#ff'", "background"),
        ("foreground='icons/ios.png'", "冲突"),
    ] {
        let err = generate(p, &format!("{IOS}{ANDROID}{field}"), false);
        assert!(err.contains(why), "{err}");
        assert!(!p.join("icons").exists());
    }
}
#[test]
fn cleanup_refuses_modified_resources() {
    let t = fixture();
    let p = t.path();
    generate(p, ANDROID, true);
    let path = p.join("android/app/src/main/res/mipmap-mdpi/ic_launcher_foreground.png");
    fs::write(&path, "custom").unwrap();
    generate(p, &format!("{ANDROID}mode='legacy'"), false);
    assert_eq!(fs::read_to_string(path).unwrap(), "custom");
}
#[test]
fn ios_writes_rgb_preserves_catalog_and_rejects_transparency() {
    let t = fixture();
    let p = t.path();
    generate(p, IOS, true);
    let d = p.join("ios/App/Test.xcassets/Brand.appiconset");
    let dst = d.join("Brand.png");
    let img = image::open(&dst).unwrap();
    assert_eq!((img.width(), img.height()), (1024, 1024));
    assert_eq!(img.color(), image::ColorType::Rgb8);
    assert_eq!(
        fs::read(&dst).unwrap(),
        fs::read(p.join("icons/ios.png")).unwrap()
    );
    let f = d.join("Contents.json");
    let mut catalog: serde_json::Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
    assert_eq!(catalog["images"][0]["filename"], "Brand.png");
    catalog["info"]["author"] = "custom".into();
    fs::write(&f, catalog.to_string()).unwrap();
    generate(p, IOS, true);
    assert_eq!(fs::read_to_string(f).unwrap(), catalog.to_string());
    let before = fs::read(&dst).unwrap();
    RgbaImage::new(128, 128).save(p.join("source.png")).unwrap();
    assert!(generate(p, IOS, false).contains("Alpha"));
    assert_eq!(fs::read(&dst).unwrap(), before);
}

#[test]
fn ios_creates_catalog_metadata_and_preserves_existing_settings() {
    let t = fixture();
    let p = t.path();
    let meta = p.join("ios/App/Test.xcassets/Contents.json");
    generate(p, IOS, true);
    let catalog: serde_json::Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
    assert_eq!(catalog["info"]["version"], 1);
    let custom = r#"{"info":{"author":"custom","version":1}}"#;
    fs::write(&meta, custom).unwrap();
    generate(p, IOS, true);
    assert_eq!(fs::read_to_string(&meta).unwrap(), custom);
    let icons = meta
        .parent()
        .unwrap()
        .join("Brand.appiconset/Contents.json");
    fs::write(&icons, r#"{"images":[]}"#).unwrap();
    assert!(generate(p, IOS, false).contains("保留现有资源"));
    assert_eq!(fs::read_to_string(icons).unwrap(), r#"{"images":[]}"#);
}

#[cfg(unix)]
#[test]
fn replacing_generated_icon_preserves_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let t = fixture();
    let p = t.path();
    let icon = p.join("icons/android.png");
    fs::create_dir(p.join("icons")).unwrap();
    fs::write(&icon, "old").unwrap();
    fs::set_permissions(&icon, fs::Permissions::from_mode(0o640)).unwrap();
    generate(p, ANDROID, true);
    assert_eq!(
        fs::metadata(icon).unwrap().permissions().mode() & 0o777,
        0o640
    );
}

#[test]
fn custom_monochrome_does_not_replace_automatic_foreground() {
    let t = fixture();
    let p = t.path();
    let mut mono = RgbaImage::new(108, 108);
    mono.put_pixel(18, 19, Rgba([37, 20, 16, 211]));
    mono.save(p.join("mono.png")).unwrap();
    generate(p, &format!("{ANDROID}monochrome='mono.png'"), true);
    let d = p.join("android/app/src/main/res/mipmap-mdpi");
    assert_eq!(
        pixels(d.join("ic_launcher_monochrome.png"))[(18, 19)],
        Rgba([255, 255, 255, 211])
    );
    assert_eq!(
        pixels(d.join("ic_launcher_foreground.png"))[(54, 54)],
        Rgba([255; 4])
    );
}
