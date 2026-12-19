mod config;
mod icon;
mod project;
mod release;
mod runner;
use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use std::{ffi::OsString, path::PathBuf};

#[derive(Parser)]
#[command(version, about = "执行项目脚本、生成图标和准备版本发布")]
struct Cli {
    #[arg(long, value_name = "FILE")]
    app_scripts: Option<PathBuf>,
    #[arg(long, value_name = "DIR")]
    project_root: Option<PathBuf>,
    /// 显示第三方许可
    #[arg(long)]
    licenses: bool,
    #[command(subcommand)]
    command: Option<Action>,
}
#[derive(Subcommand)]
enum Action {
    /// 列出项目命令
    List,
    /// 仅校验配置
    Check,
    /// 执行脚本、icon 或 release，命令之后的参数原样传递
    #[command(disable_help_subcommand = true)]
    Run {
        #[command(subcommand)]
        task: Task,
    },
}
#[derive(Subcommand)]
enum Task {
    /// 生成应用图标
    Icon,
    /// 准备发布，显式选择本地提交或推送
    Release(release::Options),
    Help,
    #[command(external_subcommand)]
    Script(Vec<OsString>),
}
pub fn run() -> Result<u8> {
    run_inner(false)
}

/// 仅供独立 CLI 入口使用，允许将前台进程交给最终命令。库调用仍返回调用方。
pub fn run_cli() -> Result<u8> {
    run_inner(true)
}

fn run_inner(allow_exec: bool) -> Result<u8> {
    let cli = Cli::parse();
    if cli.licenses {
        println!(
            "{}\nconvco\n{}",
            include_str!("../LICENSE"),
            include_str!("../licenses/convco-MIT.txt")
        );
        return Ok(0);
    }
    let action = cli
        .command
        .context("请指定 list、check 或 run，使用 --help 查看用法")?;
    let root =
        project::Project::resolve(&std::env::current_dir()?, cli.app_scripts, cli.project_root)?;
    let config = config::Config::load(&root).with_context(|| root.file.display().to_string())?;
    match action {
        Action::Check => println!("配置有效：{}", root.file.display()),
        Action::List | Action::Run { task: Task::Help } => {
            for (name, script) in config.scripts {
                println!("{name} {}", script.description());
            }
            if config.icon.is_some() {
                println!("icon 生成图标");
            }
            if config.release.is_some() {
                println!("release 管理版本和变更日志");
            }
        }
        Action::Run { task: Task::Icon } => icon::generate(
            &root.dir,
            config
                .icon
                .as_ref()
                .context("需要 [icon.common] 和 [[icon.outputs]]")?,
        )?,
        Action::Run {
            task: Task::Release(opts),
        } => release::run(
            &root.dir,
            config.release.as_ref().context("缺少 [release]")?,
            opts,
        )?,
        Action::Run {
            task: Task::Script(args),
        } => {
            let (name, rest) = args.split_first().context("缺少命令名")?;
            let name = name.to_str().context("无效的命令名")?;
            let Some(script) = config.scripts.get(name) else {
                bail!("未知命令 {name}，请运行 app-scripts list")
            };
            let rest = if rest.first().is_some_and(|s| s == "--") {
                &rest[1..]
            } else {
                rest
            };
            let commands = script.commands()?;
            ensure!(!commands.is_empty(), "{name} 不支持当前平台");
            return runner::run(&root.dir, commands, rest, allow_exec);
        }
    }
    Ok(0)
}
