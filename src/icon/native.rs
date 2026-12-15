use super::{
    config::{GenerateIconType, Icon, Ios},
    encode, resolved,
};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(super) fn validate(icon: &Icon) -> Result<()> {
    let android = matches!(icon.r#type, GenerateIconType::Android);
    let ios = matches!(icon.r#type, GenerateIconType::Ios);
    ensure!(
        android || icon.android.is_none(),
        "android 配置只能用于 android 输出"
    );
    ensure!(ios || icon.ios.is_none(), "ios 配置只能用于 ios 输出");
    if android || ios {
        ensure!(
            icon.project_path
                .as_deref()
                .is_some_and(|p| !p.trim().is_empty()),
            "{} 缺少 project_path",
            icon.name
        );
        ensure!(
            icon.output_path.to_ascii_lowercase().ends_with(".png"),
            "原生平台图标应输出 PNG"
        );
    }
    if let Some(a) = &icon.android {
        a.validate()?;
    }
    if let Some(i) = &icon.ios {
        ensure!(
            i.asset_catalog.ends_with(".xcassets")
                && !i.app_icon.is_empty()
                && !i.app_icon.contains(['/', '\\', ':'])
                && i.app_icon != "."
                && i.app_icon != "..",
            "无效的 asset_catalog 或 app_icon"
        );
    }
    Ok(())
}

pub(super) fn reserve(paths: &mut Vec<PathBuf>, dest: &Path) -> Result<()> {
    let target = resolved(dest)?;
    ensure!(
        !dest.is_symlink() && !dest.is_dir() && !paths.contains(&target),
        "图标输出路径冲突 {}",
        dest.display()
    );
    paths.push(target);
    Ok(())
}

// 完成所有平台的解码、输入保护和路径检查后才替换文件，最后写入资源清单。
#[derive(Default)]
pub(super) struct Batch {
    files: Vec<(PathBuf, Vec<u8>)>,
    pub stale: Vec<PathBuf>,
    pub manifests: Vec<(PathBuf, Vec<u8>)>,
}
impl Batch {
    pub fn write(&mut self, dest: PathBuf, bytes: Vec<u8>) {
        self.files.push((dest, bytes));
    }
    pub fn apply(self) -> Result<()> {
        for (path, bytes) in self.files {
            persist(&path, &bytes)?;
        }
        for path in self.stale {
            fs::remove_file(&path).with_context(|| path.display().to_string())?;
        }
        for (path, bytes) in self.manifests {
            persist(&path, &bytes)?;
        }
        Ok(())
    }
    pub fn ios(
        &mut self,
        project: &Path,
        config: &Ios,
        img: &RgbaImage,
        protected: &mut Vec<PathBuf>,
    ) -> Result<()> {
        let name = &config.app_icon;
        let catalog = project.join(&config.asset_catalog);
        let root_meta = catalog.join("Contents.json");
        if !root_meta.try_exists()? && !self.files.iter().any(|(path, _)| path == &root_meta) {
            reserve(protected, &root_meta)?;
            let info = serde_json::json!({"info": {"author": "xcode", "version": 1}});
            self.write(root_meta, serde_json::to_vec_pretty(&info)?);
        }
        let dir = catalog.join(format!("{name}.appiconset"));
        let meta = dir.join("Contents.json");
        reserve(protected, &meta)?;
        let filename = format!("{name}.png");
        if meta.try_exists()? {
            // 已有目录保留额外的深色和着色图标，避免重写 Xcode 维护的元数据。
            let catalog: serde_json::Value = serde_json::from_slice(&fs::read(&meta)?)?;
            let matches = catalog["images"].as_array().is_some_and(|items| {
                items.iter().any(|v| {
                    v["idiom"] == "universal"
                        && v["platform"] == "ios"
                        && v["size"] == "1024x1024"
                        && v["filename"] == filename
                        && v.get("appearances").is_none()
                })
            });
            ensure!(
                matches,
                "{} 缺少通用 iOS 1024x1024 图标 {filename}，保留现有资源",
                meta.display()
            );
        } else {
            let info = serde_json::json!({"images":[{"idiom":"universal","platform":"ios","size":"1024x1024","filename":filename}],"info":{"author":"xcode","version":1}});
            self.write(meta, serde_json::to_vec_pretty(&info)?);
        }
        let dest = dir.join(filename);
        reserve(protected, &dest)?;
        self.write(dest.clone(), encode(img, &dest)?);
        Ok(())
    }
}
fn persist(path: &Path, bytes: &[u8]) -> Result<()> {
    if fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    let parent = path.parent().context("缺少图标目录")?;
    fs::create_dir_all(parent)?;
    // 新文件遵循 umask，替换时保留已有资源的访问权限。
    let mut builder = tempfile::Builder::new();
    builder.prefix(".app_scripts-");
    #[cfg(unix)]
    let existing_mode = {
        use std::os::unix::fs::PermissionsExt;
        if path.try_exists()? {
            Some(fs::metadata(path)?.permissions().mode() & 0o777)
        } else {
            builder.permissions(fs::Permissions::from_mode(0o666));
            None
        }
    };
    let mut tmp = builder.tempfile_in(parent)?;
    tmp.write_all(bytes)?;
    #[cfg(unix)]
    if let Some(mode) = existing_mode {
        use std::os::unix::fs::PermissionsExt;
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(mode))?;
    }
    tmp.persist(path)
        .with_context(|| path.display().to_string())?;
    println!("已生成 {}", path.display());
    Ok(())
}
