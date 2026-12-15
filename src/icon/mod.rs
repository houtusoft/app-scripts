mod android;
pub mod config;
mod fs;
mod native;

use anyhow::Result;
use anyhow::{Context, ensure};
use image::{
    EncodableLayout, ExtendedColorType, Rgba, RgbaImage,
    buffer::ConvertBuffer,
    codecs::{
        ico::IcoFrame,
        png::{CompressionType, FilterType, PngEncoder},
    },
};
use std::path::{Path, PathBuf};
use std::process::Command;

use config::{GenerateIconType, GenerateTarget, IconConfig, IconTransformConf};

fn encode(img: &RgbaImage, file_path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let writer = &mut bytes;
    let lower_file_path = file_path.to_string_lossy().to_lowercase();
    if lower_file_path.ends_with(".png") {
        let encoder =
            PngEncoder::new_with_quality(writer, CompressionType::Best, FilterType::NoFilter);
        // iOS 的图标不能带 Alpha 通道。仅在所有像素都不透明时无损省略它。
        if img.pixels().all(|pixel| pixel[3] == 255) {
            let rgb: image::RgbImage = img.convert();
            rgb.write_with_encoder(encoder)?;
        } else {
            img.write_with_encoder(encoder)?;
        }
    } else if lower_file_path.ends_with(".ico") {
        let mut frames = Vec::new();
        for size in [32, 16, 24, 48, 64, 256] {
            let resized_img =
                image::imageops::resize(img, size, size, image::imageops::FilterType::Lanczos3);
            let buf = resized_img.as_bytes();
            frames.push(IcoFrame::as_png(buf, size, size, ExtendedColorType::Rgba8)?);
        }
        image::codecs::ico::IcoEncoder::new(writer).encode_images(&frames)?;
    } else if lower_file_path.ends_with(".icns") {
        let mut family = icns::IconFamily::new();
        for conf in config::ICNS_CONF.iter() {
            let _name = &conf.name;
            let size = &conf.size;
            let ostype = &conf.ostype;
            let resized_img =
                image::imageops::resize(img, *size, *size, image::imageops::FilterType::Lanczos3);

            let mut buf = Vec::new();
            let writer = std::io::BufWriter::new(&mut buf);
            let encoder =
                PngEncoder::new_with_quality(writer, CompressionType::Best, FilterType::NoFilter);
            resized_img.write_with_encoder(encoder)?;

            let cursor = std::io::Cursor::new(buf);
            let image = icns::Image::read_png(cursor)
                .map_err(|e| anyhow::anyhow!("read png icon to icns error: {e:#?}"))?;
            family
                .add_icon_with_type(
                    &image,
                    icns::IconType::from_ostype(ostype.parse().unwrap()).unwrap(),
                )
                .map_err(|e| anyhow::anyhow!("add icns icon error: {e:#?}"))?;
        }
        family
            .write(writer)
            .map_err(|e| anyhow::anyhow!("icns write error: {e:#?}"))?;
    };

    Ok(bytes)
}

/// 用遮罩的 Alpha 替换原图透明度
fn apply_mask(img: &mut RgbaImage, mask: &RgbaImage) -> Result<()> {
    let (width, height) = img.dimensions();
    let (mask_width, mask_height) = mask.dimensions();

    if width != mask_width || height != mask_height {
        anyhow::bail!("图标与遮罩尺寸不一致");
    }
    for y in 0..height {
        for x in 0..width {
            let img_pixel = img.get_pixel(x, y);
            let mask_pixel = mask.get_pixel(x, y);
            let mask_alpha = mask_pixel[3];
            let blended_pixel = Rgba([img_pixel[0], img_pixel[1], img_pixel[2], mask_alpha]);
            img.put_pixel(x, y, blended_pixel);
        }
    }
    Ok(())
}

/// 保留画布大小并添加透明边距
fn add_blank(img: &RgbaImage, blank_size: u32) -> RgbaImage {
    let (width, height) = img.dimensions();
    let new_width = width - 2 * blank_size;
    let new_height = height - 2 * blank_size;

    let resized_img = image::imageops::resize(
        img,
        new_width,
        new_height,
        image::imageops::FilterType::Lanczos3,
    );
    let mut bordered_img = RgbaImage::new(width, height);
    for y in 0..new_height {
        for x in 0..new_width {
            let pixel = resized_img.get_pixel(x, y);
            bordered_img.put_pixel(x + blank_size, y + blank_size, *pixel);
        }
    }
    bordered_img
}

