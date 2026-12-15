use anyhow::{Result, ensure};
use semver::Version;
use serde::Deserialize;
use std::collections::HashSet;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "prefix")]
    pub tag_prefix: String,
    #[serde(default = "initial")]
    pub initial_version: Version,
    #[serde(default)]
    pub treat_major_zero_as_stable: bool,
    pub groups: Vec<Group>,
    pub changelog: Changelog,
    pub projects: Vec<Project>,
}
fn prefix() -> String {
    "v".into()
}
fn initial() -> Version {
    Version::new(0, 1, 0)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Changelog {
    pub path: String,
    pub header: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub name: String,
    pub path: String,
    pub package_type: Kind,
}
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Cargo,
    Pubspec,
    TauriToml,
    Npm,
    Pnpm,
    Bun,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub section: String,
    pub types: Vec<String>,
    pub increment: Bump,
    #[serde(default)]
    pub hidden: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bump {
    None,
    Patch,
    Minor,
    Major,
}
pub fn key(s: &str) -> String {
    s.replace(['\u{fe0e}', '\u{fe0f}'], "").to_ascii_lowercase()
}
impl Config {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.groups.is_empty() && !self.projects.is_empty(),
            "release.groups 和 projects 不能为空"
        );
        ensure!(
            self.initial_version.pre.is_empty() && self.initial_version.build.is_empty(),
            "initial_version 必须是稳定版本"
        );
        super::publish::check_ref(&format!("{}1.0.0", self.tag_prefix))?;
        let mut keys = HashSet::new();
        for (i, g) in self.groups.iter().enumerate() {
            ensure!(
                !g.types.is_empty() && !g.section.trim().is_empty(),
                "release.groups[{i}] 缺少类型或标题"
            );
            for name in &g.types {
                let k = key(name);
                ensure!(
                    !k.is_empty()
                        && !k.contains(['(', ')', ':', '!'])
                        && !k.contains(char::is_whitespace)
                        && keys.insert(k),
                    "release.groups[{i}].types 重复或无效：{name}"
                );
            }
        }
        for path in self
            .projects
            .iter()
            .map(|p| &p.path)
            .chain([&self.changelog.path])
        {
            ensure!(
                !path.is_empty()
                    && std::path::Path::new(path).components().all(|c| matches!(
                        c,
                        std::path::Component::Normal(_) | std::path::Component::CurDir
                    )),
                "发布路径应在项目内：{path}"
            );
        }
        Ok(())
    }
}
