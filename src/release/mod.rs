use anyhow::Result;
use std::path::Path;
#[derive(clap::Args, Debug, Default)]
#[command(group(clap::ArgGroup::new("bump").args(["major","minor","patch"])),group(clap::ArgGroup::new("mode").args(["dry_run","commit","push"])))]
pub struct Options {
    #[arg(long)]
    major: bool,
    #[arg(long)]
    minor: bool,
    #[arg(long)]
    patch: bool,
    /// 仅预览，不写文件
    #[arg(long)]
    dry_run: bool,
    /// 签名提交并创建附注标签，仅打印推送命令
    #[arg(long)]
    commit: bool,
    /// 签名提交并创建附注标签，打印命令后推送
    #[arg(long)]
    push: bool,
}
mod changelog;
mod commit;
mod config;
mod history;
mod projects;
mod publish;
#[cfg(test)]
mod tests;
use anyhow::{Context, ensure};
use config::Bump;
pub use config::Config;
use history::Snapshot;
use semver::Version;
struct Plan {
    version: Version,
    text: String,
    reason: String,
}
fn prepare(c: &Config, s: &Snapshot, opts: &Options) -> Result<Option<Plan>> {
    let parsed = changelog::parse(c, s);
    let forced = if opts.major {
        Some(Bump::Major)
    } else if opts.minor {
        Some(Bump::Minor)
    } else if opts.patch {
        Some(Bump::Patch)
    } else {
        None
    };
    let base = s.sections.get(1).and_then(|e| e.version.as_ref());
    let mut version = base.cloned().unwrap_or_else(|| Version::new(0, 0, 0));
    let zero = version.major == 0 && !c.treat_major_zero_as_stable;
    let bump = forced.unwrap_or_else(|| {
        parsed[0]
            .iter()
            .map(|item| {
                if item.commit.is_breaking() {
                    return if zero { Bump::Minor } else { Bump::Major };
                }
                match item
                    .group
                    .map(|i| c.groups[i].increment)
                    .unwrap_or(Bump::None)
                {
                    Bump::Minor if zero => Bump::Patch,
                    b => b,
                }
            })
            .max()
            .unwrap_or(Bump::None)
    });
    if base.is_none() && forced.is_none() {
        version = c.initial_version.clone();
    } else {
        let inc = |n: u64| n.checked_add(1).context("版本号溢出");
        version = match bump {
            Bump::None => return Ok(None),
            Bump::Major => Version::new(inc(version.major)?, 0, 0),
            Bump::Minor => Version::new(version.major, inc(version.minor)?, 0),
            Bump::Patch => Version::new(version.major, version.minor, inc(version.patch)?),
        };
    }
    let text = changelog::render(c, s, &version, &parsed);
    let reason = if forced.is_some() {
        format!("手动指定 {bump:?}")
    } else if base.is_none() {
        "首次发布，采用 initial_version".into()
    } else {
        format!("按提交自动选择 {bump:?}")
    };
    let reason = format!(
        "{reason}，识别 {} 条，跳过 {} 条",
        parsed[0].len(),
        s.sections[0].records.len() - parsed[0].len()
    );
    Ok(Some(Plan {
        version,
        text,
        reason,
    }))
}
pub fn run(root: &Path, c: &Config, opts: Options) -> Result<()> {
    let repo = history::open(root)?;
    let snapshot = Snapshot::read(&repo, &c.tag_prefix)?;
    let baseline = snapshot.sections.get(1).and_then(|v| v.version.as_ref());
    println!(
        "当前版本 {}，稳定基准 {}",
        snapshot
            .current
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| "0.0.0".into()),
        baseline
            .map(ToString::to_string)
            .unwrap_or_else(|| "首次发布".into())
    );
    let Some(plan) = prepare(c, &snapshot, &opts)? else {
        println!("没有需要升版的变更");
        return Ok(());
    };
    let tag = format!("{}{}", c.tag_prefix, plan.version);
    publish::check_ref(&tag)?;
    let files = projects::plan(root, c, &plan, opts.dry_run)?;
    println!("目标版本 {tag}，{}", plan.reason);
    let names = files
        .iter()
        .map(|e| {
            e.path
                .strip_prefix(root)?
                .to_str()
                .context("非 UTF-8 文件名")
                .map(String::from)
        })
        .collect::<Result<Vec<_>>>()?;
    for name in &names {
        println!("  {name}");
    }
    if opts.dry_run {
        if root.join("nsh.json").exists() {
            println!("仅更新 release.projects，nsh.json 和原生工程的版本、构建号需单独管理。");
        }
        println!("{}", plan.text);
        return Ok(());
    }
    let publishing = opts.push || opts.commit;
    let branch = if publishing {
        which::which("git").context("缺少 Git 程序")?;
        // libgit2 未传选项时会连忽略项也列出，构建缓存不应阻止发布。
        let mut status = git2::StatusOptions::new();
        status
            .include_ignored(false)
            .include_untracked(true)
            .include_unreadable(true);
        ensure!(
            repo.state() == git2::RepositoryState::Clean
                && repo.statuses(Some(&mut status))?.is_empty(),
            "提交前请先处理工作区和暂存区中的改动"
        );
        let head = repo.head()?;
        ensure!(head.is_branch(), "需要在本地分支发布");
        let name = head.shorthand().context("无效分支名")?;
        publish::check_ref(name)?;
        Some(name.to_owned())
    } else {
        None
    };
    ensure!(
        repo.head()?.peel_to_commit()?.id().to_string() == snapshot.sections[0].id,
        "HEAD 已变动，请重新预览"
    );
    match repo.find_reference(&format!("refs/tags/{tag}")) {
        Err(e) if e.code() == git2::ErrorCode::NotFound => {}
        Err(e) => return Err(e.into()),
        Ok(_) => anyhow::bail!("标签 {tag} 已存在，拒绝覆盖"),
    }
    projects::apply(&files)?;
    if let Some(branch) = branch {
        publish::execute(
            &branch,
            &tag,
            &names,
            opts.push,
            &mut std::io::stdout().lock(),
            |args| publish::command(root, args),
        )?;
    }
    Ok(())
}
