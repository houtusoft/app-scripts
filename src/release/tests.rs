use super::*;
use std::{cell::RefCell, fs, io::Write, rc::Rc};
fn config() -> Config {
    toml::from_str::<toml::Table>(include_str!("../../examples/app_scripts.toml"))
        .unwrap()
        .remove("release")
        .unwrap()
        .try_into()
        .unwrap()
}
#[test]
fn rules_and_parser() {
    let mut c = config();
    c.validate().unwrap();
    assert_eq!(c.groups.len(), 10);
    assert_eq!(c.groups.iter().map(|g| g.types.len()).sum::<usize>(), 33);
    let count = |b| {
        c.groups
            .iter()
            .filter(|g| g.increment == b)
            .map(|g| g.types.len())
            .sum::<usize>()
    };
    assert_eq!(
        [count(Bump::Minor), count(Bump::Patch), count(Bump::None)],
        [2, 24, 7]
    );
    assert_eq!(
        c.groups
            .iter()
            .filter(|g| g.hidden)
            .map(|g| g.types.len())
            .sum::<usize>(),
        4
    );
    assert_eq!(c.changelog.header, "# Changelog\n");
    c.groups[0].types.push("♻".into());
    assert!(c.validate().is_err());
}
fn history(base: &str, msg: &str) -> Snapshot {
    Snapshot::fixture(base, msg)
}
#[test]
fn version_matrix() {
    for (base, msg, next) in [
        ("1.2.3", "✨ 新增", "1.3.0"),
        ("1.2.3", "FeAt(iOS): 新增", "1.3.0"),
        ("1.2.3", "♻ 重构", "1.2.4"),
        ("1.2.3", "💥 拆分", "1.2.4"),
        ("1.2.3", "feat!: 修改", "2.0.0"),
        ("0.4.2", "feat: 改动", "0.4.3"),
        ("0.4.2", "chore: x\n\nBREAKING-CHANGE: 变更", "0.5.0"),
        ("", "test: 1", "0.1.0"),
    ] {
        let snapshot = history(base, msg);
        let plan = prepare(&config(), &snapshot, &Options::default())
            .unwrap()
            .unwrap();
        assert_eq!(plan.version.to_string(), next, "{msg}");
    }
    for msg in ["test: ok", "chore: x", "🔖 release v1.2.3", "普通 内容"] {
        assert!(
            prepare(&config(), &history("1.2.3", msg), &Options::default())
                .unwrap()
                .is_none()
        );
    }
}
#[test]
fn markdown() {
    let s = history("1.2.3", "Fix(iOS): 修复 #42");
    let plan = prepare(&config(), &s, &Options::default())
        .unwrap()
        .unwrap();
    assert!(plan.text.starts_with("# Changelog\n\n### [v1.2.4]"));
    for v in [
        "#### 🐛 Fixes",
        "**iOS:** 修复",
        "/issues/42",
        "/compare/v1.2.3...",
    ] {
        assert!(plan.text.contains(v), "{v} {}", plan.text);
    }
    assert!(!plan.text.contains("secret"));
}
#[derive(Default, Clone)]
struct Trace(Rc<RefCell<Vec<String>>>);
impl Write for Trace {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .borrow_mut()
            .push(String::from_utf8_lossy(bytes).into());
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.borrow_mut().push("FLUSH".into());
        Ok(())
    }
}
#[test]
fn commit_and_push() {
    for push in [false, true] {
        let mut out = Trace::default();
        let log = out.clone();
        let result = publish::execute(
            "feature/notes",
            "v1.2.4",
            &["Cargo.toml".into()],
            push,
            &mut out,
            |args| {
                log.0
                    .borrow_mut()
                    .push(format!("EXEC git {}", args.join(" ")));
                if args[0] == "push" {
                    anyhow::bail!("网络断开");
                }
                Ok("a".repeat(40))
            },
        );
        let events = out.0.borrow().join("");
        let cmd = format!(
            "git push --no-follow-tags origin {}:refs/heads/feature/notes refs/tags/v1.2.4:refs/tags/v1.2.4",
            "a".repeat(40)
        );
        assert!(events.contains(&format!("{cmd}\nFLUSH")), "{events}");
        assert!(events.contains("EXEC git commit -S"));
        assert!(events.contains("EXEC git tag -a v1.2.4"));
        assert_eq!(result.is_err(), push);
        if push {
            assert!(events.ends_with(&format!("FLUSHEXEC {cmd}")));
        } else {
            assert!(!events.contains("EXEC git push"));
        }
        assert!(!events.contains(" --tags"));
    }
}
#[test]
fn tag_failure_stops_push() {
    let mut out = Vec::new();
    assert!(
        publish::execute(
            "main",
            "v1.0.0",
            &["CHANGELOG.md".into()],
            true,
            &mut out,
            |args| {
                assert_ne!(args[0], "push");
                if args[0] == "tag" {
                    anyhow::bail!("标签冲突")
                }
                Ok("a".repeat(40))
            }
        )
        .is_err()
    );
    assert!(out.is_empty());
}
#[test]
fn project_files() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    fs::create_dir(root.join("app")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers=['app']\n[workspace.package]\nversion = '1.2.3' # 保留\n",
    )
    .unwrap();
    fs::write(
        root.join("app/Cargo.toml"),
        "[package]\nname='sample'\nversion='1.2.3'\n",
    )
    .unwrap();
    let plan = prepare(&config(), &history("1.2.3", "fix:x"), &Options::default())
        .unwrap()
        .unwrap();
    let edits = projects::plan(root, &config(), &plan, false).unwrap();
    assert!(!root.join("CHANGELOG.md").exists());
    projects::apply(&edits).unwrap();
    for f in ["Cargo.toml", "app/Cargo.toml", "CHANGELOG.md"] {
        assert!(fs::read_to_string(root.join(f)).unwrap().contains("1.2.4"));
    }
    assert!(
        fs::read_to_string(root.join("Cargo.toml"))
            .unwrap()
            .contains("# 保留")
    );
}
#[test]
fn workspace_lock_and_rollback() -> Result<()> {
    let t = tempfile::tempdir()?;
    let root = t.path();
    for folder in ["app", "lib"] {
        fs::create_dir_all(root.join(folder).join("src"))?;
        fs::write(root.join(folder).join("src/lib.rs"), "")?;
    }
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nresolver='3'\nmembers=['app','lib']\n[workspace.package]\nversion='1.2.3'\n",
    )?;
    fs::write(
        root.join("app/Cargo.toml"),
        "[package]\nname='app'\nversion='1.2.3'\n[dependencies]\nlib={path='../lib'}\n",
    )?;
    fs::write(
        root.join("lib/Cargo.toml"),
        "[package]\nname='lib'\nversion.workspace=true\n",
    )?;
    let run = |args: &[&str]| {
        std::process::Command::new("cargo")
            .current_dir(root)
            .args(args)
            .output()
    };
    assert!(run(&["generate-lockfile", "--offline"])?.status.success());
    let plan = prepare(&config(), &history("1.2.3", "fix:x"), &Options::default())?.unwrap();
    let app_manifest = root.join("app/Cargo.toml");
    let original = fs::read_to_string(&app_manifest)?;
    fs::write(
        &app_manifest,
        original.replace("path='../lib'", "path='../lib',version='=1.2.3'"),
    )?;
    for preview in [true, false] {
        let error = projects::plan(root, &config(), &plan, preview)
            .err()
            .context("未检查版本约束")?;
        assert!(error.to_string().contains("不允许升级"), "{error}");
    }
    fs::write(&app_manifest, original)?;
    let edits = projects::plan(root, &config(), &plan, false)?;
    assert_eq!(edits.len(), 4);
    fs::write(root.join("app/Cargo.toml"), "外部修改")?;
    assert!(projects::apply(&edits).is_err());
    assert!(!root.join("CHANGELOG.md").exists());
    assert!(fs::read_to_string(root.join("Cargo.toml"))?.contains("1.2.3"));
    fs::write(
        root.join("app/Cargo.toml"),
        "[package]\nname='app'\nversion='1.2.3'\n[dependencies]\nlib={path='../lib'}\n",
    )?;
    projects::apply(&edits)?;
    assert_eq!(
        fs::read_to_string(root.join("Cargo.lock"))?
            .matches("1.2.4")
            .count(),
        2
    );
    assert!(
        run(&["metadata", "--format-version", "1", "--locked", "--offline"])?
            .status
            .success()
    );
    Ok(())
}
#[test]
fn release_edges() {
    let mut cfg = config();
    cfg.treat_major_zero_as_stable = true;
    let options = Options::default();
    let snapshot = history("0.4.2", "feat: x");
    assert_eq!(
        prepare(&cfg, &snapshot, &options)
            .unwrap()
            .unwrap()
            .version
            .to_string(),
        "0.5.0"
    );
    let patch = Options {
        patch: true,
        ..Default::default()
    };
    assert_eq!(
        prepare(&cfg, &history("", "feat: x"), &patch)
            .unwrap()
            .unwrap()
            .version
            .to_string(),
        "0.0.1"
    );
    let s = history("1.2.3", "chore!: 改动");
    let plan = prepare(&cfg, &s, &options).unwrap().unwrap();
    assert!(plan.text.contains("BREAKING CHANGE"));
    assert!(!plan.text.contains("Other"));
    let s = history("1.2.3", "feat: x");
    let plan = prepare(&cfg, &s, &options).unwrap().unwrap();
    assert!(plan.reason.contains("Minor"));
}
#[test]
fn successful_push_and_failed_commit() {
    for fail in [true, false] {
        let mut buf = Vec::new();
        let mut calls = Vec::new();
        let res = publish::execute(
            "main",
            "v1.2.4",
            &["Cargo.toml".into()],
            true,
            &mut buf,
            |a| {
                calls.push(a[0].clone());
                if fail && a[0] == "commit" {
                    anyhow::bail!("签名失败")
                };
                Ok("a".repeat(40))
            },
        );
        assert_eq!(res.is_err(), fail);
        if fail {
            assert_eq!(calls, ["add", "commit"]);
            assert!(buf.is_empty());
        } else {
            assert_eq!(calls, ["add", "commit", "rev-parse", "tag", "push"]);
        }
    }
}
#[test]
fn reject_downgrade_and_ambiguous_cargo_versions() -> Result<()> {
    use config::Kind;
    let t = tempfile::tempdir()?;
    let mut c = config();
    c.projects.truncate(1);
    let plan = prepare(&c, &history("1.2.3", "fix:x"), &Options::default())?.unwrap();
    for (kind, file, text, needle) in [
        (Kind::Npm, "package.json", r#"{"version":"2.0.0"}"#, "降至"),
        (
            Kind::Pubspec,
            "pubspec.yaml",
            "version: '2.0.0+12' # 应用\n",
            "降至",
        ),
        (
            Kind::Cargo,
            "Cargo.toml",
            "[package]\nversion='1.0.0'\n[workspace.package]\nversion='1.2.3'\n",
            "独立版本",
        ),
    ] {
        c.projects[0].package_type = kind;
        fs::write(t.path().join(file), text)?;
        for preview in [true, false] {
            let err = projects::plan(t.path(), &c, &plan, preview)
                .err()
                .context("未拦截版本冲突")?;
            assert!(err.to_string().contains(needle), "{err}");
        }
        assert_eq!(fs::read_to_string(t.path().join(file))?, text);
    }
    Ok(())
}
#[test]
fn preview_unicode_headings() -> Result<()> {
    let t = tempfile::tempdir()?;
    let mut c = config();
    c.projects.clear();
    c.tag_prefix = "发布".into();
    let plan = Plan {
        version: Version::new(1, 2, 4),
        text: "## 发布1.2.3\n### 第2组\n## 发布1.2.0\n".into(),
        reason: String::new(),
    };
    fs::write(t.path().join("CHANGELOG.md"), &plan.text)?;
    assert!(projects::plan(t.path(), &c, &plan, true)?.is_empty());
    Ok(())
}
#[test]
fn pubspec_preserves_build_and_comments() -> Result<()> {
    let t = tempfile::tempdir()?;
    let mut c = config();
    c.projects.truncate(1);
    c.projects[0].package_type = config::Kind::Pubspec;
    let plan = prepare(&c, &history("1.2.3", "fix:x"), &Options::default())?.unwrap();
    let path = t.path().join("pubspec.yaml");
    for (before, after) in [("1.2.4+32", "1.2.4+32"), ("1.2.3+32", "1.2.4+1")] {
        let content = |v: &str| format!("name: example\nversion: '{v}' # 应用\n");
        fs::write(&path, content(before))?;
        let edits = projects::plan(t.path(), &c, &plan, false)?;
        projects::apply(&edits)?;
        assert_eq!(fs::read_to_string(&path)?, content(after));
    }
    Ok(())
}
#[test]
fn push_aborts_on_flush_failure() {
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }
    let result = publish::execute(
        "main",
        "v1.2.4",
        &["CHANGELOG.md".into()],
        true,
        &mut Broken,
        |args| {
            assert_ne!(args[0], "push");
            Ok("a".repeat(40))
        },
    );
    assert!(result.is_err());
}
