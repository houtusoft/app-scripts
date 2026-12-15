use super::{
    commit::{Commit, CommitParser, FooterKey},
    config::{Config, key},
    history::Snapshot,
};
use semver::Version;
use std::collections::{HashMap, HashSet};
pub(super) struct Item<'a> {
    pub commit: Commit,
    pub group: Option<usize>,
    id: &'a str,
}
pub(super) fn parse<'a>(c: &Config, s: &'a Snapshot) -> Vec<Vec<Item<'a>>> {
    let rules = c
        .groups
        .iter()
        .enumerate()
        .flat_map(|(i, g)| g.types.iter().map(move |t| (key(t), i)))
        .collect::<HashMap<_, _>>();
    let parser = CommitParser::builder().build();
    s.sections
        .iter()
        .map(|section| {
            section
                .records
                .iter()
                .filter_map(|row| {
                    let commit = parser.parse(&row.message).ok()?;
                    let group = rules.get(&key(&commit.r#type)).copied();
                    if group.is_none()
                        && (!commit.is_breaking()
                            || !row
                                .message
                                .lines()
                                .next()?
                                .split_once(':')
                                .is_some_and(|(t, _)| !t.contains(' ')))
                    {
                        return None;
                    }
                    Some(Item {
                        commit,
                        group,
                        id: &row.id,
                    })
                })
                .collect()
        })
        .collect()
}
// 兼容 convco 默认模板按空格换行的规则，不拆开链接。
fn wrap(line: &str) -> String {
    let mut result = String::new();
    let mut width = 0;
    for word in line.split(' ') {
        if !result.is_empty() {
            if width + word.len() < 78 {
                result.push(' ');
                width += 1;
            } else {
                result.push('\n');
                width = 0;
            }
        }
        result.push_str(word);
        width += word.len();
    }
    result
}
pub(super) fn render(c: &Config, s: &Snapshot, next: &Version, parsed: &[Vec<Item>]) -> String {
    let mut out = c.changelog.header.trim_end_matches('\n').to_owned();
    let prefix = &c.tag_prefix;
    for (i, section) in s.sections.iter().enumerate() {
        let version = section.version.as_ref().unwrap_or(next);
        let label = format!("{prefix}{version}");
        let level = if version.patch == 0 { "##" } else { "###" };
        let title = if let (Some(url), Some(prev)) = (
            &s.url,
            s.sections.get(i + 1).and_then(|v| v.version.as_ref()),
        ) {
            let end = if i == 0 { &section.id } else { &label };
            format!("[{label}]({url}/compare/{prefix}{prev}...{end})")
        } else {
            label
        };
        out.push_str(&format!("\n\n{level} {title} ({})", section.date));
        let mut notes = Vec::new();
        let mut groups = HashMap::<&str, Vec<String>>::new();
        for item in &parsed[i] {
            let commit = &item.commit;
            let scope = commit
                .scope
                .as_ref()
                .map(|s| format!("**{s}:** "))
                .unwrap_or_default();
            if commit.is_breaking() {
                let mut found = false;
                for f in &commit.footers {
                    if matches!(f.key, FooterKey::BreakingChange) {
                        notes.push(format!("* {scope}{}", f.value.trim()));
                        found = true;
                    }
                }
                if !found {
                    notes.push(format!("* {scope}{}", commit.description));
                }
            }
            let Some(group) = item.group.map(|j| &c.groups[j]).filter(|g| !g.hidden) else {
                continue;
            };
            let short = &item.id[..7];
            let id = s
                .url
                .as_ref()
                .map(|url| format!("[{short}]({url}/commit/{})", item.id))
                .unwrap_or_else(|| short.to_owned());
            let mut line = format!("* {scope}{} ({id})", commit.description);
            if !commit.references.is_empty() {
                line.push_str(", closes");
                for r in &commit.references {
                    line.push_str(&match &s.url {
                        Some(url) => format!(" [#{}]({url}/issues/{})", r.issue, r.issue),
                        None => format!(" #{}", r.issue),
                    });
                }
            }
            groups.entry(&group.section).or_default().push(wrap(&line));
        }
        if !notes.is_empty() {
            out.push_str("\n\n### ⚠ BREAKING CHANGE\n\n");
            out.push_str(&notes.join("\n"));
        }
        let mut seen = HashSet::new();
        for g in &c.groups {
            if seen.insert(&g.section)
                && let Some(lines) = groups.get(g.section.as_str())
            {
                out.push_str(&format!(
                    "\n\n{level}# {}\n\n{}",
                    g.section,
                    lines.join("\n")
                ));
            }
        }
    }
    out.push('\n');
    out
}
