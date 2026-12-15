# app_scripts

用一个 `app_scripts.toml` 管理项目命令、图标和版本发布。只在信任的项目中运行脚本。源代码含独立 Cargo.lock，可从本地安装，也可以在仓库发布后从 Git 安装。

~~~sh
cargo install --locked --path .
# 远端地址由使用者提供，也可以用 --rev 固定版本
cargo install --locked --git "$APP_SCRIPTS_GIT" app_scripts
~~~

## 项目与脚本

~~~toml
schema_version = 1

[scripts]
dev = ["nsh_build", "dev"]
"dev:ios" = ["nsh_build", "dev", "ios"]

[scripts.verify]
description = "检查代码"
cmds = [
  { cmd = "cargo", args = ["fmt", "--all", "--", "--check"] },
  { cmd = "cargo", args = ["test"], run_dir = "." },
]
~~~

`app_scripts list` 列出命令，`app_scripts check` 只检查配置。`app_scripts run dev:ios` 从当前目录向上找最近的配置。`--app-scripts FILE` 指定文件，默认以它所在目录为根。`--project-root DIR` 独立指定项目根，未显式给文件时用该目录的 app_scripts.toml。两者都相对启动目录解释，放在 run 之前。

~~~sh
app_scripts --app-scripts /shared/scripts.toml --project-root /work/app run verify
app_scripts run dev -- --fps
~~~

脚本直接执行参数数组。脚本名后的首个 `--` 会被移除，额外参数追加到最后一条命令。支持 `cmds_windows`、`cmds_macos`、`cmds_linux` 覆写。串行任务失败即停止。`always_run = true` 的任务最后一起启动，任一退出即清理其余进程。普通任务默认继承输入，常驻任务最多一项可用 `inherit_stdio` 或 `always_run_receive_input` 接收输入。`help`、`icon` 和 `release` 为保留名。缺少外部程序时请自行安装，工具不会自动安装它们。

## 图标

[完整示例](examples/app_scripts.toml) 展示内置命令的实际配置。`app_scripts run icon` 从 `icon.common.icon` 读取源文件。`[[icon.outputs]]` 声明输出。custom 根据扩展名写 PNG、ICO、ICNS。transform 支持 default_mask、custom_mask、blank_size 与 resize，单项 transform 整表覆盖公共配置。所有文件路径相对项目根。flutter 和 tauri 需要 project_path 与对应的 Dart 或 Cargo 工具。

## 版本发布

`release.groups` 按顺序指定 section、types、increment 和可选 hidden。增量有 major、minor、patch、none。大小写匹配忽略 ASCII 大小写，emoji 支持有无变体选择符，明确的 breaking 标志优先。默认 0.x 阶段 feat 升 patch，breaking 升 minor，可以开启 treat_major_zero_as_stable。稳定发布只以当前分支可达的稳定 SemVer 标签分段。`release.changelog` 设置 path、header，`[[release.projects]]` 指向 cargo、npm、pnpm、bun、pubspec 或 tauri-toml 项目。Cargo 虚拟工作区与独立版本的成员分别配置，继承版本的成员无需重复声明。

~~~sh
app_scripts run release --dry-run
app_scripts run release --minor --commit
# 或者，一步发布并推送
app_scripts run release --minor --push
~~~

- 默认 release 只写版本文件和完整的 Markdown 变更日志。已有稳定标签且没有需要升版的提交时不写文件。`--major`、`--minor`、`--patch` 互斥。首次发布默认 0.1.0。
- `--dry-run` 只读预览。`--commit` 和 `--push` 要求工作区干净、本地分支有效并已配置 Git 提交签名，三种模式互斥。先预览，再直接选一种写入模式。不要先执行裸 release 再执行提交模式。
- `--commit` 签名提交本次文件并创建附注标签，随后输出完整的手动推送命令。`--push` 先打印并刷新同一条命令，再向 origin 推送。命令以完整提交 ID 固定源提交，明确指定目标分支及本次标签。无法安全直接粘贴的引用名会在写入前报错。已有同名标签不会删除或替换。
- 网络错误会保留本地提交和标签，返回非零退出码。恢复网络后在原仓库直接执行打印的命令。推送没有强制覆盖，远端已分叉时先检查远端状态。无需再次升版或执行 release。
- 完整历史分析使用内置 git2。Cargo 锁文件更新只调整匹配的本地包，不升级第三方依赖。其他包管理器仅在选中时需要。首次使用建议核对干运行输出，确认没有遗漏历史段落或独立管理的版本。

`app_scripts --licenses` 查看许可。迁入文件来源及原始许可见 [THIRD_PARTY.md](THIRD_PARTY.md)。
