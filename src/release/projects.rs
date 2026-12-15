use super::{Config, Plan, config::Kind};
use anyhow::{Context, Result, bail, ensure};
use semver::Version;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};
use toml_edit::{DocumentMut, Item, Value};

pub struct Edit {
    pub path: PathBuf,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
}
fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}
fn add(edits: &mut Vec<Edit>, root: &Path, path: PathBuf, after: Vec<u8>) -> Result<()> {
    let rel = path.strip_prefix(root)?;
    let mut part = root.to_owned();
    for elem in rel.components() {
        part.push(elem);
        ensure!(
            !part.is_symlink() && elem.as_os_str() != ".git",
            "发布路径无效 {}",
            part.display()
        );
    }
    ensure!(
        !edits.iter().any(|e| e.path == path),
        "重复写入 {}",
        path.display()
    );
    let before = read(&path)?;
    if before.as_deref() != Some(&after) {
        edits.push(Edit {
            path,
            before,
            after,
        });
    }
    Ok(())
}
fn replace(value: &mut Item, target: &Version) -> Result<()> {
    let old = value.as_value_mut().context("版本必须是字符串")?;
    let v = Version::parse(old.as_str().context("缺少版本字符串")?)?;
    ensure!(v <= *target, "拒绝将 {v} 降至 {target}");
    if v != *target {
        let decor = old.decor().clone();
        *old = Value::from(target.to_string());
        *old.decor_mut() = decor;
    }
    Ok(())
}
fn heading<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let title = line
        .strip_prefix("### ")
        .or_else(|| line.strip_prefix("## "))
        .or_else(|| line.strip_prefix("# "))?;
    let name = title
        .trim()
        .trim_start_matches('[')
        .split([']', ' '])
        .next()?;
    Version::parse(name.strip_prefix(prefix)?).ok()?;
    Some(name)
}
fn versions(text: &str, prefix: &str) -> Result<BTreeSet<String>> {
    let mut set = BTreeSet::new();
    for name in text.lines().filter_map(|line| heading(line, prefix)) {
        ensure!(set.insert(name.into()), "重复的版本段 {name}");
    }
    Ok(set)
}
fn check_version(text: &str, target: &Version) -> Result<Version> {
    let current = Version::parse(text)?;
    ensure!(
        !current.cmp_precedence(target).is_gt(),
        "拒绝将 {current} 降至 {target}"
    );
    Ok(current)
}
// 在临时目录中仅复制包清单与必要的锁文件，包管理器不会直接写入工作区。
fn node(root: &Path, dir: &Path, tool: &str, version: &str, edits: &mut Vec<Edit>) -> Result<()> {
    which::which(tool)?;
    let temp = tempfile::tempdir()?;
    let files = [
        "package.json",
        "package-lock.json",
        "npm-shrinkwrap.json",
        "pnpm-lock.yaml",
        "bun.lock",
        "bun.lockb",
    ];
    for f in files {
        if dir.join(f).is_file() {
            fs::copy(dir.join(f), temp.path().join(f))?;
        }
    }
    let status = Command::new(tool)
        .current_dir(temp.path())
        .args([
            "version",
            version,
            "--no-git-tag-version",
            "--allow-same-version",
            "--ignore-scripts",
        ])
        .status()?;
    ensure!(status.success(), "{tool} version 失败");
    let pkg: serde_json::Value =
        serde_json::from_slice(&fs::read(temp.path().join("package.json"))?)?;
    ensure!(pkg["version"] == version, "{tool} 未更新版本");
    for f in files {
        if let Some(data) = read(&temp.path().join(f))? {
            add(edits, root, dir.join(f), data)?;
        }
    }
    Ok(())
}
fn cargo_lock(root: &Path, lock: &Path, edits: &mut Vec<Edit>, version: &Version) -> Result<()> {
    // 按锁文件所在工作区查找本地包。仅更新本次修改的清单与继承项，不重解远端依赖。
    let dir = lock.parent().context("缺少工作区目录")?;
    let output = Command::new("cargo")
        .current_dir(dir)
        .args([
            "metadata",
            "--no-deps",
            "--locked",
            "--offline",
            "--format-version",
            "1",
        ])
        .output()?;
    ensure!(
        output.status.success(),
        "无法读取工作区：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let mut local = BTreeSet::new();
    let ws = dir.join("Cargo.toml").canonicalize()?;
    let changed = edits
        .iter()
        .filter(|e| e.path.file_name().is_some_and(|s| s == "Cargo.toml"))
        .map(|e| e.path.canonicalize())
        .collect::<std::io::Result<BTreeSet<_>>>()?;
    for p in metadata["packages"].as_array().context("无效的工作区")? {
        let manifest =
            Path::new(p["manifest_path"].as_str().context("缺少清单路径")?).canonicalize()?;
        let doc = fs::read_to_string(&manifest)?.parse::<DocumentMut>()?;
        let inherits = doc
            .get("package")
            .and_then(|p| p.get("version"))
            .and_then(|v| v.get("workspace"))
            .and_then(Item::as_bool)
            == Some(true);
        if changed.contains(&manifest) || (inherits && changed.contains(&ws)) {
            local.insert(p["name"].as_str().context("缺少包名")?.to_owned());
        }
    }
    for package in metadata["packages"].as_array().context("无效的工作区")? {
        for dep in package["dependencies"].as_array().context("缺少依赖信息")? {
            let name = dep["name"].as_str().context("缺少依赖名称")?;
            if dep["path"].is_string() && local.contains(name) {
                let req = semver::VersionReq::parse(dep["req"].as_str().context("缺少版本约束")?)?;
                ensure!(
                    req.matches(version),
                    "本地依赖 {name} 的约束 {req} 不允许升级至 {version}"
                );
            }
        }
    }
    let mut doc = fs::read_to_string(lock)?.parse::<DocumentMut>()?;
    let packages = doc
        .get_mut("package")
        .and_then(Item::as_array_of_tables_mut)
        .context("无效 Cargo.lock")?;
    let mut updated = Vec::new();
    for p in packages.iter_mut() {
        if p.contains_key("source") {
            continue;
        }
        let name = p
            .get("name")
            .and_then(Item::as_str)
            .context("缺少包名")?
            .to_owned();
        if local.remove(&name) {
            let old = p
                .get("version")
                .and_then(Item::as_str)
                .context("缺少包版本")?
                .to_owned();
            replace(&mut p["version"], version)?;
            updated.push((format!("{name} {old}"), format!("{name} {version}")));
        }
    }
    ensure!(local.is_empty(), "锁文件缺少工作区包 {local:?}");
    for p in packages.iter_mut() {
        if let Some(deps) = p.get_mut("dependencies").and_then(Item::as_array_mut) {
            for d in deps.iter_mut() {
                if let Some((_, new)) = updated
                    .iter()
                    .find(|(old, _)| Some(old.as_str()) == d.as_str())
                {
                    let decor = d.decor().clone();
                    *d = Value::from(new.as_str());
                    *d.decor_mut() = decor;
                }
            }
        }
    }
    add(edits, root, lock.to_owned(), doc.to_string().into_bytes())
}
pub(super) fn plan(root: &Path, c: &Config, plan: &Plan, dry_run: bool) -> Result<Vec<Edit>> {
    let mut edits = Vec::new();
    let changelog = root.join(&c.changelog.path);
    let next = &plan.version;
    if let Some(before) = read(&changelog)? {
        let old_text = std::str::from_utf8(&before)?;
        let old = versions(old_text, &c.tag_prefix)?;
        if dry_run {
            for version in &old {
                if section(old_text, version, &c.tag_prefix)
                    != section(&plan.text, version, &c.tag_prefix)
                {
                    println!("历史章节有变动：{version}");
                }
            }
        }
        let new = versions(&plan.text, &c.tag_prefix)?;
        let missing = old.difference(&new).collect::<Vec<_>>();
        ensure!(missing.is_empty(), "会丢失已有版本段 {missing:?}");
    }
    add(&mut edits, root, changelog, plan.text.as_bytes().to_vec())?;
    let mut locks = BTreeSet::new();
    let re = regex::Regex::new(r"(?m)^version:[^\r\n]*")?;
    for project in &c.projects {
        let dir = root.join(&project.path);
        ensure!(
            dir.exists() && dir.canonicalize()?.starts_with(root.canonicalize()?),
            "项目路径无效：{}",
            project.name
        );
        match project.package_type {
            Kind::Cargo | Kind::TauriToml => {
                let cargo = matches!(project.package_type, Kind::Cargo);
                let file = if cargo {
                    dir.join("Cargo.toml")
                } else if dir.is_file() {
                    dir.clone()
                } else {
                    dir.join("Tauri.toml")
                };
                let mut doc = fs::read_to_string(&file)
                    .with_context(|| file.display().to_string())?
                    .parse::<DocumentMut>()?;
                let entry = if !cargo {
                    doc.get_mut("version")
                } else if doc
                    .get("workspace")
                    .and_then(|w| w.get("package"))
                    .and_then(|p| p.get("version"))
                    .is_some()
                {
                    ensure!(
                        doc.get("package")
                            .and_then(|p| p.get("version"))
                            .and_then(Item::as_str)
                            .is_none(),
                        "根包同时声明独立版本和 workspace 默认版本，无法确定升版范围"
                    );
                    Some(&mut doc["workspace"]["package"]["version"])
                } else {
                    doc.get_mut("package").and_then(|p| p.get_mut("version"))
                };
                replace(
                    entry.with_context(|| format!("{} 缺少版本字段", project.name))?,
                    next,
                )?;
                add(&mut edits, root, file, doc.to_string().into_bytes())?;
                if cargo
                    && let Some(lock) = dir
                        .ancestors()
                        .take_while(|d| d.starts_with(root))
                        .map(|d| d.join("Cargo.lock"))
                        .find(|p| p.is_file())
                {
                    locks.insert(lock);
                }
            }
            Kind::Pubspec => {
                let file = dir.join("pubspec.yaml");
                let old = fs::read_to_string(&file)?;

                let mut matches = re.find_iter(&old);
                let line = matches.next().context("pubspec.yaml 缺少版本")?.as_str();
                ensure!(matches.next().is_none(), "pubspec.yaml 有多个版本字段");
                let field = line
                    .trim_start_matches("version:")
                    .split('#')
                    .next()
                    .unwrap_or_default()
                    .trim();
                let raw = field.trim_matches(['\'', '"']);
                let current = check_version(raw, next)?;
                if current.cmp_precedence(next).is_lt() {
                    let updated = line.replacen(raw, &format!("{next}+1"), 1);
                    add(
                        &mut edits,
                        root,
                        file,
                        re.replace(&old, regex::NoExpand(&updated))
                            .as_bytes()
                            .to_vec(),
                    )?;
                }
            }
            kind => {
                let tool = match kind {
                    Kind::Npm => "npm",
                    Kind::Pnpm => "pnpm",
                    _ => "bun",
                };
                let path = dir.join("package.json");
                let pkg: serde_json::Value = serde_json::from_slice(
                    &fs::read(&path).with_context(|| path.display().to_string())?,
                )?;
                check_version(
                    pkg["version"].as_str().context("package.json 缺少版本")?,
                    next,
                )?;
                if dry_run {
                    println!("预计 {tool} 更新 {}/package.json 和锁文件", dir.display());
                } else {
                    node(root, &dir, tool, &next.to_string(), &mut edits)?;
                }
            }
        }
    }
    for lock in locks {
        cargo_lock(root, &lock, &mut edits, next)?;
    }
    Ok(edits)
}
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("缺少目录")?;
    fs::create_dir_all(parent)?;
    let mut f = tempfile::NamedTempFile::new_in(parent)?;
    f.write_all(bytes)?;
    f.flush()?;
    if let Ok(meta) = path.metadata() {
        f.as_file().set_permissions(meta.permissions())?;
    }
    f.persist(path)?;
    Ok(())
}
pub fn apply(edits: &[Edit]) -> Result<()> {
    for (i, e) in edits.iter().enumerate() {
        let result = (|| {
            ensure!(read(&e.path)? == e.before, "文件已被修改");
            write(&e.path, &e.after)
        })();
        if let Err(error) = result {
            let mut failures = Vec::new();
            for prev in edits[..i].iter().rev() {
                let restore = (|| -> Result<()> {
                    ensure!(
                        read(&prev.path)?.as_ref() == Some(&prev.after),
                        "文件已被外部修改"
                    );
                    if let Some(data) = &prev.before {
                        write(&prev.path, data)?;
                    } else {
                        fs::remove_file(&prev.path)?;
                    }
                    Ok(())
                })();
                if let Err(err) = restore {
                    failures.push(format!("{} {err}", prev.path.display()));
                }
            }
            bail!(
                "写入 {} 失败：{error}，恢复失败 {failures:?}",
                e.path.display()
            );
        }
    }
    Ok(())
}

fn section<'a>(s: &'a str, version: &str, prefix: &str) -> Option<&'a str> {
    let mut start: Option<usize> = None;
    let mut pos = 0;
    for line in s.split_inclusive('\n') {
        if let Some(title) = heading(line, prefix) {
            if let Some(from) = start {
                return Some(s[from..pos].trim());
            }
            if title == version {
                start = Some(pos);
            }
        }
        pos += line.len();
    }
    start.map(|i| s[i..].trim())
}
