# app_scripts

用一个 `app_scripts.toml` 管理项目命令、图标和版本发布。只在信任的项目中运行脚本。

## 安装与更新

安装 Rust nightly 后，可在任意目录运行以下命令。GitHub 默认分支有新提交时，重新执行同一条命令即可更新。

~~~sh
cargo +nightly install --locked --git https://github.com/luoluoqixi/app_scripts.git
~~~

需要固定版本时，在命令末尾追加 `--rev <提交哈希>`。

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

运行 `app_scripts run icon`，工具从 `icon.common.icon` 读取原图，按 `[[icon.outputs]]` 生成各平台资源。参见[完整示例](examples/app_scripts.toml)。原图、遮罩、图层、`output_path` 和 `project_path` 均相对项目根解析。请将输入与生成文件分开放置。

`transform` 支持 `default_mask`、`custom_mask`、`blank_size` 和 `resize`。遮罩与原图需同尺寸。单项变换会整表覆盖公共变换。`custom` 根据扩展名输出 PNG、ICO 或 ICNS。`flutter` 和 `tauri` 需要 `project_path` 与对应的 Dart 或 Cargo 工具。原生 Android 和 iOS 输出会同时写入 `output_path` 指定的平台 PNG 和 `project_path` 下的应用资源，无需安装移动端 SDK 即可生成图标。

### Android

```toml
[[icon.outputs]]
name = "android"
type = "android"
project_path = "platform/android"
output_path = "icons/icon_android.png"

[icon.outputs.android]
mode = "adaptive"
foreground_inset = 0.16
# foreground = "icons/android/foreground.png"
# background = "icons/android/background.png"
# monochrome = "icons/android/monochrome.png"
```

资源生成到 `project_path/app/src/main/res/`。在 `AndroidManifest.xml` 的 `application` 上设置 `android:icon="@mipmap/ic_launcher"` 和 `android:roundIcon="@mipmap/ic_launcher_round"`。工具不修改 Manifest。

| `mode` | 生成内容 |
| --- | --- |
| `adaptive`（默认） | `mipmap-anydpi-v26` 中的两个入口 XML，前景、单色和图片背景按 mdpi 到 xxxhdpi 输出 108、162、216、324、432 px，纯色背景写入 `values` |
| `legacy` | 根据完整平台图生成普通及圆形 PNG，尺寸为 48、72、96、144、192 px。请移除自适应图层和留白配置 |
| `both` | 同时生成以上两套资源，适用于需要兼容 API 26 以下设备的项目 |

自适应图层可逐项覆盖。图片一律使用正方形 PNG。

- `foreground` 接受透明底前景。省略时从纯色背景与单色标志中分离前景，保留边缘的半透明像素。原图本身是透明底时可直接作为前景，此时需要指定背景。
- `background` 接受 `"#RRGGBB"` 或完全不透明的背景图。省略时取平台图四边一致的不透明底色。复杂图案无法可靠分离时，请同时提供前景与背景。
- `monochrome` 省略或设为 `true` 时使用最终前景的 Alpha 生成白色单色图。传入透明底图片时使用该图的 Alpha，设为 `false` 关闭单色图层。
- `foreground_inset` 控制前景与单色图每边的留白比例，范围为 `[0, 0.5)`，默认 `0.0`。背景始终铺满画布。自适应图层配置不影响完整平台图和传统图标。

请保留 `project_path/app_scripts.icons.json` 并与 Android 资源一并提交。切换模式或关闭图层时，工具根据清单中的 SHA-256 摘要清理未改动的旧资源。遇到同名但内容不同的未托管文件或手动修改的资源时，生成会停止。请先备份或移走冲突文件。

### iOS

```toml
[[icon.outputs]]
name = "ios"
type = "ios"
project_path = "platform/ios"
output_path = "icons/icon_ios.png"

[icon.outputs.ios]
asset_catalog = "App/Assets.xcassets"
app_icon = "AppIcon"
```

`[icon.outputs.ios]` 可省略，上例为默认值。`asset_catalog` 相对 `project_path` 解析，`app_icon` 为资源名。请在 Xcode 中将对应 Asset Catalog 加入应用 target，并将 App Icon 设置为该资源名。工具不修改 Xcode 工程。

平台图需为正方形且不含透明像素。工具生成 1024 × 1024 RGB PNG，同步到 `AppIcon.appiconset/AppIcon.png`，首次生成时补齐 `Contents.json`。已有图标集需包含同名的 iOS 通用 1024 × 1024 条目。其他深色、着色等条目会保留，条目不匹配时会报错。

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
