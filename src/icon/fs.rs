use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};

// 适配器输出的文件列表只在生成后可知，每个最终路径都要检查。
pub fn copy(
    src: impl AsRef<Path>,
    dest: impl AsRef<Path>,
    protected: &mut Vec<PathBuf>,
) -> Result<()> {
    let (src, dest) = (src.as_ref(), dest.as_ref());
    ensure!(
        !src.is_symlink() && !dest.is_symlink(),
        "图标路径包含符号链接 {}",
        dest.display()
    );
    if src.is_dir() {
        ensure!(
            !super::resolved(dest)?.starts_with(src.canonicalize()?),
            "目标路径在图标临时目录内"
        );
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy(entry.path(), dest.join(entry.file_name()), protected)?;
        }
        return Ok(());
    }
    ensure!(src.is_file(), "缺少生成的图标 {}", src.display());
    let target = super::resolved(dest)?;
    ensure!(
        !protected.contains(&target),
        "图标输出路径冲突 {}",
        dest.display()
    );
    let parent = dest.parent().context("缺少图标目录")?;
    fs::create_dir_all(parent)?;
    let tmp = tempfile::NamedTempFile::new_in(parent)?;
    fs::copy(src, tmp.path())?;
    tmp.persist(dest)?;
    protected.push(target);
    Ok(())
}
