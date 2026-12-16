//! Only the operator policy participates. Never merge the project policy here.
use super::{Fields, Receipt};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, Item, Table, value};

pub(super) fn user_policy() -> io::Result<PathBuf> {
    dirs::home_dir()
        .filter(|p| p.is_absolute())
        .map(|p| p.join(".archon/policy.toml"))
        .ok_or_else(|| io::Error::other("Cannot locate user policy"))
}

fn read(path: &Path) -> io::Result<DocumentMut> {
    let raw = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(DocumentMut::new()),
        Err(e) => return Err(e),
        Ok(m) if m.is_file() => fs::read_to_string(path)?,
        _ => return Err(io::Error::other("User policy must be a regular file")),
    };
    raw.parse()
        .map_err(|_| io::Error::other("Invalid TOML in user policy"))
}

const KEYS: [&str; 3] = ["policy", "workspace", "trusted_folders"];

fn entries(doc: &DocumentMut) -> io::Result<BTreeMap<String, Receipt>> {
    let mut result = BTreeMap::new();
    let mut table = doc.as_table();
    for key in KEYS {
        let Some(item) = table.get(key) else {
            return Ok(result);
        };
        table = item.as_table().ok_or_else(invalid)?;
    }
    for (path, data) in table {
        let record = data.as_table().ok_or_else(invalid)?;
        let hash = record
            .get("fingerprint")
            .and_then(Item::as_str)
            .ok_or_else(invalid)?;
        let mut fields = Fields::new();
        for (key, val) in record
            .get("settings")
            .and_then(Item::as_table)
            .ok_or_else(invalid)?
        {
            fields.insert(key.into(), val.as_str().ok_or_else(invalid)?.to_owned());
        }
        let receipt = Receipt::new(path, fields);
        if hash != receipt.hash {
            return Err(invalid());
        }
        result.insert(path.to_owned(), receipt);
    }
    Ok(result)
}

fn invalid() -> io::Error {
    io::Error::other("Invalid trusted folder record in user policy")
}

pub(super) fn all(path: &Path) -> io::Result<BTreeMap<String, Receipt>> {
    entries(&read(path)?)
}

pub(super) fn update(
    path: &Path,
    root: &str,
    previous: Option<&Receipt>,
    next: Option<&Receipt>,
) -> io::Result<()> {
    let dir = path.parent().ok_or_else(invalid)?;
    fs::create_dir_all(dir)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("workspace-policy.lock"))?;
    fs2::FileExt::lock_exclusive(&lock)?;
    let mut doc = read(path)?;
    if entries(&doc)?.get(root) != previous {
        return Err(io::Error::other(
            "Approval changed during review. Review again.",
        ));
    }
    let mut table = doc.as_table_mut();
    for key in KEYS {
        let item = table.entry(key).or_insert_with(|| {
            let mut table = Table::new();
            table.set_implicit(true);
            Item::Table(table)
        });
        table = item.as_table_mut().ok_or_else(invalid)?;
    }
    if let Some(receipt) = next {
        let mut record = Table::new();
        record.insert("fingerprint", value(&receipt.hash));
        let mut settings = Table::new();
        for (label, hash) in &receipt.fields {
            settings.insert(label, value(hash.as_str()));
        }
        record.insert("settings", Item::Table(settings));
        table.insert(root, Item::Table(record));
    } else {
        table.remove(root);
    }
    let text = doc.to_string();
    let check: DocumentMut = text.parse().map_err(|_| invalid())?;
    if entries(&check)?.get(root) != next {
        return Err(invalid());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
