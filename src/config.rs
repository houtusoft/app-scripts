use crate::{icon::config::IconConfig, project::Project, release};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::collections::BTreeMap;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    schema_version: u32,
    #[serde(default)]
    pub scripts: BTreeMap<String, Script>,
    pub icon: Option<IconConfig>,
    pub release: Option<release::Config>,
}
#[derive(Deserialize)]
#[serde(untagged)]
pub enum Script {
    Short(Vec<String>),
    Long(Box<Steps>),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Steps {
    description: Option<String>,
    cmds: Option<Vec<Cmd>>,
    cmds_windows: Option<Vec<Cmd>>,
    cmds_macos: Option<Vec<Cmd>>,
    cmds_linux: Option<Vec<Cmd>>,
}
#[derive(Clone, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Cmd {
    pub cmd: String,
    pub args: Vec<String>,
    pub run_dir: String,
    pub always_run: bool,
    pub inherit_stdio: Option<bool>,
    pub always_run_receive_input: bool,
}
impl Script {
    pub fn description(&self) -> &str {
        match self {
            Self::Short(_) => "",
            Self::Long(s) => s.description.as_deref().unwrap_or_default(),
        }
    }
    fn validate(&self) -> Result<()> {
        match self {
            Self::Short(a) => ensure!(
                a.first().is_some_and(|s| !s.trim().is_empty()),
                "程序名不能为空"
            ),
            Self::Long(s) => {
                let mut any = false;
                for cmds in [&s.cmds, &s.cmds_macos, &s.cmds_linux, &s.cmds_windows]
                    .into_iter()
                    .flatten()
                {
                    any = true;
                    ensure!(
                        !cmds.is_empty() && cmds.iter().all(|c| !c.cmd.trim().is_empty()),
                        "命令不能为空"
                    );
                    ensure!(
                        cmds.iter()
                            .filter(|c| c.always_run
                                && (c.always_run_receive_input || c.inherit_stdio == Some(true)))
                            .count()
                            <= 1,
                        "只能有一个常驻命令接收输入"
                    );
                }
                ensure!(any, "缺少命令");
            }
        }
        Ok(())
    }
    pub fn commands(&self) -> Result<Vec<Cmd>> {
        Ok(match self {
            Self::Short(args) => vec![Cmd {
                cmd: args[0].clone(),
                args: args[1..].to_vec(),
                ..Default::default()
            }],
            Self::Long(s) => match std::env::consts::OS {
                "windows" => &s.cmds_windows,
                "macos" => &s.cmds_macos,
                "linux" => &s.cmds_linux,
                _ => &None,
            }
            .as_ref()
            .or(s.cmds.as_ref())
            .cloned()
            .unwrap_or_default(),
        })
    }
}
impl Config {
    pub fn load(project: &Project) -> Result<Self> {
        let c: Self = toml::from_str(&std::fs::read_to_string(&project.file)?)?;
        ensure!(c.schema_version == 1, "仅支持 schema_version = 1");
        for (name, script) in &c.scripts {
            ensure!(
                !name.trim().is_empty() && !matches!(name.as_str(), "help" | "release" | "icon"),
                "无效或保留的脚本名 {name}"
            );
            script
                .validate()
                .with_context(|| format!("scripts.{name}"))?;
        }
        if let Some(r) = &c.release {
            r.validate()?;
        }
        if let Some(i) = &c.icon {
            crate::icon::validate(&project.dir, i)?;
        }
        Ok(c)
    }
}
