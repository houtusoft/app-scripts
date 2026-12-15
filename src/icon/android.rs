use super::{
    config::{Android, Mode, Monochrome},
    encode,
    native::{Batch, reserve},
};
use anyhow::{Context, Result, ensure};
use image::{
    Rgba, RgbaImage,
    imageops::{self, FilterType},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

// 密度、108dp 自适应画布、48dp 传统图标。
const SIZES: [(&str, u32, u32); 5] = [
    ("mdpi", 108, 48),
    ("hdpi", 162, 72),
    ("xhdpi", 216, 96),
    ("xxhdpi", 324, 144),
    ("xxxhdpi", 432, 192),
];
const COLOR: &str = "values/ic_launcher_background.xml";
const LAUNCHERS: [&str; 2] = ["ic_launcher", "ic_launcher_round"];
const LAYERS: [&str; 3] = ["foreground", "background", "monochrome"];
const COMPLEX: &str = "无法从原图可靠分离图层，请指定透明 foreground 和 background 图片或颜色";

impl Android {
    pub(super) fn inputs(&self) -> impl Iterator<Item = &str> {
        let mono = match &self.monochrome {
            Some(Monochrome::Image(s)) => Some(s.as_str()),
            _ => None,
        };
        [
            self.foreground.as_deref(),
            self.background.as_deref().filter(|s| !s.starts_with('#')),
            mono,
        ]
        .into_iter()
        .flatten()
    }
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            self.mode != Mode::Legacy
                || (self.foreground.is_none()
                    && self.background.is_none()
                    && self.monochrome.is_none()
                    && self.foreground_inset.is_none()),
            "legacy 不支持自适应图层和 foreground_inset"
        );
        ensure!(
            (0.0..0.5).contains(&self.foreground_inset.unwrap_or_default()),
            "foreground_inset 必须在 [0, 0.5) 内"
        );
        if let Some(s) = &self.background
            && s.starts_with('#')
        {
            ensure!(
                s.len() == 7 && s[1..].bytes().all(|b| b.is_ascii_hexdigit()),
                "background 颜色应为 #RRGGBB"
            );
        }
        ensure!(
            self.inputs()
                .all(|s| s.to_ascii_lowercase().ends_with(".png")),
            "自定义 Android 图层应为 PNG"
        );
        Ok(())
    }
}
fn load(root: &Path, path: &str, opaque: bool) -> Result<RgbaImage> {
    let img = image::open(root.join(path))
        .with_context(|| format!("无法读取 Android 图层 {path}"))?
        .into_rgba8();
    ensure!(img.width() == img.height(), "{path} 需要正方形图层");
    if opaque {
        ensure!(
            img.pixels().all(|p| p[3] == 255),
            "background 应完全不透明 {path}"
        );
    } else {
        ensure!(
            img.pixels().any(|p| p[3] == 0) && img.pixels().any(|p| p[3] > 0),
            "{path} 需要透明背景及可见内容"
        );
    }
    Ok(img)
}
fn solid_border(img: &RgbaImage) -> Result<Rgba<u8>> {
    let c = img[(0, 0)];
    let last = img.width() - 1;
    ensure!(
        c[3] == 255
            && (0..=last).all(
                |i| [img[(0, i)], img[(last, i)], img[(i, 0)], img[(i, last)]]
                    .iter()
                    .all(|p| *p == c)
            ),
        "{COMPLEX}"
    );
    Ok(c)
}
// 纯色底和单色标志之间的像素是混合色。投影求覆盖率，保留抗锯齿边缘。
fn extract(img: &RgbaImage) -> Result<RgbaImage> {
    if img.pixels().any(|p| p[3] < 255) {
        ensure!(
            img.pixels().any(|p| p[3] == 0) && img.pixels().any(|p| p[3] > 0),
            "{COMPLEX}"
        );
        return Ok(img.clone());
    }
    let bg = solid_border(img)?;
    let delta = |p: &Rgba<u8>, k: usize| i32::from(p[k]) - i32::from(bg[k]);
    let dot = |p: &Rgba<u8>, q: &Rgba<u8>| (0..3).map(|k| delta(p, k) * delta(q, k)).sum::<i32>();
    let ink = img.pixels().max_by_key(|p| dot(p, p)).context(COMPLEX)?;
    let norm = dot(ink, ink);
    ensure!(norm > 0, "{COMPLEX}");
    let mut out = RgbaImage::new(img.width(), img.height());
    for (p, px) in img.pixels().zip(out.pixels_mut()) {
        if *p == bg {
            continue;
        }
        let alpha = (dot(p, ink) as f32 / norm as f32).clamp(0., 1.);
        ensure!(
            (0..3).all(|k| (delta(p, k) as f32 - alpha * delta(ink, k) as f32).abs() <= 3.),
            "{COMPLEX}"
        );
        *px = Rgba([ink[0], ink[1], ink[2], (alpha * 255.).round() as u8]);
    }
    Ok(out)
}

