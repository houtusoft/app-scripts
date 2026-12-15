use anyhow::{Context, Result, ensure};
use std::{io::Write, path::Path, process::Command};
// 只显示无需 shell 转义的引用，拒绝包含控制字符或命令替换语法的名字。
pub fn check_ref(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && !name.starts_with('-')
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || "./_-+".contains(c))
            && git2::Reference::is_valid_name(&format!("refs/heads/{name}")),
        "无法安全生成推送命令，引用名无效：{name:?}"
    );
    Ok(())
}
pub fn command(root: &Path, args: &[String]) -> Result<String> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .env("GIT_LITERAL_PATHSPECS", "1")
        .args(args);
    if args[0] == "rev-parse" {
        let o = command.output()?;
        ensure!(o.status.success(), "读取发布提交失败");
        return Ok(String::from_utf8(o.stdout)?.trim().to_owned());
    }
    let status = command.status()?;
    ensure!(status.success(), "git {} 执行失败 ({status})", args[0]);
    Ok(String::new())
}
pub fn execute(
    branch: &str,
    tag: &str,
    files: &[String],
    push: bool,
    out: &mut impl Write,
    mut invoke: impl FnMut(&[String]) -> Result<String>,
) -> Result<()> {
    check_ref(branch)?;
    check_ref(tag)?;
    ensure!(!files.is_empty(), "没有待提交文件");
    let message = format!("🔖 release {tag}");
    let mut add = vec!["add".into(), "--".into()];
    add.extend_from_slice(files);
    invoke(&add)?;
    let mut commit = vec![
        "commit".into(),
        "-S".into(),
        "-m".into(),
        message.clone(),
        "--".into(),
    ];
    commit.extend_from_slice(files);
    invoke(&commit).context("签名提交失败，尚未打标签")?;
    let oid = invoke(&["rev-parse".into(), "HEAD".into()])?;
    ensure!(
        matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit()),
        "发布提交 ID 无效"
    );
    invoke(&[
        "tag".into(),
        "-a".into(),
        tag.into(),
        "-m".into(),
        message,
        oid.clone(),
    ])
    .with_context(|| format!("已提交 {oid}，创建标签 {tag} 失败，未推送"))?;
    // 用提交 ID 固定源端。重试时切换分支或继续开发不改变本次推送范围。
    let args = vec![
        "push".into(),
        "--no-follow-tags".into(),
        "origin".into(),
        format!("{oid}:refs/heads/{branch}"),
        format!("refs/tags/{tag}:refs/tags/{tag}"),
    ];
    writeln!(
        out,
        "已在本地提交并创建 {tag}。可在项目目录执行以下命令{}\ngit {}",
        if push { "重试推送" } else { "推送" },
        args.join(" ")
    )?;
    out.flush()?;
    if push {
        invoke(&args)
            .context("推送失败，本地提交与标签已保留。请直接重试上方命令，无需重新执行 release")?;
    }
    Ok(())
}
