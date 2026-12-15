use anyhow::{Context, Result, ensure};
use chrono::{DateTime, FixedOffset};
use git2::{Oid, Repository};
use semver::Version;
use std::{collections::HashMap, path::Path};
pub struct Record {
    pub id: String,
    pub message: String,
}
pub struct Section {
    pub version: Option<Version>,
    pub id: String,
    pub date: String,
    pub records: Vec<Record>,
}
pub struct Snapshot {
    pub sections: Vec<Section>,
    pub current: Option<Version>,
    pub url: Option<String>,
}
fn date(time: git2::Time) -> Result<String> {
    let offset = FixedOffset::east_opt(time.offset_minutes() * 60).context("无效时区")?;
    Ok(DateTime::from_timestamp(time.seconds(), 0)
        .context("无效时间")?
        .with_timezone(&offset)
        .date_naive()
        .to_string())
}
fn public_url(remote: &str) -> Option<String> {
    let parsed = if let Some(s) = remote.strip_prefix("git@") {
        url::Url::parse(&format!("https://{}", s.replacen(':', "/", 1))).ok()?
    } else {
        url::Url::parse(remote).ok()?
    };
    if !matches!(parsed.scheme(), "http" | "https" | "ssh") {
        return None;
    }
    let host = parsed.host_str()?;
    let path = parsed.path().trim_end_matches('/').trim_end_matches(".git");
    if path.matches('/').count() < 2 {
        return None;
    }
    Some(format!("https://{host}{path}"))
}
type TagChain<T> = Vec<(Version, T, String)>;
// 先按 HEAD 的可达集合筛选，再沿每个稳定版本的祖先链划分发布区间。
fn select_tags<T: Copy + Eq + std::hash::Hash>(
    mut endpoint: T,
    mut tags: HashMap<T, Vec<(Version, String)>>,
    walk: impl IntoIterator<Item = Result<T>>,
    descendant: impl Fn(T, T) -> Result<bool>,
) -> Result<(Option<Version>, TagChain<T>)> {
    let mut versions = Vec::new();
    let mut current = None;
    for id in walk {
        let id = id?;
        if let Some(entries) = tags.remove(&id) {
            for (v, date) in entries {
                if current.as_ref().is_none_or(|old| old < &v) {
                    current = Some(v.clone());
                }
                if v.pre.is_empty() {
                    versions.push((v, id, date));
                }
            }
        }
    }
    versions.sort_by(|a, b| a.0.cmp(&b.0));
    let mut chain = Vec::new();
    for (v, id, date) in versions.into_iter().rev() {
        if id == endpoint || descendant(endpoint, id)? {
            chain.push((v, id, date));
            endpoint = id;
        }
    }
    Ok((current, chain))
}
impl Snapshot {
    pub fn read(repo: &Repository, prefix: &str) -> Result<Self> {
        ensure!(!repo.is_shallow(), "仓库历史不完整，无法生成完整日志");
        let head = repo.head()?.peel_to_commit()?;
        let mut tags = HashMap::<Oid, Vec<(Version, String)>>::new();
        for reference in repo.references_glob("refs/tags/*")? {
            let r = reference?;
            let Some(name) = r
                .name()
                .and_then(|n| n.strip_prefix("refs/tags/"))
                .and_then(|n| n.strip_prefix(prefix))
            else {
                continue;
            };
            let Ok(v) = Version::parse(name) else {
                continue;
            };
            let target = r.peel_to_commit()?;
            let time = r
                .peel(git2::ObjectType::Tag)
                .ok()
                .and_then(|obj| obj.as_tag()?.tagger().map(|sig| sig.when()))
                .unwrap_or_else(|| target.time());
            tags.entry(target.id()).or_default().push((v, date(time)?));
        }
        let mut walk = repo.revwalk()?;
        walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)?;
        walk.push(head.id())?;
        let (current, chain) = select_tags(
            head.id(),
            tags,
            walk.map(|id| id.map_err(Into::into)),
            |a, b| Ok(repo.graph_descendant_of(a, b)?),
        )?;
        let mut chain = chain.into_iter();
        let mut sections = Vec::new();
        let mut endpoint = head.id();
        let mut stamp = date(head.time())?;
        let mut version = None;
        loop {
            let lower = chain.next();
            let mut records = Vec::new();
            let mut range = repo.revwalk()?;
            range.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)?;
            range.push(endpoint)?;
            if let Some((_, id, _)) = &lower {
                range.hide(*id)?;
            }
            for id in range {
                let commit = repo.find_commit(id?)?;
                if commit.parent_count() < 2 {
                    records.push(Record {
                        id: commit.id().to_string(),
                        message: String::from_utf8_lossy(commit.message_bytes()).into_owned(),
                    });
                }
            }
            sections.push(Section {
                version,
                id: endpoint.to_string(),
                date: stamp,
                records,
            });
            let Some((v, id, date)) = lower else { break };
            version = Some(v);
            endpoint = id;
            stamp = date;
        }
        let url = repo
            .find_remote("origin")
            .ok()
            .and_then(|r| public_url(r.url()?));
        Ok(Self {
            sections,
            current,
            url,
        })
    }
    #[cfg(test)]
    pub fn fixture(base: &str, msg: &str) -> Self {
        let mut sections = vec![Section {
            version: None,
            id: "a".repeat(40),
            date: "2026-12-15".into(),
            records: vec![Record {
                id: "a".repeat(40),
                message: msg.into(),
            }],
        }];
        let current = Version::parse(base).ok();
        if current.is_some() {
            sections.push(Section {
                version: current.clone(),
                id: "b".repeat(40),
                date: "2026-01-01".into(),
                records: vec![],
            });
        }
        Self {
            sections,
            current,
            url: public_url("https://user:secret@example.com/user/project.git"),
        }
    }
}
pub fn open(root: &Path) -> Result<Repository> {
    let repo = Repository::open(root)?;
    ensure!(
        repo.workdir().context("需要工作目录")?.canonicalize()? == root.canonicalize()?,
        "项目根应与仓库根一致"
    );
    Ok(repo)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reachable_stable_chain() -> Result<()> {
        let tags = [
            (1, "1.0.0"),
            (2, "1.1.0"),
            (3, "1.1.1"),
            (4, "1.2.0-rc.1"),
            (5, "5.0.0"),
        ];
        let mut versions = HashMap::new();
        for (i, v) in tags {
            versions.insert(i, vec![(Version::parse(v)?, String::new())]);
        }
        // 2 和 3 都合入 4，但 2 不在 3 的祖先链上。5 不可达。
        let (current, chain) =
            select_tags(4, versions, [4, 3, 2, 1].into_iter().map(Ok), |a, b| {
                Ok(a == 4 || b == 1)
            })?;
        assert_eq!(current.unwrap().to_string(), "1.2.0-rc.1");
        assert_eq!(chain.iter().map(|t| t.1).collect::<Vec<_>>(), [3, 1]);
        assert!(
            select_tags(
                1,
                HashMap::new(),
                [Err(anyhow::anyhow!("历史不完整"))],
                |_, _| Ok(true)
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn remote_links_are_public() {
        for raw in [
            "git@example.org:a/b.git",
            "https://user:pass@example.org/a/b.git?token=hidden",
            "ssh://git@example.org/a/b.git",
        ] {
            assert_eq!(public_url(raw).as_deref(), Some("https://example.org/a/b"));
        }
        assert!(public_url("/tmp/local").is_none());
    }
}
