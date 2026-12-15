use std::sync::LazyLock;
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconConfig {
    pub common: CommonConf,
    pub outputs: Vec<Icon>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommonConf {
    pub icon: String,
    pub mask_path: Option<String>,
    pub custom_tauri_icon_folder: Option<String>,

    pub transform: Option<IconTransformConf>,
    pub transform_win: Option<IconTransformConf>,
    pub transform_mac: Option<IconTransformConf>,
    pub transform_linux: Option<IconTransformConf>,
    pub transform_android: Option<IconTransformConf>,
    pub transform_ios: Option<IconTransformConf>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconTransformConf {
    pub default_mask: Option<bool>,
    pub custom_mask: Option<String>,
    pub blank_size: Option<u32>,
    pub resize: Option<IconSize>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub enum GenerateTarget {
    #[serde(rename = "win")]
    Win,
    #[serde(rename = "mac")]
    Mac,
    #[serde(rename = "linux")]
    Linux,
    #[serde(rename = "android")]
    Android,
    #[serde(rename = "ios")]
    Ios,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Icon {
    #[serde(rename = "type")]
    pub r#type: GenerateIconType,
    pub targets: Option<Vec<GenerateTarget>>,
    pub name: String,
    pub output_path: String,
    pub project_path: Option<String>,
    pub android: Option<Android>,
    pub ios: Option<Ios>,

    pub transform: Option<IconTransformConf>,
    pub transform_win: Option<IconTransformConf>,
    pub transform_mac: Option<IconTransformConf>,
    pub transform_linux: Option<IconTransformConf>,
    pub transform_android: Option<IconTransformConf>,
    pub transform_ios: Option<IconTransformConf>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub enum GenerateIconType {
    #[serde(rename = "flutter")]
    Flutter,
    #[serde(rename = "tauri")]
    Tauri,
    #[serde(rename = "custom")]
    Custom,
    #[serde(rename = "android")]
    Android,
    #[serde(rename = "ios")]
    Ios,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Adaptive,
    Legacy,
    Both,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub enum Monochrome {
    Enabled(bool),
    Image(String),
}

#[derive(Debug, Default, Clone, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Android {
    pub mode: Mode,
    pub foreground: Option<String>,
    pub background: Option<String>,
    pub monochrome: Option<Monochrome>,
    pub foreground_inset: Option<f64>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ios {
    pub asset_catalog: String,
    pub app_icon: String,
}
impl Default for Ios {
    fn default() -> Self {
        Self {
            asset_catalog: "App/Assets.xcassets".into(),
            app_icon: "AppIcon".into(),
        }
    }
}

impl Icon {
    #[allow(clippy::type_complexity)]
    pub fn get_transform<'a>(
        &'a self,
        common: &'a CommonConf,
    ) -> (
        Option<&'a IconTransformConf>,
        Option<&'a IconTransformConf>,
        Option<&'a IconTransformConf>,
        Option<&'a IconTransformConf>,
        Option<&'a IconTransformConf>,
        Option<&'a IconTransformConf>,
    ) {
        fn resolve_transform<'a>(
            transform: &'a Option<IconTransformConf>,
            default_transform: &'a Option<IconTransformConf>,
        ) -> Option<&'a IconTransformConf> {
            if let Some(transform) = transform {
                Some(transform)
            } else {
                default_transform.as_ref()
            }
        }

        let transform = resolve_transform(&self.transform, &common.transform);
        let transform_win = resolve_transform(&self.transform_win, &common.transform_win);
        let transform_mac = resolve_transform(&self.transform_mac, &common.transform_mac);
        let transform_linux = resolve_transform(&self.transform_linux, &common.transform_linux);
        let transform_android =
            resolve_transform(&self.transform_android, &common.transform_android);
        let transform_ios = resolve_transform(&self.transform_ios, &common.transform_ios);

        (
            transform,
            transform_win,
            transform_mac,
            transform_linux,
            transform_android,
            transform_ios,
        )
    }
}

pub struct IcnsConf {
    pub name: String,
    pub size: u32,
    pub ostype: String,
}

pub static ICNS_CONF: LazyLock<Vec<IcnsConf>> = LazyLock::new(|| {
    vec![
        IcnsConf {
            name: "16x16".to_string(),
            size: 16,
            ostype: "is32".to_string(),
        },
        IcnsConf {
            name: "16x16@2x".to_string(),
            size: 32,
            ostype: "ic11".to_string(),
        },
        IcnsConf {
            name: "32x32".to_string(),
            size: 32,
            ostype: "il32".to_string(),
        },
        IcnsConf {
            name: "32x32@2x".to_string(),
            size: 64,
            ostype: "ic12".to_string(),
        },
        IcnsConf {
            name: "128x128".to_string(),
            size: 128,
            ostype: "ic07".to_string(),
        },
        IcnsConf {
            name: "128x128@2x".to_string(),
            size: 256,
            ostype: "ic13".to_string(),
        },
        IcnsConf {
            name: "256x256".to_string(),
            size: 256,
            ostype: "ic08".to_string(),
        },
        IcnsConf {
            name: "256x256@2x".to_string(),
            size: 512,
            ostype: "ic14".to_string(),
        },
        IcnsConf {
            name: "512x512".to_string(),
            size: 512,
            ostype: "ic09".to_string(),
        },
        IcnsConf {
            name: "512x512@2x".to_string(),
            size: 1024,
            ostype: "ic10".to_string(),
        },
    ]
});