fn resolved(path: &Path) -> Result<PathBuf> {
    if path.try_exists()? {
        return Ok(path.canonicalize()?);
    }
    let parent = path.parent().context("无效的路径")?;
    Ok(resolved(parent)?.join(path.file_name().context("缺少文件名")?))
}
const PLATFORMS: [&str; 5] = ["win", "mac", "linux", "android", "ios"];
struct Job<'a> {
    dest: PathBuf,
    transform: Option<&'a IconTransformConf>,
    output: &'a config::Icon,
}
fn jobs<'a>(root: &Path, conf: &'a IconConfig) -> Result<Vec<Job<'a>>> {
    ensure!(!conf.outputs.is_empty(), "icon.outputs 不能为空");
    let mut jobs = Vec::new();
    for output in &conf.outputs {
        ensure!(
            !output.name.is_empty() && !output.output_path.is_empty(),
            "图标名和输出路径不能为空"
        );
        let dest = root.join(&output.output_path);
        let (base, win, mac, linux, android, ios) = output.get_transform(&conf.common);
        native::validate(output)?;
        if !matches!(
            output.r#type,
            GenerateIconType::Flutter | GenerateIconType::Tauri
        ) {
            ensure!(
                matches!(
                    dest.extension()
                        .and_then(|e| e.to_str())
                        .map(str::to_ascii_lowercase)
                        .as_deref(),
                    Some("png" | "ico" | "icns")
                ),
                "图标格式无效 {}",
                dest.display()
            );
            let transform = match output.r#type {
                GenerateIconType::Android => android.or(base),
                GenerateIconType::Ios => ios.or(base),
                _ => base,
            };
            jobs.push(Job {
                dest,
                transform,
                output,
            });
        } else {
            ensure!(
                output.project_path.is_some(),
                "{} 缺少 project_path",
                output.name
            );
            for (os, tr) in PLATFORMS.iter().zip([win, mac, linux, android, ios]) {
                jobs.push(Job {
                    dest: dest.join(format!("icon_{os}.png")),
                    transform: tr.or(base),
                    output,
                });
            }
        }
    }
    Ok(jobs)
}
pub fn validate(root: &Path, conf: &IconConfig) -> Result<()> {
    protected_paths(root, conf).map(|_| ())
}
fn protected_paths(root: &Path, conf: &IconConfig) -> Result<Vec<PathBuf>> {
    let jobs = jobs(root, conf)?;
    let mut inputs = vec![resolved(&root.join(&conf.common.icon))?];
    if let Some(mask) = &conf.common.mask_path {
        inputs.push(resolved(&root.join(mask))?);
    }
    for job in &jobs {
        if let Some(config) = &job.output.android {
            for path in config.inputs() {
                inputs.push(resolved(&root.join(path))?);
            }
        }
        if let Some(t) = job.transform {
            if let Some(mask) = &t.custom_mask {
                inputs.push(resolved(&root.join(mask))?);
            } else if t.default_mask == Some(true) {
                ensure!(conf.common.mask_path.is_some(), "未配置默认遮罩");
            }
            if let Some(size) = &t.resize {
                ensure!(size.width > 0 && size.height > 0, "尺寸必须大于 0");
            }
        }
    }
    for job in jobs {
        native::reserve(&mut inputs, &job.dest)?;
    }
    Ok(inputs)
}
pub fn generate(root: &Path, conf: &IconConfig) -> Result<()> {
    let mut protected = protected_paths(root, conf)?;
    let input = root.join(&conf.common.icon);
    let source = image::open(&input)
        .with_context(|| input.display().to_string())?
        .into_rgba8();
    let mut batch = native::Batch::default();
    for Job {
        dest,
        transform: tr,
        output,
    } in jobs(root, conf)?
    {
        let mut img = source.clone();
        if let Some(t) = tr {
            if let Some(mask) = t.custom_mask.as_ref().or_else(|| {
                conf.common
                    .mask_path
                    .as_ref()
                    .filter(|_| t.default_mask == Some(true))
            }) {
                apply_mask(
                    &mut img,
                    &image::open(root.join(mask))
                        .with_context(|| mask.clone())?
                        .into_rgba8(),
                )?;
            }
            if let Some(blank) = t.blank_size {
                ensure!(
                    blank.saturating_mul(2) < img.width().min(img.height()),
                    "留白过大"
                );
                img = add_blank(&img, blank);
            }
            if let Some(size) = &t.resize {
                img = image::imageops::resize(
                    &img,
                    size.width,
                    size.height,
                    image::imageops::FilterType::Lanczos3,
                );
            }
        }
        if matches!(
            output.r#type,
            GenerateIconType::Ios | GenerateIconType::Android
        ) {
            ensure!(
                img.width() == img.height(),
                "{} 图标必须为正方形",
                output.name
            );
            let project = root.join(output.project_path.as_ref().context("缺少 project_path")?);
            match output.r#type {
                GenerateIconType::Ios => {
                    ensure!(
                        img.pixels().all(|p| p[3] == 255),
                        "iOS 图标包含透明像素，无法无损去除 Alpha"
                    );
                    img = image::imageops::resize(
                        &img,
                        1024,
                        1024,
                        image::imageops::FilterType::Lanczos3,
                    );
                    batch.ios(
                        &project,
                        &output.ios.clone().unwrap_or_default(),
                        &img,
                        &mut protected,
                    )?;
                }
                GenerateIconType::Android => android::prepare(
                    root,
                    &project,
                    &output.android.clone().unwrap_or_default(),
                    &img,
                    &mut batch,
                    &mut protected,
                )?,
                _ => unreachable!(),
            }
        }
        batch.write(dest.clone(), encode(&img, &dest)?);
    }
    batch.apply()?;
    for output in &conf.outputs {
        let Some(dir) = &output.project_path else {
            continue;
        };
        let project = root.join(dir);
        match output.r#type {
            GenerateIconType::Custom | GenerateIconType::Ios | GenerateIconType::Android => (),
            GenerateIconType::Flutter => ensure!(
                Command::new("dart")
                    .current_dir(project)
                    .args(["run", "flutter_launcher_icons"])
                    .status()?
                    .success(),
                "Flutter 图标生成失败"
            ),
            GenerateIconType::Tauri => {
                let dest = project.join(
                    conf.common
                        .custom_tauri_icon_folder
                        .as_deref()
                        .unwrap_or("icons"),
                );
                let targets = output.targets.as_deref().unwrap_or(&[
                    GenerateTarget::Win,
                    GenerateTarget::Mac,
                    GenerateTarget::Linux,
                    GenerateTarget::Android,
                    GenerateTarget::Ios,
                ]);
                let has_mac = targets.iter().any(|t| matches!(t, GenerateTarget::Mac));
                let mut generated = std::collections::HashSet::new();
                for target in targets {
                    let temp = tempfile::tempdir()?;
                    let os = match target {
                        GenerateTarget::Win | GenerateTarget::Linux => "win",
                        GenerateTarget::Mac => "mac",
                        GenerateTarget::Android => "android",
                        GenerateTarget::Ios => "ios",
                    };
                    if !generated.insert(os) {
                        continue;
                    }
                    let icon = root
                        .join(&output.output_path)
                        .join(format!("icon_{os}.png"));
                    ensure!(
                        Command::new("cargo")
                            .current_dir(&project)
                            .args(["tauri", "icon"])
                            .arg(icon)
                            .arg("--output")
                            .arg(temp.path())
                            .status()?
                            .success(),
                        "Tauri 图标生成失败"
                    );
                    match target {
                        GenerateTarget::Win | GenerateTarget::Linux => {
                            for file in std::fs::read_dir(temp.path())? {
                                let file = file?;
                                if file.file_type()?.is_file()
                                    && !(has_mac && file.file_name() == "icon.icns")
                                {
                                    fs::copy(
                                        file.path(),
                                        dest.join(file.file_name()),
                                        &mut protected,
                                    )?;
                                }
                            }
                        }
                        GenerateTarget::Mac => fs::copy(
                            temp.path().join("icon.icns"),
                            dest.join("icon.icns"),
                            &mut protected,
                        )?,
                        GenerateTarget::Android => fs::copy(
                            temp.path().join("android"),
                            project.join("gen/android/app/src/main/res"),
                            &mut protected,
                        )?,
                        GenerateTarget::Ios => fs::copy(
                            temp.path().join("ios"),
                            project.join("gen/apple/Assets.xcassets/AppIcon.appiconset"),
                            &mut protected,
                        )?,
                    }
                }
            }
        }
    }
    Ok(())
}
