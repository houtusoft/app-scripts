use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
pub struct Project {
    pub file: PathBuf,
    pub dir: PathBuf,
}
impl Project {
    pub fn resolve(cwd: &Path, file: Option<PathBuf>, root: Option<PathBuf>) -> Result<Self> {
        let root = root.map(|r| cwd.join(r));
        let file = match (file, root.as_ref()) {
            (Some(f), _) => cwd.join(f),
            (_, Some(r)) => r.join("app_scripts.toml"),
            _ => cwd
                .ancestors()
                .map(|p| p.join("app_scripts.toml"))
                .find(|p| p.symlink_metadata().is_ok())
                .context("当前目录及父目录没有 app_scripts.toml")?,
        };
        ensure!(file.is_file(), "找不到配置 {}", file.display());
        let dir = root.unwrap_or_else(|| file.parent().unwrap().to_owned());
        ensure!(dir.is_dir(), "项目根目录无效 {}", dir.display());
        Ok(Self { file, dir })
    }
}