fn scaled(img: &RgbaImage, n: u32, inset: f64) -> RgbaImage {
    let pad = (n as f64 * inset).round() as u32;
    let pad = pad.min((n - 1) / 2);
    let inner = n - 2 * pad;
    // 缩放前预乘透明度，以免透明背景的 RGB 污染前景边缘。
    let mut src = img.clone();
    for p in src.pixels_mut() {
        let alpha = p[3] as u16;
        for v in &mut p.0[..3] {
            *v = ((u16::from(*v) * alpha + 127) / 255) as u8;
        }
    }
    let mut resized = imageops::resize(&src, inner, inner, FilterType::Lanczos3);
    for p in resized.pixels_mut() {
        let alpha = p[3] as u16;
        for v in &mut p.0[..3] {
            *v = (u16::from(*v) * 255 + alpha / 2)
                .checked_div(alpha)
                .unwrap_or(0)
                .min(255) as u8;
        }
    }
    if pad == 0 {
        return resized;
    }
    let mut canvas = RgbaImage::new(n, n);
    imageops::replace(&mut canvas, &resized, pad.into(), pad.into());
    canvas
}

type Files = BTreeMap<String, Vec<u8>>;
fn adaptive(root: &Path, conf: &Android, img: &RgbaImage, files: &mut Files) -> Result<()> {
    let fg = match &conf.foreground {
        Some(path) => load(root, path, false)?,
        None => extract(img)?,
    };
    let mono = match &conf.monochrome {
        Some(Monochrome::Image(path)) => Some(load(root, path, false)?),
        _ => None,
    };
    let has_mono = !matches!(conf.monochrome, Some(Monochrome::Enabled(false)));
    let mut bg = None;
    let color = match &conf.background {
        Some(s) if s.starts_with('#') => Some(s.to_ascii_uppercase()),
        Some(path) => {
            bg = Some(load(root, path, true)?);
            None
        }
        None => {
            let c = solid_border(img)?;
            Some(format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
        }
    };
    let reference = if let Some(color) = color {
        files.insert(COLOR.into(),format!("<resources>\n    <color name=\"ic_launcher_background\">{color}</color>\n</resources>\n").into_bytes());
        "@color/ic_launcher_background"
    } else {
        "@mipmap/ic_launcher_background"
    };
    let inset = conf.foreground_inset.unwrap_or_default();
    for (density, n, _) in SIZES {
        let mut write = |layer: &str, image: &RgbaImage| -> Result<()> {
            let name = format!("mipmap-{density}/ic_launcher_{layer}.png");
            let bytes = encode(image, Path::new(&name))?;
            files.insert(name, bytes);
            Ok(())
        };
        let front = scaled(&fg, n, inset);
        write("foreground", &front)?;
        if let Some(bg) = &bg {
            write("background", &scaled(bg, n, 0.))?;
        }
        if has_mono {
            let mut shape = mono.as_ref().map(|m| scaled(m, n, inset)).unwrap_or(front);
            for p in shape.pixels_mut() {
                p.0[..3].fill(255);
            }
            write("monochrome", &shape)?;
        }
    }
    let mono_tag = if has_mono {
        "    <monochrome android:drawable=\"@mipmap/ic_launcher_monochrome\" />\n"
    } else {
        ""
    };
    let xml = format!(
        r#"<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="{reference}" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
{mono_tag}</adaptive-icon>
"#
    );
    for name in LAUNCHERS {
        files.insert(
            format!("mipmap-anydpi-v26/{name}.xml"),
            xml.as_bytes().to_vec(),
        );
    }
    Ok(())
}
fn legacy(img: &RgbaImage, files: &mut Files) -> Result<()> {
    for (density, _, n) in SIZES {
        let mut bitmap = scaled(img, n, 0.);
        for name in LAUNCHERS {
            if name == "ic_launcher_round" {
                let r = n as f32 / 2.;
                for (x, y, p) in bitmap.enumerate_pixels_mut() {
                    let distance = (x as f32 + 0.5 - r).hypot(y as f32 + 0.5 - r);
                    p[3] = (f32::from(p[3]) * (r + 0.5 - distance).clamp(0., 1.)).round() as u8;
                }
            }
            let path = format!("mipmap-{density}/{name}.png");
            let bytes = encode(&bitmap, Path::new(&path))?;
            files.insert(path, bytes);
        }
    }
    Ok(())
}

// 清单只用于比对摘要。允许清理的路径由固定资源名生成，不信任清单中的任意路径。
fn known_resource(path: &str) -> bool {
    path == COLOR
        || LAUNCHERS
            .iter()
            .any(|n| path == format!("mipmap-anydpi-v26/{n}.xml"))
        || SIZES.iter().any(|(d, _, _)| {
            LAUNCHERS
                .iter()
                .any(|n| path == format!("mipmap-{d}/{n}.png"))
                || LAYERS
                    .iter()
                    .any(|n| path == format!("mipmap-{d}/ic_launcher_{n}.png"))
        })
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub(super) fn prepare(
    root: &Path,
    project: &Path,
    conf: &Android,
    img: &RgbaImage,
    batch: &mut Batch,
    protected: &mut Vec<PathBuf>,
) -> Result<()> {
    let mut files = Files::new();
    if conf.mode != Mode::Legacy {
        adaptive(root, conf, img, &mut files)?;
    }
    if conf.mode != Mode::Adaptive {
        legacy(img, &mut files)?;
    }
    let res = project.join("app/src/main/res");
    let manifest = project.join("app_scripts.icons.json");
    reserve(protected, &manifest)?;
    let mut previous: BTreeMap<String, String> = if manifest.try_exists()? {
        serde_json::from_slice(&fs::read(&manifest)?)
            .with_context(|| manifest.display().to_string())?
    } else {
        BTreeMap::new()
    };
    let mut next = BTreeMap::new();
    let checked = |name: &str, paths: &mut Vec<PathBuf>| -> Result<PathBuf> {
        ensure!(known_resource(name), "清单内有未知图标路径 {name}");
        let dest = res.join(name);
        reserve(paths, &dest)?;
        ensure!(
            super::resolved(&dest)?
                == super::resolved(project)?
                    .join("app/src/main/res")
                    .join(name),
            "Android 资源路径包含重定向 {}",
            dest.display()
        );
        Ok(dest)
    };
    for (name, bytes) in files {
        let dest = checked(&name, protected)?;
        let old = previous.remove(&name);
        if dest.try_exists()? {
            let current = fs::read(&dest)?;
            ensure!(
                current == bytes || old.as_ref() == Some(&digest(&current)),
                "保留未托管或已手动修改的文件 {}，请先移走该文件",
                dest.display()
            );
        }
        next.insert(name, digest(&bytes));
        batch.write(dest, bytes);
    }
    for (name, hash) in previous {
        let dest = checked(&name, protected)?;
        if dest.try_exists()? {
            ensure!(
                digest(&fs::read(&dest)?) == hash,
                "保留已手动修改的旧图标 {}，请先移走该文件",
                dest.display()
            );
            batch.stale.push(dest);
        }
    }
    let mut data = serde_json::to_vec_pretty(&next)?;
    data.push(b'\n');
    batch.manifests.push((manifest, data));
    Ok(())
}
