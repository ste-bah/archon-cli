//! Exact-root approvals. Only the user policy or this process's explicit
//! interactive decision can supply a receipt. Project policy is input only.
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    sync::{LazyLock, RwLock},
};

mod snapshot;
mod store;
#[cfg(test)]
mod tests;

type Fields = BTreeMap<String, String>;
static SESSION: LazyLock<RwLock<BTreeMap<String, Option<Receipt>>>> =
    LazyLock::new(Default::default);

fn digest(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Clone, PartialEq, Eq)]
struct Receipt {
    hash: String,
    fields: Fields,
}

impl Receipt {
    fn new(root: &str, fields: Fields) -> Self {
        let hash = digest(
            serde_json::to_vec(&("archon-workspace-v1", root, &fields))
                .expect("serializing string fields"),
        );
        Self { hash, fields }
    }

    fn matches(&self, prefix: &str, fields: &Fields) -> bool {
        self.fields
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .eq(fields.iter())
    }
}

fn root_name(path: &Path) -> io::Result<String> {
    if !path.is_dir() {
        return Err(io::Error::other("Expected an existing project directory"));
    }
    path.canonicalize()?
        .into_os_string()
        .into_string()
        .map_err(|_| io::Error::other("Folder path must be valid UTF-8"))
}

fn approved(root: &Path) -> Option<Receipt> {
    let name = root_name(root).ok()?;
    if let Some(decision) = SESSION.read().ok()?.get(&name) {
        return decision.clone();
    }
    store::all(&store::user_policy().ok()?).ok()?.remove(&name)
}

/// A review is a snapshot, not a promise to approve whatever is on disk later.
pub struct Review {
    policy: PathBuf,
    root: String,
    previous: Option<Receipt>,
    current: Receipt,
}

pub fn review(root: &Path) -> io::Result<Review> {
    Review::at(root, store::user_policy()?)
}

impl Review {
    fn at(path: &Path, policy: PathBuf) -> io::Result<Self> {
        let root = root_name(path)?;
        let previous = store::all(&policy)?.remove(&root);
        let current = Receipt::new(&root, snapshot::capture(Path::new(&root))?);
        Ok(Self {
            policy,
            root,
            previous,
            current,
        })
    }

    pub fn path(&self) -> &str {
        &self.root
    }
    pub fn unchanged(&self) -> bool {
        self.previous.as_ref() == Some(&self.current)
    }
    pub fn known(&self) -> bool {
        self.previous.is_some()
    }

    pub fn changes(&self) -> Vec<String> {
        let empty = Fields::new();
        let old = self.previous.as_ref().map(|p| &p.fields).unwrap_or(&empty);
        let now = &self.current.fields;
        old.keys()
            .chain(now.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|key| {
                let action = match (old.get(key), now.get(key)) {
                    (None, Some(_)) => "added",
                    (Some(_), None) => "removed",
                    (Some(a), Some(b)) if a != b => "changed",
                    _ => return None,
                };
                Some(format!("{action} {key}"))
            })
            .collect()
    }

    fn verify(&self) -> io::Result<()> {
        let path = Path::new(&self.root);
        if root_name(path)? != self.root || snapshot::capture(path)? != self.current.fields {
            return Err(io::Error::other(
                "Settings changed during review. Review again.",
            ));
        }
        Ok(())
    }

    pub fn save(&self) -> io::Result<()> {
        self.verify()?;
        store::update(
            &self.policy,
            &self.root,
            self.previous.as_ref(),
            Some(&self.current),
        )
    }

    pub fn for_session(&self) -> io::Result<()> {
        self.verify()?;
        SESSION
            .write()
            .unwrap()
            .insert(self.root.clone(), Some(self.current.clone()));
        Ok(())
    }

    pub fn restrict(&self) {
        SESSION.write().unwrap().insert(self.root.clone(), None);
    }
}

pub fn restrict_root(path: &Path) -> io::Result<()> {
    SESSION.write().unwrap().insert(root_name(path)?, None);
    Ok(())
}

pub fn list() -> io::Result<Vec<String>> {
    Ok(store::all(&store::user_policy()?)?.into_keys().collect())
}

pub fn remove(path: &Path) -> io::Result<()> {
    remove_from(path, &store::user_policy()?)
}

fn remove_from(path: &Path, policy: &Path) -> io::Result<()> {
    let mut entries = store::all(policy)?;
    let exact = path.to_str().filter(|p| entries.contains_key(*p));
    let name = match exact {
        Some(p) => p.to_owned(),
        None => root_name(path)?,
    };
    let old = entries
        .remove(&name)
        .ok_or_else(|| io::Error::other("Folder is not approved"))?;
    store::update(policy, &name, Some(&old), None)?;
    SESSION.write().unwrap().remove(&name);
    Ok(())
}

/// Compare the actual parsed settings before merging either project layer.
pub fn config_allowed(root: &Path, layers: &[(&str, &toml::Value)]) -> bool {
    let Some(saved) = approved(root) else {
        return false;
    };
    let mut fields = Fields::new();
    for (file, value) in layers {
        snapshot::config(&mut fields, file, value);
    }
    saved.matches("config/", &fields)
}

pub fn docs_allowed(root: &Path, raw: &str) -> bool {
    approved(root).is_some_and(|saved| {
        snapshot::docs(raw).is_ok_and(|fields| saved.matches("docs/", &fields))
    })
}

pub fn mcp_allowed(root: &Path, raw: &str) -> bool {
    approved(root)
        .is_some_and(|saved| snapshot::mcp(raw).is_ok_and(|fields| saved.matches("mcp/", &fields)))
}

pub fn openbb_allowed(root: &Path) -> bool {
    approved(root).is_some_and(|saved| {
        snapshot::openbb(root)
            .is_ok_and(|fields| !fields.is_empty() && saved.matches("openbb/", &fields))
    })
}

/// The registry parses these same bytes, including on reload.
pub fn approved_hook_files(root: &Path) -> Option<BTreeMap<String, String>> {
    let saved = approved(root)?;
    let files = snapshot::hook_files(root).ok()?;
    saved
        .matches("hooks/", &snapshot::hooks(&files).ok()?)
        .then_some(files)
}

pub fn agent_hooks_allowed(root: &Path, file: &str, hooks: &serde_json::Value) -> bool {
    let key = format!("agents/{file:?}/hooks");
    approved(root).is_some_and(|saved| saved.fields.get(&key) == Some(&digest(hooks.to_string())))
}
